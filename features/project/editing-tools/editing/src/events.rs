//! Detected events: what a detector (or a hand) found in an edit group's
//! recordings. An event is one musical event heard on one or more of the
//! group's tracks (a stroke heard by its close mic, its key track and the
//! room; a bass note on its DI and its amp), so it has **one id across
//! them**: the old `HitMark` on every recording of a piece, one id each
//! (`daw-proto` `TakeMarker::hit` at `6985ad98f`).
//!
//! An event's **class** is a label from whatever found it (a detector's
//! output, a preset's class): `Kick` and `Snare` are the drums preset's
//! data, never this contract's vocabulary.
//!
//! Times are where the event was **recorded**, project seconds as the
//! recording lies on the source lane. Where it plays now, after an edit, is
//! derived from the edit lane's items and never stored.

use alloc::{collections::BTreeSet, string::String};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub use crate::plan::Heard;

/// An event's id: chosen by the detector, stable across the group's
/// tracks. The old ids (`e5.kick.0001@-1500~420134`) end in their take's
/// key after `~`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct EventId(pub String);

impl EventId {
    pub fn new(id: impl Into<String>) -> EventId {
        EventId(id.into())
    }

    /// This id, or the first like it that isn't `taken`: another stroke
    /// where one was that has gone somewhere else.
    #[must_use]
    pub fn beside(&self, taken: impl Fn(&EventId) -> bool) -> EventId {
        let (stroke, take) = self
            .0
            .rsplit_once('~')
            .map_or((&*self.0, None), |(stroke, take)| (stroke, Some(take)));
        let other = |n: u32| match take {
            Some(take) => EventId(alloc::format!("{stroke}+{n}~{take}")),
            None => EventId(alloc::format!("{stroke}+{n}")),
        };
        let mut id = self.clone();
        let mut n = 0;
        while taken(&id) {
            n += 1;
            id = other(n);
        }
        id
    }

    /// The take key the id carries after its last `~`, if any.
    #[must_use]
    pub fn take(&self) -> Option<&str> {
        self.0.rsplit_once('~').map(|(_, take)| take)
    }
}

/// A class of event, as data: `Kick` in the drums preset, `Note` for a
/// bass, `Hit` from a plain onset detector.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct ClassLabel(pub String);

impl ClassLabel {
    pub fn new(label: impl Into<String>) -> ClassLabel {
        ClassLabel(label.into())
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Which take an event was played in: its pass, as comping names takes.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct TakeKey(pub String);

/// What is known about an event, besides where it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Flag {
    /// Much quieter than its class's strokes around it (a ghost note).
    Ghost,
    /// One of two strokes so close they are one gesture (a flam, a bounce).
    #[serde(alias = "flam")]
    Pair,
    /// Heard on this class's source, but played by another class.
    Bleed,
    /// The detector wasn't sure: one to look at.
    Unsure,
    /// A second detection of one stroke (a key track firing twice).
    FalseDouble,
}

/// Who put an event there, or what was decided about it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// Found, not yet looked at: a new detection replaces it.
    #[default]
    Auto,
    /// Placed by hand: never replaced by a detection.
    Manual,
    /// Found and checked: kept by every detection.
    Approved,
}

impl Origin {
    /// Whether a detection run may replace it.
    #[must_use]
    pub fn replaceable(self) -> bool {
        matches!(self, Origin::Auto)
    }
}

/// How an event moves with another instead of being cut on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RideKind {
    /// A grace note of the leader: rides its slice, no cut of its own
    /// (old `grace_of`).
    Grace,
    /// One of a pair with the leader: the quieter rides the louder (old
    /// `flam_with`).
    Pair,
}

/// An event riding another.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Ride {
    pub leader: EventId,
    pub kind: RideKind,
}

