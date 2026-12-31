//! One person's selection in the MIDI editor (#836): which notes and
//! controller points of which item they have picked. **Presence**, not
//! document: sent live to the others and drawn in the person's colour,
//! never stored and never undone (the owner's to decide whether it should
//! survive reopening; recommended live only, as razor areas are).
//!
//! Every way of selecting is a [`SelectionAction`], decided by one pure
//! [`MidiSelection::apply`] against the item's content: a click, a
//! marquee, a filter (`select_where`, through `midi_item`'s one
//! `matching`), "similar to this note", invert. A script selects exactly
//! as the editor does.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{
    collections::{BTreeMap, BTreeSet},
    vec::Vec,
};

use item::ItemId;
use midi_item::{EventFilter, EventId, MidiItem, NoteFilter, NoteId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What one person has selected in one MIDI item, and in those shown with it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct MidiSelection {
    /// The item it's in (none: nothing selected).
    #[serde(default)]
    pub item: Option<ItemId>,
    #[serde(default)]
    pub notes: BTreeSet<NoteId>,
    #[serde(default)]
    pub events: BTreeSet<EventId>,
    /// The notes selected in other items edited together with it (#842).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub more: BTreeMap<ItemId, BTreeSet<NoteId>>,
}

/// How what's picked joins what was selected.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Pick {
    /// Only these.
    #[default]
    Only,
    /// These too (shift).
    Add,
    /// Each one in if it was out, out if in (ctrl).
    Toggle,
    /// Not these.
    Remove,
}

/// What two notes share, for "select similar" (Cubase's and REAPER's).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Likeness {
    Pitch,
    PitchClass,
    Velocity,
    Length,
    Channel,
    /// The same place in the bar (by its start modulo `bar` ticks).
    BeatPosition,
}

/// Every way a person selects in the MIDI editor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum SelectionAction {
    /// These notes.
    SelectNotes {
        item: ItemId,
        notes: Vec<NoteId>,
        #[serde(default)]
        how: Pick,
    },
    /// Every note a filter holds for (REAPER's event filter, the logical
    /// editor's "find").
    SelectWhere {
        item: ItemId,
        filter: NoteFilter,
        #[serde(default)]
        how: Pick,
    },
    /// Every note like `to` in every way `by` names; `bar` is the bar's
    /// length in ticks, for a beat position.
    SelectSimilar {
        item: ItemId,
        to: NoteId,
        by: Vec<Likeness>,
        #[serde(default = "bar")]
        bar: i64,
        #[serde(default)]
        how: Pick,
    },
    /// Every note that wasn't selected, and none that was.
    InvertSelection { item: ItemId },
    /// These notes of another item too, instead of what was selected in it;
    /// what's selected elsewhere stays. None: that item's let go.
    SelectBeside {
        item: ItemId,
        #[serde(default)]
        notes: Vec<NoteId>,
    },
    /// Controller points.
    SelectEvents {
        item: ItemId,
        events: Vec<EventId>,
        #[serde(default)]
        how: Pick,
    },
    /// Controller points a filter holds for.
    SelectEventsWhere {
        item: ItemId,
        filter: EventFilter,
        #[serde(default)]
        how: Pick,
    },
    /// Nothing.
    SelectNone,
}

impl SelectionAction {
    /// The item whose content it's made against, if it names one.
    #[must_use]
    pub const fn item(&self) -> Option<ItemId> {
        use SelectionAction as A;
        match self {
            A::SelectNotes { item, .. }
            | A::SelectWhere { item, .. }
            | A::SelectSimilar { item, .. }
            | A::InvertSelection { item }
            | A::SelectBeside { item, .. }
            | A::SelectEvents { item, .. }
            | A::SelectEventsWhere { item, .. } => Some(*item),
            A::SelectNone => None,
        }
    }
}

fn bar() -> i64 {
    4 * midi_item::TICKS_PER_QUARTER
}

/// Why a selection was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum SelectionError {
    #[error("there's no note {}", note.0)]
    NoSuchNote { note: NoteId },
    #[error("there's no event {}", event.0)]
    NoSuchEvent { event: EventId },
    #[error("a bar must be at least a tick")]
    BadBar,
    #[error("say at least one way notes are alike")]
    NoLikeness,
}

fn picked<T: Ord + Copy>(was: &BTreeSet<T>, these: impl IntoIterator<Item = T>, how: Pick) -> BTreeSet<T> {
    let these: BTreeSet<T> = these.into_iter().collect();
    match how {
        Pick::Only => these,
        Pick::Add => was.union(&these).copied().collect(),
        Pick::Toggle => was.symmetric_difference(&these).copied().collect(),
        Pick::Remove => was.difference(&these).copied().collect(),
    }
}

