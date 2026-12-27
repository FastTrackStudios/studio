//! The Signal panel, live: the engine's taps between the blocks of the
//! chain shown (before its effects, then out of each block), opened while
//! the panel shows it and read a few times a second into what the chain
//! view draws (`signal_view::Live`); the presets the engine keeps; what's
//! coming in and how late it's heard. Only with the engine in this process.

use project::ProjectState;
use render::{Listening as _, Point, ReadTaps, Tap};
use studio_engine::Engine;
use track::TrackId;

/// A floating effect can show a different slot from the Signal panel.
/// Read only that slot, without moving the chain's taps.
pub fn effect(engine: &Engine, slot: u64) -> signal_view::Live {
    let mut live = signal_view::Live::default();
    if let Some(readings) = engine.compressor_meters(slot) {
        live.compressors.push((slot.to_string(), readings));
    }
    live
}

/// The chain the panel shows: whose track, and how many blocks it has (a
/// tap out of each).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shown {
    pub track: TrackId,
    pub blocks: u32,
}

/// How much each reading measures: short, so a meter follows a knob.
const READ_SECONDS: f64 = 0.15;

/// The points tapped for `shown`: before its effects, then out of each block.
fn points(shown: Shown) -> Vec<Point> {
    let mut points = vec![Point {
        track: shown.track,
        at: Tap::PreFx,
    }];
    points.extend((1..=shown.blocks).map(|place| Point {
        track: shown.track,
        at: Tap::FxOut { place },
    }));
    points
}

/// The taps the panel has open, and the chain it wants them on.
#[derive(Debug, Default)]
pub struct Taps {
    wanted: Option<Shown>,
    open: Option<Shown>,
}

impl Taps {
    /// The panel shows `shown` now (none: it's closed).
    pub fn want(&mut self, shown: Option<Shown>) {
        self.wanted = shown;
    }

    /// Open and close taps so they're on what's wanted, then read them.
    /// Only the points no longer wanted are closed and only new ones
    /// opened (another window may be reading the same points); one that
    /// reads as not open (closed by another window) is opened again.
    pub fn follow(&mut self, engine: &Engine, project: &ProjectState) -> Option<signal_view::Live> {
        if self.open != self.wanted {
            let (before, after) = (
                self.open.map(points).unwrap_or_default(),
                self.wanted.map(points).unwrap_or_default(),
            );
            for point in before.iter().filter(|point| !after.contains(point)) {
                engine.listening.close_live_tap(point.clone());
            }
            for point in after.iter().filter(|point| !before.contains(point)) {
                // A track that's gone between frames: nothing to tap, said by the empty meter.
                let _ = engine.listening.open_live_tap(point.clone(), Some(1.0));
            }
            self.open = self.wanted;
        }
        let shown = self.open?;
        let readings: Vec<Option<render::Figures>> = points(shown)
            .into_iter()
            .map(|point| {
                match engine
                    .listening
                    .read_live_taps(ReadTaps {
                        point: Some(point.clone()),
                        seconds: Some(READ_SECONDS),
                    })
                    .into_iter()
                    .next()
                {
                    Some(read) => read.figures,
                    None => {
                        // Not open: closed by another window. Open again, read next time.
                        let _ = engine.listening.open_live_tap(point, Some(1.0));
                        None
                    }
                }
            })
            .collect();
        let levels = readings
            .iter()
            .map(|figures| figures.as_ref().map_or(-120.0, |figures| figures.rms_dbfs.max(-120.0) as f32))
            .collect();
        let spectrum = readings
            .last()
            .cloned()
            .flatten()
            .map(|figures| figures.bands_db.iter().map(|db| (*db).max(-120.0) as f32).collect())
            .unwrap_or_default();
        let (status, note) = heard(engine, project, shown.track);
        let compressors = project
            .effects
            .chain(effect_chains::Owner::Track(shown.track))
            .into_iter()
            .flat_map(|chain| &chain.lanes)
            .flat_map(|lane| &lane.blocks)
            .filter(|block| matches!(block.kind.processor().to_string().as_str(), "fts:comp" | "fts:de-esser"))
            .filter_map(|block| Some((block.id.clone(), engine.compressor_meters(block.id.parse().ok()?)?)))
            .collect();
        Some(signal_view::Live {
            levels,
            spectrum,
            status,
            note,
            compressors,
        })
    }
}

