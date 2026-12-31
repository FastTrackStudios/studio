//! The recordings' frequencies over time, worked out as they're looked at,
//! and which of an item's are heard when.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use audio_editor::Camera;
use audio_editor_canvas::{Heard, Run, Spectra, Spectral};
use audio_item::{AudioItem, ChannelMode, warp::Warp};
use item::Item;
use media::{MediaId, MediaStoreRef};
use spectrum_dsp::{Analysis, COLUMNS, Source, Tile};

use crate::samples::Files;
use crate::shelf::Shelf;

/// Bytes of tiles kept: about eight minutes at the finest, all of a kit from
/// further away.
const KEPT: usize = 96 << 20;
/// How many straight runs a bend between two stretch markers is drawn as.
const BENDS: u32 = 8;

/// A tile of a recording's, or (none) what's known of all of it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Place {
    id: MediaId,
    /// The channels heard, from and until.
    heard: (u8, u8),
    tile: Option<(u32, u64)>,
}

/// Its rate, Hz, and its length, s; and the tile, if one was asked for and
/// it's there.
type Read = (Option<(u32, f64)>, Option<Tile>);

pub struct Spectrums(Shelf<Place, Read>);

impl Spectrums {
    #[must_use]
    pub fn new(store: MediaStoreRef) -> Spectrums {
        let size = |(_, tile): &Read| tile.as_ref().map_or(64, Tile::size);
        let reader = move || {
            let (mut files, mut rates) = (Files::new(store.clone()), HashMap::new());
            move |place: &Place| measured(&mut files, &mut rates, place)
        };
        Spectrums(Shelf::new("audio-editor-spectrum", KEPT, size, reader))
    }

    /// Counts up as tiles arrive.
    #[must_use]
    pub fn arrived(&self) -> u64 {
        self.0.arrived()
    }
}

fn measured(files: &mut Files, rates: &mut HashMap<u32, Analysis>, place: &Place) -> Read {
    let Some(frames) = files.of(&place.id).filter(|frames| frames.rate() > 0) else {
        return (None, None);
    };
    let (rate, count, channels) = (frames.rate(), frames.frames(), frames.channels());
    let about = Some((rate, count as f64 / f64::from(rate)));
    let Some((level, n)) = place.tile else { return (about, None) };
    let mut source = Source {
        frames: count,
        channels,
        read: &mut |from, into| frames.read(from, into),
    };
    let heard = usize::from(place.heard.0)..usize::from(place.heard.1).min(channels);
    // The second channel of one that has one.
    let heard = if heard.is_empty() { 0..1 } else { heard };
    let analysis = rates.entry(rate).or_insert_with(|| Analysis::new(rate));
    (about, analysis.tile(&mut source, heard, level, n))
}

/// One recording's, as an item's channels are heard.
struct Of {
    id: MediaId,
    heard: (u8, u8),
    shelf: Rc<RefCell<Spectrums>>,
}

impl Of {
    fn read(&self, tile: Option<(u32, u64)>) -> Option<Read> {
        let place = Place {
            id: self.id.clone(),
            heard: self.heard,
            tile,
        };
        self.shelf.borrow_mut().0.get(&place).ok()
    }
}

impl Spectra for Of {
    fn key(&self) -> u64 {
        use std::hash::{DefaultHasher, Hash as _, Hasher as _};
        let mut hasher = DefaultHasher::new();
        (&self.id, self.heard).hash(&mut hasher);
        hasher.finish()
    }

    fn length(&self) -> Option<(u32, f64)> {
        self.read(None)?.0
    }

    fn tile(&self, level: u32, n: u64) -> Option<Tile> {
        self.read(Some((level, n)))?.1
    }
}

