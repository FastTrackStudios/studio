//! Item timebase, as REAPER has it: what a tempo change does to an item,
//! and how positions inside an item map to project time.
//!
//! - [`Timebase`]: the four modes. **Time**: a tempo change leaves the item
//!   where it is. **Beats** (REAPER's "beats (position, length, rate)"): it
//!   stays on its beats, start and end, and plays faster or slower to fill
//!   them. **Beats, position only**: its start stays on its beat, its length
//!   and rate stay as they are. **Beats, auto-stretch**: like beats, and
//!   its content is stretched along every tempo change inside it.
//! - Three levels: the project's default ([`Timebases::project`]), a
//!   track's override ([`Timebases::track`]), an item's override (the
//!   item's own `timebase` field). [`resolve`] walks item → track →
//!   project, as REAPER's `-1` ("use the track's / the project's default")
//!   does.
//! - [`Ruler`]: what an item's content is measured in. Audio is in seconds;
//!   MIDI is in quarter notes of the project's tempo; a MIDI item that
//!   ignores the project tempo (REAPER's `IGNTEMPO 1 <bpm> <num> <den>`) is
//!   in quarter notes of its own tempo, with its own meter.
//! - [`Placed`]: an item as these rules need it, and the rules:
//!   [`Placed::pin`] (where it is in beats), [`Placed::retime`] (where it is
//!   after a tempo edit), [`Placed::content_beats_at`] and
//!   [`Placed::time_of_content_beats`] (inside it ↔ project time).
//!
//! **How a position is stored, so both modes are exact.** An item keeps its
//! place in seconds (what the engine plays and an imported project holds)
//! and, while its timebase is a beats mode, its place in beats as well
//! ([`BeatPlace`]). The one that's in the item's own timebase is the truth:
//! seconds for a time item, beats for a beats item. After an edit that
//! moves the item the beats are pinned again from the seconds
//! ([`Placed::pin`]); after a tempo edit the seconds are worked out again
//! from the beats ([`Placed::retime`]). So a tempo edit and a move made at
//! once by two people merge exactly: the tempo map and the item's beats
//! are separate facts, and the seconds follow from them.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tempo_map::{MAX_BPM, MIN_BPM, TempoMap, TimeSignature};
use time::{Beats, Seconds};
use track::{TrackId, Tracks};

/// The slowest and fastest an item plays: `item`'s range, repeated here so
/// a retimed rate stays playable without this crate depending on `item`.
pub const MIN_RATE: f64 = 0.01;
pub const MAX_RATE: f64 = 100.0;

/// Closer than this, in seconds, is the same place: a re-worked-out place
/// within it keeps the stored one, so reading a document twice gives the
/// same numbers.
pub const SAME_PLACE: f64 = 1e-9;

/// What a tempo change does to an item.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Timebase {
    /// It stays at its time, its length and its rate.
    #[default]
    Time,
    /// Its start and end stay on their beats; its rate changes to fill
    /// them (content in seconds), or its content follows the beats anyway
    /// (content in project beats). REAPER's "beats (position, length, rate)".
    Beats,
    /// Its start stays on its beat; its length and rate stay.
    BeatsPosition,
    /// As [`Beats`](Timebase::Beats), and its content is stretched along
    /// every tempo change inside it. REAPER's "beats (auto-stretch at tempo
    /// changes)".
    BeatsStretch,
}

impl Timebase {
    /// Whether the item's place in beats is what's kept.
    pub fn follows_beats(self) -> bool {
        match self {
            Timebase::Time => false,
            Timebase::Beats | Timebase::BeatsPosition | Timebase::BeatsStretch => true,
        }
    }

    /// From REAPER's numbers: `BEAT`/`C_BEATATTACHMODE` (-1 inherit, 0 time,
    /// 1 beats, 2 beats position only) and `C_AUTOSTRETCH` (only with 1).
    /// `None` is "inherit"; an unknown number inherits too.
    pub fn from_reaper(mode: i32, auto_stretch: bool) -> Option<Timebase> {
        match (mode, auto_stretch) {
            (0, _) => Some(Timebase::Time),
            (1, false) => Some(Timebase::Beats),
            (1, true) => Some(Timebase::BeatsStretch),
            (2, _) => Some(Timebase::BeatsPosition),
            _ => None,
        }
    }