/// One detected (or placed) event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Event {
    pub id: EventId,
    pub class: ClassLabel,
    /// Where it was recorded: project seconds as the source lane plays it.
    pub at: f64,
    #[serde(default)]
    pub take: TakeKey,
    /// Its peak, dBFS.
    #[serde(default)]
    pub peak_db: f64,
    /// 0..1: how sure the detector was.
    #[serde(default = "sure")]
    pub confidence: f64,
    #[serde(default)]
    pub heard: Heard,
    #[serde(default)]
    pub flags: BTreeSet<Flag>,
    #[serde(default)]
    pub origin: Origin,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub ride: Option<Ride>,
    /// Where a hand placed it to play (a placement's memory: put back after
    /// a requantize that keeps hand placements), project seconds.
    #[serde(default)]
    pub placed: Option<f64>,
    /// Where it was first marked (heard by a detector, or added by hand),
    /// when a hand has moved its marker since or checked one it added: the same stroke, heard there
    /// again, is this event and no new one, and a slice cut there plays it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub found_at: Option<f64>,
    /// A velocity set by hand, winning over the one its peak gives when it
    /// is written as a note.
    #[serde(default)]
    pub velocity: Option<u8>,
}

/// Two times this close, seconds, are one stroke of a class: well under
/// the closest two strokes a hand plays, over what two ways of placing an
/// attack differ by.
pub const SAME_STROKE: f64 = 0.010;

fn sure() -> f64 {
    1.0
}

impl Event {
    /// An event of `class` recorded at `at`, found by a detector, nothing
    /// else known.
    pub fn new(id: EventId, class: ClassLabel, at: f64) -> Event {
        Event {
            id,
            class,
            at,
            take: TakeKey::default(),
            peak_db: 0.0,
            confidence: 1.0,
            heard: Heard::Unknown,
            flags: BTreeSet::new(),
            origin: Origin::Auto,
            note: String::new(),
            ride: None,
            placed: None,
            found_at: None,
            velocity: None,
        }
    }

    /// Whether a stroke of `class` heard at `at` is this event, heard again:
    /// within [`SAME_STROKE`] of where it is or of where it was first heard.
    #[must_use]
    pub fn is_heard_at(&self, class: &ClassLabel, at: f64) -> bool {
        &self.class == class
            && [Some(self.at), self.found_at]
                .into_iter()
                .flatten()
                .any(|mine| (mine - at).abs() < SAME_STROKE)
    }

    /// Whether a detection run may replace it: found, and nothing decided
    /// about it. One placed by hand has been.
    #[must_use]
    pub fn replaceable(&self) -> bool {
        self.origin.replaceable() && self.placed.is_none()
    }

    /// This event, found where `was` was found before: what a hand wrote on
    /// that (its velocity, a note) is kept.
    #[must_use]
    pub fn heard_again(&self, was: &Event) -> Event {
        Event {
            velocity: self.velocity.or(was.velocity),
            note: if self.note.is_empty() {
                was.note.clone()
            } else {
                self.note.clone()
            },
            ..self.clone()
        }
    }

    /// Whether it rides the event `leader`.
    #[must_use]
    pub fn rides(&self, leader: &EventId) -> bool {
        self.ride.as_ref().is_some_and(|ride| ride.leader == *leader)
    }

    /// This event with its marker put at `at` by a hand: the hand's from
    /// then on, and still the stroke that was heard where it was first.
    #[must_use]
    pub fn marked_at(&self, at: f64) -> Event {
        let origin = match self.origin {
            Origin::Auto => Origin::Manual,
            decided => decided,
        };
        Event {
            at,
            origin,
            found_at: Some(self.found_at.unwrap_or(self.at)),
            // The rest was said of where it was.
            flags: self.flags.iter().copied().filter(|flag| *flag == Flag::Pair).collect(),
            ..self.clone()
        }
    }

    #[must_use]
    pub fn has(&self, flag: Flag) -> bool {
        self.flags.contains(&flag)
    }
}

/// What a [`MarkEvents`](crate::EditingAction::MarkEvents) sets: each given
/// replaces what was there (the old `HITS_MARK` arguments).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EventMark {
    /// True: checked, kept by every run; false: back to found, or to the
    /// hand's when a hand added or moved it.
    #[serde(default)]
    pub approve: Option<bool>,
    #[serde(default)]
    pub ghost: Option<bool>,
    #[serde(default)]
    pub bleed: Option<bool>,
    #[serde(default)]
    pub note: Option<String>,
    /// They ride this event: as grace notes or as one of a pair.
    #[serde(default)]
    pub ride: Option<Ride>,
    /// Clear any ride.
    #[serde(default)]
    pub no_ride: bool,
    /// How strong they play their samples, 1 to 127, over what their level
    /// gives ([`crate::strength`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub velocity: Option<u8>,
    /// As strong as measured again: a strength set by hand is forgotten.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub measured: bool,
}
