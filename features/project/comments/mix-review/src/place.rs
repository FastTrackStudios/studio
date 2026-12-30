//! Where a comment is, said both ways: an agent's bar, section or clock as
//! seconds, and a second as its bar, its section and what was playing.

use std::collections::BTreeMap;

use comment::{
    CommentError,
    ask::{InMusic, Place, WhichTrack},
};
use marker::Region;
use mixer::Pass;
use project::ProjectState;
use serde::Serialize;
use tempo_map::TempoMap;
use track::TrackId;

/// Named when a track isn't found, at most this many.
const SUGGESTED: usize = 8;

/// A moment, as it's read: on the clock, in seconds, by bar and beat (from 1).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Spot {
    pub time: String,
    pub seconds: f64,
    pub bar: i32,
    pub beat: f64,
}

impl Spot {
    pub(crate) fn at(tempo: &TempoMap, seconds: f64) -> Spot {
        let (bar, beat) = song_place::bar_and_beat(tempo, seconds);
        Spot {
            time: clock(seconds),
            seconds: song_place::round(seconds),
            bar,
            beat,
        }
    }
}

/// `1:12.4`: minutes, seconds and tenths.
#[must_use]
pub fn clock(seconds: f64) -> String {
    let tenths = (seconds.max(0.0) * 10.0).round() as u64;
    let (seconds, tenth) = (tenths / 10, tenths % 10);
    match seconds / 3600 {
        0 => format!("{}:{:02}.{tenth}", seconds / 60, seconds % 60),
        hours => format!("{hours}:{:02}:{:02}.{tenth}", seconds / 60 % 60, seconds % 60),
    }
}

/// The section a comment is in: the 2nd Chorus is `Chorus`, 2.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Section {
    pub name: String,
    pub nth: usize,
}

impl Section {
    pub(crate) fn at(song: &ProjectState, seconds: f64) -> Option<Section> {
        song_place::section_at(song, seconds).map(|(name, nth, _, _)| Section { name, nth })
    }
}

/// Tracks heard at a place, by the top folder they're in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Playing {
    /// None: tracks in no folder.
    #[serde(rename = "in", skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    pub tracks: Vec<String>,
}

/// Which tracks the mix lets through, and the folder each is in.
pub(crate) struct Heard(Vec<TrackId>, BTreeMap<TrackId, TrackId>);

impl Heard {
    pub(crate) fn in_song(song: &ProjectState) -> Heard {
        let passes = song.solo_mix().passes(&song.tracks, &song.routing);
        let tracks = song.tracks.all();
        let on = |n: usize| passes.as_ref().is_none_or(|passes| passes.get(n) != Some(&Pass::Off));
        let heard = tracks
            .iter()
            .enumerate()
            .filter(|(n, track)| on(*n) && !song.mixer.strip(track.id).muted)
            .map(|(_, track)| track.id)
            .collect();
        let parent = |id: TrackId| song.tracks.get(id).and_then(|track| track.parent);
        // At most as deep as there are tracks, whatever a merge left.
        let top = |id: TrackId| std::iter::successors(parent(id), |id| parent(*id)).take(tracks.len()).last();
        Heard(heard, tracks.iter().filter_map(|track| Some((track.id, top(track.id)?))).collect())
    }

    /// The tracks with something sounding from `from` to `to`, in track order.
    pub(crate) fn between(&self, song: &ProjectState, from: f64, to: f64) -> Vec<Playing> {
        let sounds = |track: TrackId| {
            song.items.all().iter().any(|item| {
                item.track == track
                    && !item.muted
                    && matches!(item.kind.as_str(), "audio" | "midi")
                    && item.end() > from
                    && item.position < to
                    && song.is_heard(item)
            })
        };
        let name = |id: TrackId| song.tracks.get(id).map(|track| track.name.clone());
        let mut playing: Vec<(Option<TrackId>, Playing)> = Vec::new();
        for track in self.0.iter().copied().filter(|track| sounds(*track)) {
            let folder = self.1.get(&track).copied();
            let tracks = name(track).unwrap_or_default();
            match playing.iter_mut().find(|(of, _)| *of == folder) {
                Some((_, in_it)) => in_it.tracks.push(tracks),
                None => playing.push((
                    folder,
                    Playing {
                        folder: folder.and_then(name),
                        tracks: vec![tracks],
                    },
                )),
            }
        }
        playing.into_iter().map(|(_, playing)| playing).collect()
    }
}

/// From the start of the bar `at` is in to the start of the next.
pub(crate) fn bar_around(tempo: &TempoMap, at: f64) -> (f64, f64) {
    let (bar, _) = song_place::bar_and_beat(tempo, at);
    let start = |bar| song_place::seconds_of_bar(tempo, bar, 1.0);
    (start(bar), start(bar + 1))
}