    /// REAPER's numbers for it: the mode and whether auto-stretch is on.
    pub fn to_reaper(self) -> (i32, bool) {
        match self {
            Timebase::Time => (0, false),
            Timebase::Beats => (1, false),
            Timebase::BeatsStretch => (1, true),
            Timebase::BeatsPosition => (2, false),
        }
    }
}

/// The item's own timebase if it has one, else its track's, else the
/// project's: REAPER's item `-1` then track `-1`.
pub fn resolve(item: Option<Timebase>, track: Option<Timebase>, project: Timebase) -> Timebase {
    item.or(track).unwrap_or(project)
}

/// What an item's content is measured in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "ruler", rename_all = "snake_case")]
pub enum Ruler {
    /// Seconds: recorded audio.
    #[default]
    Time,
    /// Quarter notes of the project's tempo: MIDI, which plays faster when
    /// the song does.
    Project,
    /// Quarter notes of its own tempo and meter, whatever the project's:
    /// REAPER's "ignore project tempo, use this tempo and time signature".
    Own { bpm: f64, signature: TimeSignature },
}

impl Ruler {
    /// A tempo the map allows and a meter it can count.
    pub fn is_valid(&self) -> bool {
        match self {
            Ruler::Time | Ruler::Project => true,
            Ruler::Own { bpm, signature } => (MIN_BPM..=MAX_BPM).contains(bpm) && signature_is_valid(*signature),
        }
    }

    /// The item's own tempo map, for its own ruler (bars and beats inside
    /// it): `None` unless it has one.
    pub fn own_map(&self) -> Option<TempoMap> {
        match self {
            Ruler::Own { bpm, signature } => Some(TempoMap::constant(*bpm, *signature)),
            Ruler::Time | Ruler::Project => None,
        }
    }

    /// From REAPER's `IGNTEMPO <on> <bpm> <num> <den>` on a MIDI source.
    pub fn from_igntempo(on: bool, bpm: f64, numerator: u32, denominator: u32) -> Ruler {
        if on {
            Ruler::Own {
                bpm,
                signature: TimeSignature::new(numerator, denominator),
            }
        } else {
            Ruler::Project
        }
    }
}

fn signature_is_valid(signature: TimeSignature) -> bool {
    (1..=64).contains(&signature.numerator) && signature.denominator.is_power_of_two() && signature.denominator <= 64
}

/// Where an item is in beats: quarter notes from the song's start.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BeatPlace {
    pub position: f64,
    pub length: f64,
}

/// An item as the timebase rules need it. Seconds are the timeline's;
/// `offset` is seconds of content, as `item::Item::offset`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    pub position: f64,
    pub length: f64,
    pub offset: f64,
    pub rate: f64,
    pub fade_in: f64,
    pub fade_out: f64,
    /// Its timebase, resolved ([`resolve`]).
    pub timebase: Timebase,
    pub ruler: Ruler,
    /// Its place in beats, when its timebase keeps one.
    pub beats: Option<BeatPlace>,
}

impl Placed {
    /// Its place in beats on `tempo`, worked out from its seconds. `None`
    /// for a time item.
    pub fn pin(&self, tempo: &TempoMap) -> Option<BeatPlace> {
        self.timebase.follows_beats().then(|| {
            let start = tempo.beats_at(Seconds(self.position)).0;
            let end = tempo.beats_at(Seconds(self.position + self.length)).0;
            BeatPlace {
                position: start,
                length: end - start,
            }
        })
    }