impl MidiSelection {
    /// The selection after `action`, made against `content` (the item it
    /// names), or why it's refused. Picking in another item starts afresh.
    pub fn apply(&self, content: &MidiItem, action: &SelectionAction) -> Result<MidiSelection, SelectionError> {
        use SelectionAction as A;
        let here = |item: ItemId| {
            if self.item == Some(item) {
                self.clone()
            } else {
                MidiSelection {
                    item: Some(item),
                    ..MidiSelection::default()
                }
            }
        };
        let notes_of = |item: ItemId, ids: Vec<NoteId>, how: Pick| {
            let was = here(item);
            MidiSelection {
                notes: picked(&was.notes, ids, how),
                // Only these: not those of the items beside it.
                more: if how == Pick::Only { BTreeMap::new() } else { was.more },
                ..was
            }
        };
        Ok(match action {
            A::SelectNotes { item, notes, how } => {
                if let Some(missing) = notes.iter().find(|id| !content.notes.contains_key(id)) {
                    return Err(SelectionError::NoSuchNote { note: *missing });
                }
                notes_of(*item, notes.clone(), *how)
            }
            A::SelectWhere { item, filter, how } => notes_of(*item, content.matching(filter), *how),
            A::SelectSimilar { item, to, by, bar, how } => {
                if by.is_empty() {
                    return Err(SelectionError::NoLikeness);
                }
                if *bar < 1 {
                    return Err(SelectionError::BadBar);
                }
                let like = content.notes.get(to).ok_or(SelectionError::NoSuchNote { note: *to })?;
                let alike = content
                    .notes
                    .iter()
                    .filter(|(_, note)| {
                        by.iter().all(|way| match way {
                            Likeness::Pitch => note.pitch == like.pitch,
                            Likeness::PitchClass => note.pitch % 12 == like.pitch % 12,
                            Likeness::Velocity => note.velocity == like.velocity,
                            Likeness::Length => note.length == like.length,
                            Likeness::Channel => note.channel == like.channel,
                            Likeness::BeatPosition => note.start.rem_euclid(*bar) == like.start.rem_euclid(*bar),
                        })
                    })
                    .map(|(id, _)| *id)
                    .collect();
                notes_of(*item, alike, *how)
            }
            A::InvertSelection { item } => {
                let was = here(*item);
                let all: Vec<NoteId> = content.notes.keys().copied().filter(|id| !was.notes.contains(id)).collect();
                MidiSelection {
                    notes: all.into_iter().collect(),
                    ..was
                }
            }
            A::SelectBeside { item, notes } => {
                if let Some(missing) = notes.iter().find(|id| !content.notes.contains_key(id)) {
                    return Err(SelectionError::NoSuchNote { note: *missing });
                }
                let these: BTreeSet<NoteId> = notes.iter().copied().collect();
                let mut next = self.clone();
                if next.item.is_none_or(|main| main == *item) {
                    (next.item, next.notes) = (Some(*item), these);
                } else if these.is_empty() {
                    next.more.remove(item);
                } else {
                    next.more.insert(*item, these);
                }
                next
            }
            A::SelectEvents { item, events, how } => {
                if let Some(missing) = events.iter().find(|id| !content.events.contains_key(id)) {
                    return Err(SelectionError::NoSuchEvent { event: *missing });
                }
                let was = here(*item);
                MidiSelection {
                    events: picked(&was.events, events.iter().copied(), *how),
                    ..was
                }
            }
            A::SelectEventsWhere { item, filter, how } => {
                let was = here(*item);
                MidiSelection {
                    events: picked(&was.events, content.matching_events(filter), *how),
                    ..was
                }
            }
            A::SelectNone => MidiSelection::default(),
        })
    }

    /// What's still there of it after someone else's edit: notes and
    /// events removed since are dropped.
    #[must_use]
    pub fn kept(&self, content: &MidiItem) -> MidiSelection {
        MidiSelection {
            item: self.item,
            notes: self.notes.iter().copied().filter(|id| content.notes.contains_key(id)).collect(),
            events: self.events.iter().copied().filter(|id| content.events.contains_key(id)).collect(),
            more: self.more.clone(),
        }
    }
}

/// The JSON Schema of [`SelectionAction`].
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(SelectionAction)
}

#[cfg(test)]
mod tests;
