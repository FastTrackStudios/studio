//! A show recorded ([`show_recording::Show`]) and its log
//! ([`show_log::Line`]) laid out as a song: [`laid_out`] gives the actions
//! that make it from an empty one.
//!
//! - A track for each source, its files on it where they were recorded,
//!   played from where they are. What was only played (the house, the ears)
//!   is muted beside the inputs it was made of.
//! - The songs, the sections and the markers each on a lane of the ruler,
//!   as they went: a section gone round three times is there three times.
//! - The tempo as it was played: the bars go on through a jump, a vamp and
//!   from song to song, each starting where it was heard to.
//!
//! The log says what it saw a few milliseconds after it was so. What's on
//! a bar line is put on it.

use std::path::Path;

use audio_item::AudioItem;
use item::{ItemAction, ItemId};
use marker::{MarkId, Marker, MarkerAction, Region};
use mixer::{MixerAction, StripId};
use project::ProjectAction;
use show_log::{Kind, Line, Tempo};
use show_recording::{Show, Source};
use tempo_map::{TempoAction, TempoMap, TempoPoint, TimeSignature};
use time::Seconds;
use track::{Track, TrackAction, TrackId};

/// The ruler's lanes.
const SONGS: u32 = 0;
const SECTIONS: u32 = 1;
const MARKERS: u32 = 2;
/// How late the log may be about something, seconds.
const LATE: f64 = 0.05;

/// The playhead's line on the show: at `at` of the show it was at
/// `seconds` of its song, going `speed`.
#[derive(Clone, Copy)]
struct Going {
    at: f64,
    seconds: f64,
    speed: f64,
}

/// A stretch of the show being gone through.
struct Stretch {
    name: String,
    from: f64,
}

#[derive(Default)]
struct Played {
    songs: Vec<(Stretch, f64)>,
    sections: Vec<(Stretch, f64)>,
    markers: Vec<(f64, String)>,
    tempo: Vec<TempoPoint>,
    song: Option<Stretch>,
    /// The song chosen, not begun yet.
    next: Option<String>,
    section: Option<Stretch>,
    going: Option<Going>,
    /// When it stopped last, while it stands.
    stopped: Option<f64>,
}

impl Played {
    fn close(from: &mut Option<Stretch>, to: &mut Vec<(Stretch, f64)>, at: f64) {
        // What was over before the show was recorded isn't in it.
        if let Some(stretch) = from.take().filter(|stretch| at > stretch.from.max(0.0)) {
            to.push((stretch, at));
        }
    }

    fn close_all(&mut self, at: f64) {
        let at = self.stopped.unwrap_or(at);
        Self::close(&mut self.section, &mut self.sections, at);
        Self::close(&mut self.song, &mut self.songs, at);
    }

    /// `kind` happened at `at` of the show, in seconds.
    fn hear(&mut self, at: f64, kind: &Kind) {
        match kind {
            Kind::Song { title, .. } => {
                self.close_all(at);
                self.next = Some(title.clone());
                self.going = None;
            }
            Kind::Place { seconds, speed } => {
                self.going = Some(Going {
                    at,
                    seconds: *seconds,
                    speed: *speed,
                });
                if *speed == 0.0 {
                    Self::close(&mut self.section, &mut self.sections, at);
                    self.stopped.get_or_insert(at);
                    return;
                }
                self.stopped = None;
                if let Some(name) = self.next.take() {
                    self.song = Some(Stretch { name, from: at });
                }
            }
            Kind::Section { name, pass } => {
                Self::close(&mut self.section, &mut self.sections, at);
                let name = if *pass > 1 { format!("{name} ({pass})") } else { name.clone() };
                self.section = Some(Stretch { name, from: at });
            }
            Kind::Tempo(tempo) => self.goes_at(at, tempo),
            Kind::Marker { name, .. } if at >= 0.0 => self.markers.push((at, name.clone())),
            Kind::Device { lost: true } => self.markers.push((at, "The sound card went".into())),
            Kind::End => self.close_all(at),
            _ => {}
        }
    }

    /// A bar line where the bar heard at `at` began, or, when the song was
    /// put in the middle of it, where the next does.
    fn goes_at(&mut self, at: f64, tempo: &Tempo) {
        let Some(going) = self.going.filter(|going| going.speed > 0.0) else {
            return;
        };
        let bpm = tempo.bpm * going.speed;
        if bpm.is_nan() || bpm <= 0.0 || tempo.beats == 0 || tempo.unit == 0 {
            return;
        }
        let signature = TimeSignature {
            numerator: tempo.beats,
            denominator: tempo.unit,
        };
        let begun = going.at + (tempo.bar - going.seconds) / going.speed;
        let heard_from = (going.at - LATE).max(0.0);
        let mut bar = begun;
        if begun < heard_from {
            let length = signature.bar_length() * 60.0 / bpm;
            bar += length * ((heard_from - begun) / length).ceil();
            self.point(TempoPoint::new(at.max(0.0), bpm));
        }
        self.point(TempoPoint {
            signature: Some(signature),
            ..TempoPoint::new(bar, bpm)
        });
    }