    /// The item on `tempo` (a tempo map after an edit), by its timebase:
    ///
    /// | timebase | start | length | rate |
    /// |---|---|---|---|
    /// | time | stays | stays | stays |
    /// | beats position only | on its beat | stays | stays |
    /// | beats, beats auto-stretch | on its beat | to its end beat | content in seconds: scaled so the same content fills it; in project beats: stays |
    ///
    /// Fades keep their seconds, shrunk together if they'd no longer fit. A
    /// rate is kept inside [`MIN_RATE`]..=[`MAX_RATE`]. Places within
    /// [`SAME_PLACE`] of the stored ones keep the stored ones. An item with
    /// no beat place yet is pinned first (its place doesn't move).
    pub fn retime(&self, tempo: &TempoMap) -> Placed {
        let Some(beats) = self.beats.or_else(|| self.pin(tempo)) else {
            return *self;
        };
        let mut next = Placed {
            beats: Some(beats),
            ..*self
        };
        let start = keep_if_close(self.position, tempo.seconds_at(Beats(beats.position)).0);
        next.position = start;
        match self.timebase {
            Timebase::Time => return *self,
            Timebase::BeatsPosition => {}
            Timebase::Beats | Timebase::BeatsStretch => {
                let end = keep_if_close(
                    self.position + self.length,
                    tempo.seconds_at(Beats(beats.position + beats.length)).0,
                );
                next.length = end - start;
                // Keep each fade's share of the item through the whole
                // drag, including the way back to the original tempo.
                if self.length > 0.0 && next.length > 0.0 {
                    let stretch = next.length / self.length;
                    next.fade_in *= stretch;
                    next.fade_out *= stretch;
                }
                if next.length > 0.0 && self.ruler != Ruler::Project {
                    next.rate = (self.rate * self.length / next.length).clamp(MIN_RATE, MAX_RATE);
                }
            }
        }
        let fades = next.fade_in + next.fade_out;
        if fades > next.length && fades > 0.0 {
            let shrink = next.length / fades;
            next.fade_in *= shrink;
            next.fade_out *= shrink;
        }
        next
    }

    /// Seconds of content per beat, for an auto-stretched item: its content
    /// spread evenly over its beats.
    fn stretch(&self) -> Option<(BeatPlace, f64)> {
        match (self.timebase, self.beats) {
            (Timebase::BeatsStretch, Some(beats)) if beats.length > 0.0 => Some((beats, self.length * self.rate / beats.length)),
            _ => None,
        }
    }

    /// How far into its content (seconds of content) project time `at` is,
    /// for content measured in seconds or in its own beats. An
    /// auto-stretched item moves through its content in step with the
    /// beats; any other at its rate.
    pub fn content_seconds_at(&self, tempo: &TempoMap, at: Seconds) -> f64 {
        match self.stretch() {
            Some((beats, per_beat)) => self.offset + per_beat * (tempo.beats_at(at).0 - beats.position),
            None => self.offset + (at.0 - self.position) * self.rate,
        }
    }

    /// The project time at which content second `content` plays: the
    /// inverse of [`content_seconds_at`](Self::content_seconds_at).
    pub fn time_of_content_seconds(&self, tempo: &TempoMap, content: f64) -> Seconds {
        match self.stretch() {
            Some((beats, per_beat)) => tempo.seconds_at(Beats(beats.position + (content - self.offset) / per_beat)),
            None => Seconds(self.position + (content - self.offset) / self.rate),
        }
    }

    /// The part of it from `start` to `end`, playing there what the whole
    /// does: its offset and rate are worked out again where it starts, as
    /// both are counted from there.
    #[must_use]
    pub fn part(&self, tempo: &TempoMap, start: f64, end: f64) -> Placed {
        let mut part = Placed {
            position: start,
            length: end - start,
            ..*self
        };
        part.beats = self.beats.and_then(|_| part.pin(tempo));
        if let (Some((_, per_beat)), Some(beats)) = (self.stretch(), part.beats)
            && part.length > 0.0
            && self.ruler != Ruler::Project
        {
            part.rate = per_beat * beats.length / part.length;
        }
        part.offset = match self.ruler {
            Ruler::Project => {
                let beats = self.content_beats_at(tempo, Seconds(start)).map_or(0.0, |beats| beats.0);
                beats * 60.0 / tempo.tempo_at(Seconds(start))
            }
            Ruler::Time | Ruler::Own { .. } => self.content_seconds_at(tempo, Seconds(start)),
        };
        part
    }

    /// The content's offset in its own quarter notes, for content in
    /// project beats: the offset's seconds at the tempo where the item
    /// starts. (Exact while the tempo doesn't change at the item's start;
    /// REAPER keeps a MIDI take's start offset in seconds too.)
    fn offset_beats(&self, tempo: &TempoMap) -> f64 {
        self.offset * tempo.tempo_at(Seconds(self.position)) / 60.0
    }

    /// Which quarter note of its content plays at project time `at`.
    /// `None` for content in seconds (audio has no beats of its own).
    ///
    /// - Own ruler: its content seconds at its own tempo.
    /// - Project ruler: content beat 0 sits at the item's start beat less
    ///   its offset, and content beats pass at the item's rate.
    pub fn content_beats_at(&self, tempo: &TempoMap, at: Seconds) -> Option<Beats> {
        match self.ruler {
            Ruler::Time => None,
            Ruler::Own { bpm, .. } => Some(Beats(self.content_seconds_at(tempo, at) * bpm / 60.0)),
            Ruler::Project => {
                let since = tempo.beats_at(at).0 - tempo.beats_at(Seconds(self.position)).0;
                Some(Beats(self.offset_beats(tempo) + since * self.rate))
            }
        }
    }