fn no_such(why: impl Into<String>) -> CommentError {
    CommentError::NoSuchPlace { why: why.into() }
}

/// Where `place` starts, in seconds.
pub(crate) fn start(song: &ProjectState, place: &Place) -> Result<f64, CommentError> {
    match place {
        Place::Seconds(seconds) if seconds.is_finite() && *seconds >= 0.0 => Ok(*seconds),
        Place::Seconds(_) => Err(CommentError::NotATime),
        Place::Clock(text) => read_clock(text).ok_or_else(|| no_such(format!("\"{text}\" isn't a time: write it as \"1:12.4\""))),
        Place::Music(music) => in_music(song, music),
    }
}

/// Where a range up to `place` ends: a section's end when it names a whole
/// section, else where it starts.
pub(crate) fn end(song: &ProjectState, place: &Place) -> Result<f64, CommentError> {
    match place {
        Place::Music(InMusic {
            section: Some(name),
            nth,
            bar: None,
            beat: None,
        }) => section(song, name, *nth).map(|region| region.end),
        _ => start(song, place),
    }
}

fn in_music(song: &ProjectState, music: &InMusic) -> Result<f64, CommentError> {
    let (bar, beat) = (music.bar.unwrap_or(1), music.beat.unwrap_or(1.0));
    if bar < 1 || !beat.is_finite() || beat < 1.0 {
        return Err(no_such("bars and beats count from 1"));
    }
    match &music.section {
        Some(name) => {
            let region = section(song, name, music.nth)?;
            if (bar, beat) == (1, 1.0) {
                return Ok(region.start);
            }
            let (first, _) = song_place::bar_and_beat(&song.tempo, region.start);
            Ok(song_place::seconds_of_bar(&song.tempo, first.saturating_add(bar - 1), beat))
        }
        None if music.bar.is_none() => Err(no_such(
            "say a place as {\"bar\": 33}, {\"section\": \"Chorus\", \"nth\": 2}, \"1:12.4\" or seconds",
        )),
        None => Ok(song_place::seconds_of_bar(&song.tempo, bar, beat)),
    }
}

fn section<'a>(song: &'a ProjectState, name: &str, nth: Option<u32>) -> Result<&'a Region, CommentError> {
    let nth = nth.unwrap_or(1).max(1) as usize;
    let same = |region: &&Region| region.name.trim().to_lowercase() == name.trim().to_lowercase();
    song.marks.regions().iter().filter(same).nth(nth - 1).ok_or_else(|| {
        let names: Vec<&str> = song.marks.regions().iter().map(|region| region.name.trim()).collect();
        no_such(if names.is_empty() {
            "the song has no sections: use a bar or a time".to_owned()
        } else {
            format!("there's no {name} number {nth}; the sections are: {}", names.join(", "))
        })
    })
}

/// `1:12.4`, `72.4` or `1:02:03`, in seconds.
fn read_clock(text: &str) -> Option<f64> {
    let mut parts = text.trim().rsplit(':');
    let seconds: f64 = parts.next()?.trim().parse().ok()?;
    let mut total = seconds;
    for (n, part) in parts.enumerate() {
        let whole: u32 = part.trim().parse().ok()?;
        total += f64::from(whole) * [60.0, 3600.0].get(n)?;
    }
    (seconds.is_finite() && seconds >= 0.0).then_some(total)
}

/// The one track `which` is.
pub(crate) fn track(song: &ProjectState, which: &WhichTrack) -> Result<TrackId, CommentError> {
    let none = |why: String| CommentError::NoOneTrack { why };
    let tracks = song.tracks.all();
    match which {
        WhichTrack::Id(id) => song
            .tracks
            .get(*id)
            .map(|track| track.id)
            .ok_or_else(|| none(format!("there's no track {}", id.0))),
        WhichTrack::Name(name) => {
            let wanted = name.trim().to_lowercase();
            let same: Vec<TrackId> = tracks
                .iter()
                .filter(|track| track.name.trim().to_lowercase() == wanted)
                .map(|track| track.id)
                .collect();
            match same.as_slice() {
                [one] => Ok(*one),
                [] => {
                    let near: Vec<&str> = tracks
                        .iter()
                        .map(|track| track.name.as_str())
                        .filter(|name| !wanted.is_empty() && name.to_lowercase().contains(&wanted))
                        .take(SUGGESTED)
                        .collect();
                    Err(none(if near.is_empty() {
                        format!("there's no track called {name}")
                    } else {
                        format!("there's no track called {name}; near it: {}", near.join(", "))
                    }))
                }
                several => {
                    let ids: Vec<String> = several.iter().map(|id| id.0.to_string()).collect();
                    Err(none(format!(
                        "{} tracks are called {name}: say which by its number, {}",
                        ids.len(),
                        ids.join(", ")
                    )))
                }
            }
        }
    }
}
