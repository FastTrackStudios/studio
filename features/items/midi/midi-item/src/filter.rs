//! Which notes an edit is for: named by id, or by what they are (#836).
//!
//! A [`NoteFilter`] is a plain value, every term optional and all of them
//! together (Cubase's Logical Editor, REAPER's event filter): any bulk edit
//! takes one as its [`Target`], so "every off-beat sixteenth on the hi-hat
//! row, softer by 20" is one action a script, a key or a second person can
//! send. [`MidiItem::matching`] is the one place a filter is read.

use alloc::vec::Vec;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::tools::{Grid, Scale};
use crate::{Body, EventId, Lane, MidiItem, Note, NoteId};

/// From `low` to `high`, both included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Span<T> {
    pub low: T,
    pub high: T,
}

impl<T: PartialOrd> Span<T> {
    #[must_use]
    pub fn holds(&self, value: &T) -> bool {
        self.low <= *value && *value <= self.high
    }
}

/// Where in a repeating cycle of grid points a note starts: on a point of
/// `grid` whose number, counted in cycles of `cycle`, is one of `steps`
/// (every second sixteenth: a sixteenth grid, a cycle of 2, step 1).
/// Notes off the grid aren't on any.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BeatPositions {
    pub grid: Grid,
    pub cycle: u32,
    pub steps: Vec<u32>,
}

/// In a scale (`inside`) or out of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct InScale {
    pub scale: Scale,
    #[serde(default = "yes")]
    pub inside: bool,
}

fn yes() -> bool {
    true
}

/// Notes by what they are: every term given must hold; none given, every
/// note. Times are ticks; a note's `time` is its start.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NoteFilter {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitches: Option<Vec<u8>>,
    /// 0 (C) to 11 (B).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitch_classes: Option<Vec<u8>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channels: Option<Vec<u8>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub velocity: Option<Span<u8>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<Span<i64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<Span<i64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beat_positions: Option<BeatPositions>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_scale: Option<InScale>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub muted: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has_notation: Option<bool>,
    /// A person chose its spelling (else the rule spells it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spelled: Option<bool>,
}

impl NoteFilter {
    /// Whether `note` (`id` in `content`) is one it means.
    #[must_use]
    pub fn holds(&self, content: &MidiItem, id: NoteId, note: &Note) -> bool {
        let among = |list: &Option<Vec<u8>>, value: u8| list.as_ref().is_none_or(|list| list.contains(&value));
        among(&self.pitches, note.pitch)
            && among(&self.pitch_classes, note.pitch % 12)
            && among(&self.channels, note.channel)
            && self.velocity.is_none_or(|span| span.holds(&note.velocity))
            && self.length.is_none_or(|span| span.holds(&note.length))
            && self.time.is_none_or(|span| span.holds(&note.start))
            && self.beat_positions.as_ref().is_none_or(|on| {
                let (point, k) = on.grid.nearest(note.start);
                on.cycle > 0 && point == note.start && on.steps.contains(&(k.rem_euclid(i64::from(on.cycle)) as u32))
            })
            && self
                .in_scale
                .as_ref()
                .is_none_or(|scale| scale.scale.contains(i32::from(note.pitch)) == scale.inside)
            && self.muted.is_none_or(|muted| note.muted == muted)
            && self
                .has_notation
                .is_none_or(|has| content.notation.get(&id).is_some_and(|list| !list.is_empty()) == has)
            && self.spelled.is_none_or(|spelled| note.spelling.is_some() == spelled)
    }

    /// Whether every term it has is one a rule can read: a beat cycle of
    /// at least 1 on a valid grid, a scale that is one.
    pub(crate) fn is_valid(&self) -> bool {
        self.beat_positions.as_ref().is_none_or(|on| on.cycle >= 1 && on.grid.is_valid())
            && self.in_scale.as_ref().is_none_or(|scale| scale.scale.check().is_ok())
    }
}

/// Channel messages by what they are: a lane, a value range, a time range.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EventFilter {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lane: Option<Lane>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channels: Option<Vec<u8>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Span<i32>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<Span<i64>>,
}

/// The notes an edit is for: a list of ids (the editor's selection, sent
/// as ids, and what a bare list reads as), or every note a filter holds
/// for, read from the content as it was before the edit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Target {
    Notes(Vec<NoteId>),
    Where { filter: NoteFilter },
}

impl From<Vec<NoteId>> for Target {
    fn from(ids: Vec<NoteId>) -> Target {
        Target::Notes(ids)
    }
}

impl<const N: usize> From<[NoteId; N]> for Target {
    fn from(ids: [NoteId; N]) -> Target {
        Target::Notes(ids.to_vec())
    }
}

impl From<NoteFilter> for Target {
    fn from(filter: NoteFilter) -> Target {
        Target::Where { filter }
    }
}

impl Default for Target {
    fn default() -> Target {
        Target::Notes(Vec::new())
    }
}

impl MidiItem {
    /// Every note `filter` holds for, in id order.
    #[must_use]
    pub fn matching(&self, filter: &NoteFilter) -> Vec<NoteId> {
        self.notes
            .iter()
            .filter(|(id, note)| filter.holds(self, **id, note))
            .map(|(id, _)| *id)
            .collect()
    }

    /// Every channel message `filter` holds for, in id order.
    #[must_use]
    pub fn matching_events(&self, filter: &EventFilter) -> Vec<EventId> {
        self.events
            .iter()
            .filter(|(_, event)| match &event.body {
                Body::Channel { channel, message, .. } => {
                    filter.lane.is_none_or(|lane| message.lane() == lane)
                        && filter.channels.as_ref().is_none_or(|list| list.contains(channel))
                        && filter.value.is_none_or(|span| span.holds(&message.value()))
                        && filter.time.is_none_or(|span| span.holds(&event.at))
                }
                _ => false,
            })
            .map(|(id, _)| *id)
            .collect()
    }

    /// The notes `target` names: its ids as given, or the filter's.
    #[must_use]
    pub fn resolve(&self, target: &Target) -> Vec<NoteId> {
        match target {
            Target::Notes(ids) => ids.clone(),
            Target::Where { filter } => self.matching(filter),
        }
    }
}