    /// The project time at which quarter note `inner` of its content plays:
    /// the inverse of [`content_beats_at`](Self::content_beats_at). `None`
    /// for content in seconds.
    pub fn time_of_content_beats(&self, tempo: &TempoMap, inner: Beats) -> Option<Seconds> {
        match self.ruler {
            Ruler::Time => None,
            Ruler::Own { bpm, .. } => Some(self.time_of_content_seconds(tempo, inner.0 * 60.0 / bpm)),
            Ruler::Project => {
                let start = tempo.beats_at(Seconds(self.position)).0;
                Some(tempo.seconds_at(Beats(start + (inner.0 - self.offset_beats(tempo)) / self.rate)))
            }
        }
    }
}

fn keep_if_close(stored: f64, worked_out: f64) -> f64 {
    if (stored - worked_out).abs() <= SAME_PLACE {
        stored
    } else {
        worked_out
    }
}

/// The project's default timebase and each track's override.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Timebases {
    /// For every item whose track and itself don't say. REAPER's project
    /// setting "timebase for items/envelopes/markers" (`TIMELOCKMODE`).
    #[serde(default)]
    pub project: Timebase,
    /// Tracks that say, by id.
    #[serde(default)]
    tracks: BTreeMap<TrackId, Timebase>,
}

impl Timebases {
    /// From whatever a merged document or an importer holds: overrides for
    /// tracks that are gone are dropped.
    pub fn from_parts(project: Timebase, tracks: impl IntoIterator<Item = (TrackId, Timebase)>, known: &Tracks) -> Timebases {
        Timebases {
            project,
            tracks: tracks.into_iter().filter(|(track, _)| known.get(*track).is_some()).collect(),
        }
    }

    /// A track's override, if it has one.
    pub fn track(&self, track: TrackId) -> Option<Timebase> {
        self.tracks.get(&track).copied()
    }

    /// Every track override, by track.
    pub fn tracks(&self) -> impl Iterator<Item = (TrackId, Timebase)> + '_ {
        self.tracks.iter().map(|(track, timebase)| (*track, *timebase))
    }

    /// The timebase an item on `track` with override `item` has.
    pub fn resolve(&self, item: Option<Timebase>, track: TrackId) -> Timebase {
        resolve(item, self.track(track), self.project)
    }

    /// Without a removed track's override.
    pub fn without_track(mut self, track: TrackId) -> Timebases {
        self.tracks.remove(&track);
        self
    }

    /// The timebases after `action`, or why it's refused.
    pub fn apply(&self, tracks: &Tracks, action: &TimebaseAction) -> Result<Timebases, TimebaseError> {
        let mut next = self.clone();
        match action {
            TimebaseAction::SetProjectTimebase { timebase } => next.project = *timebase,
            TimebaseAction::SetTrackTimebase { track, timebase } => {
                if tracks.get(*track).is_none() {
                    return Err(TimebaseError::NoSuchTrack { track: *track });
                }
                match timebase {
                    Some(timebase) => next.tracks.insert(*track, *timebase),
                    None => next.tracks.remove(track),
                };
            }
        }
        Ok(next)
    }
}

/// Setting the project's and a track's timebase. An item's own is an item
/// action (`set_item_timebase`), as its field is the item's.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum TimebaseAction {
    /// Set the project's default timebase for items.
    SetProjectTimebase { timebase: Timebase },
    /// Set a track's timebase for its items, or `null` to use the project's.
    SetTrackTimebase { track: TrackId, timebase: Option<Timebase> },
}

/// Why a timebase action, or a ruler, was refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum TimebaseError {
    #[error("there's no track {} to set a timebase on", track.0)]
    NoSuchTrack { track: TrackId },
    #[error("an item's own tempo of {bpm} is outside {MIN_BPM} to {MAX_BPM}, or its meter isn't one")]
    BadRuler { bpm: f64 },
}

/// The JSON Schema of [`TimebaseAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(TimebaseAction)
}

#[cfg(test)]
mod tests;