    /// `point` after those before it: one still to come when it was said is
    /// what the song didn't get to.
    fn point(&mut self, point: TempoPoint) {
        while self.tempo.pop_if(|last| last.at >= point.at - 0.001).is_some() {}
        self.tempo.push(point);
    }
}

/// `at`, or the bar line it's a moment after.
fn on_the_bar(tempo: &TempoMap, at: f64) -> f64 {
    let bar = tempo.bar_at(Seconds(at));
    let line = tempo.seconds_at_bar(tempo_map::BarPosition {
        beat: 1,
        fraction: 0.0,
        ..bar
    });
    if (0.0..LATE).contains(&(at - line.0)) { line.0 } else { at }
}

/// The song `show` is, its files in `folder`, as its log's `lines` say it
/// went.
pub fn laid_out(show: &Show, lines: &[Line], folder: &Path) -> Vec<ProjectAction> {
    let rate = f64::from(show.rate.max(1));
    let mut played = Played::default();
    let began = show.pieces.iter().find_map(|piece| piece.clock);
    let ended = show.pieces.iter().rev().find_map(|piece| Some(piece.clock? + piece.frames?));
    if let (Some(began), Some(ended)) = (began, ended) {
        // The log goes on longer than the recording at either end.
        for line in lines.iter().take_while(|line| line.frame <= ended) {
            let at = match began.checked_sub(line.frame) {
                Some(early @ 1..) => -(early as f64),
                _ => show.frame_of(line.frame).map_or(0.0, |frame| frame as f64),
            };
            played.hear(at / rate, &line.kind);
        }
    }
    played.close_all(show.frames() as f64 / rate);

    let mut actions = sounds(show, folder);
    let bpm = played.tempo.first().map_or(120.0, |point| point.bpm);
    let signature = played
        .tempo
        .iter()
        .find_map(|point| point.signature)
        .unwrap_or(TimeSignature::COMMON);
    let tempo = TempoMap::from_points(bpm, signature, played.tempo.iter().copied());
    actions.push(ProjectAction::Tempo(TempoAction::ReplaceTempoMap {
        bpm,
        signature,
        points: played.tempo,
    }));

    let mut ids = 1..;
    let mut id = move || MarkId(ids.next().expect("it never ends"));
    let mut mark = |action| actions.push(ProjectAction::Marker(action));
    for (lane, name) in [(SONGS, "Songs"), (SECTIONS, "Sections"), (MARKERS, "Markers")] {
        mark(MarkerAction::NameRulerLane { lane, name: name.into() });
    }
    for (lane, stretches) in [(SONGS, played.songs), (SECTIONS, played.sections)] {
        for (stretch, end) in stretches {
            let (start, end) = (on_the_bar(&tempo, stretch.from.max(0.0)), on_the_bar(&tempo, end));
            if end > start {
                mark(MarkerAction::AddRegion {
                    region: Region {
                        lane: Some(lane),
                        ..Region::new(id(), start, end, stretch.name)
                    },
                });
            }
        }
    }
    for (at, name) in played.markers {
        mark(MarkerAction::AddMarker {
            marker: Marker {
                lane: Some(MARKERS),
                ..Marker::new(id(), at, name)
            },
        });
    }
    actions
}

/// The tracks, and the files on them.
fn sounds(show: &Show, folder: &Path) -> Vec<ProjectAction> {
    let rate = f64::from(show.rate.max(1));
    let mut sources: Vec<(&str, &Source)> = Vec::new();
    for file in show.pieces.iter().flat_map(|piece| &piece.files) {
        if !sources.contains(&(file.name.as_str(), &file.of)) {
            sources.push((&file.name, &file.of));
        }
    }
    let has_inputs = sources.iter().any(|(_, of)| matches!(of, Source::Input { .. }));
    let mut actions = Vec::new();
    for ((name, of), n) in sources.iter().zip(1..) {
        let id = TrackId(n);
        actions.push(ProjectAction::Track(TrackAction::AddTrack {
            track: Track::new(id, *name),
        }));
        if has_inputs && matches!(of, Source::Print(_)) {
            actions.push(ProjectAction::Mixer(MixerAction::SetMute {
                id: StripId::Track(id),
                muted: true,
            }));
        }
    }
    let mut items = 1..;
    for piece in &show.pieces {
        let frames = piece.frames.unwrap_or(0);
        if frames == 0 {
            continue;
        }
        for file in &piece.files {
            let track = sources.iter().position(|source| *source == (file.name.as_str(), &file.of));
            let track = TrackId(track.expect("every file's source is listed") as u64 + 1);
            let id = ItemId(items.next().expect("it never ends"));
            let media = AudioItem::new(folder.join(&file.file).display().to_string());
            let item = media.item(id, track, piece.at as f64 / rate, frames as f64 / rate);
            actions.push(ProjectAction::Item(ItemAction::AddItem { item }));
        }
    }
    actions
}

#[cfg(test)]
mod tests;