/// `item`'s spectrum, as it plays.
#[must_use]
pub fn heard(item: &Item, audio: &AudioItem, shelf: &Rc<RefCell<Spectrums>>) -> Heard {
    Heard {
        of: Rc::new(Of {
            id: audio.source.clone(),
            heard: match audio.channels {
                ChannelMode::Normal | ChannelMode::Mono => (0, u8::MAX),
                ChannelMode::Left => (0, 1),
                ChannelMode::Right => (1, 2),
            },
            shelf: shelf.clone(),
        }),
        runs: runs(item).into(),
        looped: item.loop_source,
    }
}

/// The stretches of `item` that play its recording at one speed each, in
/// time order.
#[must_use]
pub fn runs(item: &Item) -> Vec<Run> {
    let warp = Warp::of(item);
    let mut edges = vec![0.0, item.length];
    let into = |played: f64| {
        let into = played / item.rate;
        if item.reversed { item.length - into } else { into }
    };
    for (n, marker) in item.stretch_markers.iter().enumerate() {
        edges.push(into(marker.position));
        if let Some(next) = item.stretch_markers.get(n + 1).filter(|_| marker.slope != 0.0) {
            let wide = next.position - marker.position;
            edges.extend((1..BENDS).map(|bend| into(marker.position + wide * f64::from(bend) / f64::from(BENDS))));
        }
    }
    edges.retain(|at| (0.0..=item.length).contains(at));
    edges.sort_by(f64::total_cmp);
    edges.dedup_by(|b, a| *b - *a < 1e-6);
    edges
        .windows(2)
        .map(|edge| {
            let (from, to) = (edge[0], edge[1]);
            let heard_from = warp.at(from);
            Run {
                from: item.position + from,
                to: item.position + to,
                heard_from,
                rate: (warp.at(to) - heard_from) / (to - from),
            }
        })
        .collect()
}

/// What's under the pointer on a spectrum.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Under {
    /// Seconds of the song.
    pub at: f64,
    pub hz: f64,
    /// As recorded; none, silent or not measured yet.
    pub db: Option<f32>,
}

impl Under {
    /// The nearest note at A 440, and how far from it, cents.
    fn note(&self) -> (String, i32) {
        let note = 69.0 + 12.0 * (self.hz / 440.0).log2();
        let nearest = note.round();
        (vocal_tuning::note_name(nearest as i32), ((note - nearest) * 100.0).round() as i32)
    }

    #[must_use]
    pub fn said(&self) -> String {
        let (note, cents) = self.note();
        let level = self
            .db
            .map_or_else(|| "\u{2013}".to_owned(), |db| format!("{db:.0} dB").replace('-', "\u{2212}"));
        let hz = if self.hz >= 1_000.0 {
            format!("{:.2} kHz", self.hz / 1_000.0)
        } else {
            format!("{:.0} Hz", self.hz)
        };
        format!("{:.2} s \u{b7} {hz} \u{b7} {note} {cents:+} \u{b7} {level}", self.at)
    }
}