/// What's coming into `track` and how late it's heard (the device's round
/// trip and the mix's delay compensation, as the engine reports them), or
/// why nothing is heard.
fn heard(engine: &Engine, project: &ProjectState, track: TrackId) -> (String, Option<String>) {
    let strip = project.mixer.strip(track);
    let name = project
        .tracks
        .get(track)
        .map_or_else(|| format!("Track {}", track.0), |track| track.name.clone());
    let rate = f64::from(engine.config.rate.hz());
    let device = engine.device_status().latency;
    let round_trip = f64::from(device.input_frames + device.output_frames) / rate * 1_000.0;
    let mix = engine.latency().map_or(0.0, |frames| f64::from(frames) / rate * 1_000.0);
    let port = project.mixer.ports(track).input.as_ref();
    let missing = engine
        .listed_midi_ports()
        .is_some_and(|listed| listed.misses_input(strip.input, port));
    let input = match strip.input {
        Some(mixer::Input::Audio { channel }) => format!("input {}", channel + 1),
        Some(mixer::Input::Stereo { channel }) => format!("inputs {}/{}", channel + 1, channel + 2),
        Some(mixer::Input::Midi { .. }) => port.map_or_else(|| "MIDI in".to_owned(), |port| port.called().to_owned()),
        None => "no input".to_owned(),
    };
    let status = format!(
        "{name}: {input} · heard {:.1} ms late (device {round_trip:.1} + mix {mix:.1})",
        round_trip + mix
    );
    let note = match (strip.input, strip.armed, strip.monitoring) {
        (None, _, _) => Some("Give the track an input to play through its chain".to_owned()),
        _ if missing => Some(format!("{input} isn't connected")),
        (_, false, _) => Some("Arm the track to hear its input through the chain".to_owned()),
        (_, true, mixer::Monitoring::Off) => Some("Turn monitoring on to hear its input through the chain".to_owned()),
        _ => None,
    };
    (status, note)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chain_is_tapped_before_its_effects_and_out_of_each_block() {
        let track = TrackId(3);
        assert_eq!(points(Shown { track, blocks: 0 }), [Point { track, at: Tap::PreFx }]);
        let three = points(Shown { track, blocks: 2 });
        assert_eq!(
            three.iter().map(|point| point.at.clone()).collect::<Vec<_>>(),
            [Tap::PreFx, Tap::FxOut { place: 1 }, Tap::FxOut { place: 2 }]
        );
    }
}

/// A floating window can ask for the two peak meters around its own
/// insert. Opening the window alone must not rebuild the playback graph.
#[derive(Default)]
pub(crate) struct InsertTaps {
    open: Vec<Point>,
}

pub(crate) fn insert_points(song: &ProjectState, id: u64) -> Option<[Point; 2]> {
    let (owner, _, block) = song.effects.block(id)?;
    let effect_chains::Owner::Track(track) = owner else { return None };
    let [lane] = song.effects.chain(owner)?.lanes.as_slice() else {
        return None;
    };
    let place = lane.blocks.iter().filter(|b| !b.unloaded).position(|b| b.id == block.id)? as u32 + 1;
    Some([
        Point {
            track,
            at: Tap::FxIn { place },
        },
        Point {
            track,
            at: Tap::FxOut { place },
        },
    ])
}

impl InsertTaps {
    pub(crate) fn close(&mut self, engine: &Engine) {
        for point in self.open.drain(..) {
            engine.live_taps.close(&point)
        }
    }

    pub(crate) fn read(&mut self, engine: &Engine, points: &[Point; 2]) -> Option<[[f32; 2]; 2]> {
        if self.open.iter().any(|p| !points.contains(p)) {
            self.close(engine)
        }
        let mut out = [[-120.; 2]; 2];
        for (i, p) in points.iter().enumerate() {
            if let Some(audio) = engine.live_taps.heard(p, READ_SECONDS) {
                out[i] = peaks(&audio.samples);
            } else if !self.open.contains(p) {
                engine.live_taps.open(p, 1.).ok()?;
                self.open.push(p.clone());
            }
        }
        Some(out)
    }
}

fn peaks(stereo: &[f32]) -> [f32; 2] {
    let mut peak = [1e-6_f32; 2];
    for frame in stereo.chunks_exact(2) {
        for i in 0..2 {
            peak[i] = peak[i].max(frame[i].abs());
        }
    }
    peak.map(|sample| 20. * sample.log10())
}

#[test]
fn insert_peaks_are_dbfs_per_channel() {
    let [l, r] = peaks(&[0., -0.25, -0.5, 0.1]);
    assert!((l + 6.0206).abs() < 0.001 && (r + 12.0412).abs() < 0.001);
    assert_eq!(peaks(&[]), [-120.; 2]);
}