/// What's drawn `up` of the way up a lane at `at` seconds, on an item heard
/// as `heard`.
#[must_use]
pub fn under(heard: &Heard, spectral: &Spectral, camera: &Camera, at: f64, up: f64) -> Option<Under> {
    if !(0.0..=1.0).contains(&up) {
        return None;
    }
    let run = heard.runs.iter().find(|run| (run.from..run.to).contains(&at))?;
    let hz = spectral.scale().hz(up);
    let (rate, length) = heard.of.length()?;
    let second = run.heard(at);
    let second = if heard.looped { second.rem_euclid(length) } else { second };
    // As fine as it goes, and until that's here as it's drawn.
    let drawn = spectrum_dsp::level_for(rate, camera.zoom / run.rate.abs().max(1e-9));
    let bin = hz / (f64::from(rate) / 2.0) * (spectrum_dsp::bins(rate) - 1) as f64;
    let level = [0, drawn].into_iter().find_map(|level| {
        let column = (second / spectrum_dsp::column_seconds(rate, level)).max(0.0) as u64;
        let tile = heard.of.tile(level, column / COLUMNS as u64)?;
        tile.column((column % COLUMNS as u64) as usize).get(bin.round() as usize).copied()
    });
    Some(Under {
        at,
        hz,
        db: level.and_then(spectrum_dsp::db),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use audio_editor::{Drawn, SpectralRange};
    use item::{ItemId, StretchMarker};
    use track::TrackId;

    fn item() -> Item {
        Item {
            offset: 1.0,
            rate: 2.0,
            ..Item::new(ItemId(1), TrackId(1), audio_item::KIND, 10.0, 4.0)
        }
    }

    #[test]
    fn an_item_plays_its_recording_in_runs_of_one_speed_each() {
        let run = |from, to, heard_from, rate| Run {
            from,
            to,
            heard_from,
            rate,
        };
        assert_eq!(runs(&item()), [run(10.0, 14.0, 1.0, 2.0)]);
        let backwards = Item { reversed: true, ..item() };
        assert_eq!(runs(&backwards), [run(10.0, 14.0, 9.0, -2.0)]);
        // The first two seconds hold three of the recording, the rest as before.
        let bent = Item {
            stretch_markers: vec![StretchMarker::new(0.0, 0.0), StretchMarker::new(4.0, 3.0)],
            ..item()
        };
        assert_eq!(runs(&bent), [run(10.0, 12.0, 0.0, 1.5), run(12.0, 14.0, 3.0, 2.0)]);
    }

    /// One tile of a 1 kHz tone a second in, silent before.
    struct Tone;

    impl Spectra for Tone {
        fn key(&self) -> u64 {
            1
        }
        fn length(&self) -> Option<(u32, f64)> {
            Some((48_000, 20.0))
        }
        fn tile(&self, level: u32, n: u64) -> Option<Tile> {
            let mut read = |from: u64, into: &mut [f32]| {
                for (n, sample) in into.iter_mut().enumerate() {
                    let at = (from + n as u64) as f64 / 48_000.0;
                    *sample = if at < 1.0 {
                        0.0
                    } else {
                        (at * 1_000.0 * std::f64::consts::TAU).sin() as f32 * 0.5
                    };
                }
                into.len()
            };
            let mut source = Source {
                frames: 48_000 * 20,
                channels: 1,
                read: &mut read,
            };
            Analysis::new(48_000).tile(&mut source, 0..1, level, n)
        }
    }

    #[test]
    fn whats_under_the_pointer_is_said_where_its_heard() {
        let heard = Heard {
            of: Rc::new(Tone),
            runs: runs(&Item { offset: 0.0, ..item() }).into(),
            looped: false,
        };
        let spectral = Spectral {
            drawn: Drawn::Spectrum,
            range: SpectralRange::default(),
        };
        let camera = Camera {
            from: 10.0,
            zoom: 100.0,
            top: 0.0,
            lane: 200.0,
            gain: 1.0,
        };
        let up = spectral.scale().height(1_000.0);
        // At double speed, a quarter second in is half a second of it: silent.
        let before = under(&heard, &spectral, &camera, 10.25, up).expect("on it");
        assert_eq!(before.db, None);
        let on = under(&heard, &spectral, &camera, 11.0, up).expect("on it");
        assert!(
            (on.hz - 1_000.0).abs() < 1e-6 && on.db.is_some_and(|db| (db + 6.0).abs() < 1.5),
            "{on:?}"
        );
        assert!(
            on.said().starts_with("11.00 s \u{b7} 1.00 kHz \u{b7} B5 +21 \u{b7} \u{2212}"),
            "{}",
            on.said()
        );
        let off = under(&heard, &spectral, &camera, 11.0, spectral.scale().height(4_000.0)).expect("on it");
        assert!(off.db.is_none_or(|db| db < -60.0), "{off:?}");
        assert_eq!(under(&heard, &spectral, &camera, 15.0, up), None, "after it");
    }
}
