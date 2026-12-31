//! An edit of notes made while someone else took some of them away: it's
//! done to those still here, and says which aren't ([`MidiItemAction::gone`]).
//! With none left it's refused, and so is one that means nothing in part:
//! a glue, a join, an edit of one note. A filter ([`Target::Where`]) is
//! read where the edit is applied, never where it was sent, so it names no
//! note that isn't there.

use alloc::{collections::BTreeSet, vec::Vec};

use item::Items;
use tempo_map::TempoMap;

use super::{MidiItem, NoteId, Target};
use crate::rule::MidiItemAction;
use crate::together::Together;

impl MidiItem {
    /// The notes `action` names that aren't here and that it's done
    /// without, in order.
    #[must_use]
    pub fn gone(&self, action: &MidiItemAction) -> Vec<NoteId> {
        use MidiItemAction as A;
        let mut gone = BTreeSet::new();
        let mut left = false;
        let mut look = |id: NoteId| {
            let here = self.notes.contains_key(&id);
            left |= here;
            if !here {
                gone.insert(id);
            }
        };
        match action {
            A::GlueNotes { .. } => {}
            A::PlaceNotes { notes, .. } => notes.iter().for_each(|to| look(to.note)),
            A::Transform { target, steps, .. } => {
                if let Target::Notes(ids) = target {
                    ids.iter().copied().for_each(&mut look);
                }
                // A step may name a note an earlier one made.
                if !steps.iter().any(makes_notes) {
                    steps.iter().filter_map(sets).for_each(&mut look);
                }
            }
            other => {
                if let Some(Target::Notes(ids)) = other.notes() {
                    ids.iter().copied().for_each(&mut look);
                }
            }
        }
        if left { gone.into_iter().collect() } else { Vec::new() }
    }

    /// `action` on the notes of it that are still here; none when they all
    /// are, or it can't be done without them.
    pub(crate) fn still(&self, action: &MidiItemAction) -> Option<MidiItemAction> {
        use MidiItemAction as A;
        let gone = self.gone(action);
        if gone.is_empty() {
            return None;
        }
        let is_here = |id: &NoteId| gone.binary_search(id).is_err();
        let mut still = action.clone();
        let keep = |target: &mut Target| {
            if let Target::Notes(ids) = target {
                ids.retain(is_here);
            }
        };
        match &mut still {
            A::PlaceNotes { notes, .. } => notes.retain(|to| is_here(&to.note)),
            A::Transform { target, steps, .. } => {
                keep(target);
                steps.retain(|step| sets(step).is_none_or(|id| is_here(&id)));
                if steps.is_empty() {
                    return None;
                }
            }
            other => {
                if let Some(target) = other.notes_mut() {
                    keep(target);
                }
            }
        }
        Some(still)
    }
}

/// The one note a step sets, if it's such a step.
fn sets(step: &MidiItemAction) -> Option<NoteId> {
    match step {
        MidiItemAction::SetNote { note, .. } | MidiItemAction::ResizeNote { note, .. } => Some(*note),
        _ => None,
    }
}

fn makes_notes(step: &MidiItemAction) -> bool {
    use MidiItemAction as A;
    matches!(
        step,
        A::AddNotes { .. }
            | A::CopyNotes { .. }
            | A::PlaceNotes { .. }
            | A::SplitNote { .. }
            | A::SplitNotesAt { .. }
            | A::SplitNotesAtGrid { .. }
            | A::AddChordTones { .. }
    )
}

impl MidiItemAction {
    /// The notes this names that aren't in its item any more, and that it's
    /// done without: what whoever sent it is told. Among several items
    /// edited as one, by the ids they have there ([`crate::together`]).
    #[must_use]
    pub fn gone(&self, items: &Items, tempo: &TempoMap) -> Vec<NoteId> {
        let Some(item) = items.get(self.item()) else { return Vec::new() };
        if let MidiItemAction::EditItems { others, edit, .. } = self {
            let others = others.iter().filter_map(|id| items.get(*id));
            return Together::of(item, others, tempo).map_or_else(|_| Vec::new(), |all| all.content.gone(edit));
        }
        MidiItem::of(item).map_or_else(Vec::new, |content| content.gone(self))
    }
}

#[cfg(test)]
mod tests {
    use alloc::{boxed::Box, vec};

    use item::{ItemAction, ItemId};
    use track::TrackId;

    use super::*;
    use crate::{MidiItemError, Note, NotePitch};
    use MidiItemAction as A;

    const ID: ItemId = ItemId(1);

    /// Notes 1, 2 and 3, each a little late of a beat.
    fn three() -> MidiItem {
        let mut content = MidiItem::new();
        for n in 1..=3 {
            content.notes.insert(NoteId(n), Note::new(n as i64 * 960 + 30, 480, 60, 100));
        }
        content
    }

    fn quantize(ids: &[u64]) -> A {
        A::Quantize {
            id: ID,
            notes: ids.iter().copied().map(NoteId).collect::<Vec<_>>().into(),
            grid: 960,
            offset: 0,
            strength: 1.0,
            ends: false,
        }
    }

    #[test]
    fn a_quantise_sent_while_the_other_deletes_a_note_applies_to_the_rest() {
        let content = three();
        let without = content
            .apply(&A::RemoveNotes {
                id: ID,
                notes: vec![NoteId(2)].into(),
            })
            .expect("deleted");
        let edit = quantize(&[1, 2, 3]);
        let after = without.apply(&edit).expect("the rest");
        assert_eq!(after.notes.values().map(|note| note.start).collect::<Vec<_>>(), [960, 2880]);
        assert_eq!(without.gone(&edit), [NoteId(2)]);
        assert_eq!(content.gone(&edit), [], "all there");
        let items = Items::from_items([without.item(ID, TrackId(1), 0.0, 4.0)]);
        assert_eq!(edit.gone(&items, &TempoMap::default()), [NoteId(2)]);
        let beside = A::EditItems {
            first: ID,
            others: vec![],
            edit: Box::new(edit),
            extend: false,
        };
        assert_eq!(beside.gone(&items, &TempoMap::default()), [NoteId(2)]);
        assert!(matches!(
            beside.to_item_actions(&items, &TempoMap::default()).as_deref(),
            Ok([ItemAction::SetItemData { .. }])
        ));
    }

    #[test]
    fn with_none_left_or_where_a_part_means_nothing_it_is_refused() {
        let content = three();
        let gone = |note| Err(MidiItemError::NoSuchNote { note: NoteId(note) });
        assert_eq!(content.apply(&quantize(&[8, 9])), gone(8));
        assert_eq!(content.gone(&quantize(&[8, 9])), []);
        let glue = A::GlueNotes {
            id: ID,
            notes: vec![NoteId(1), NoteId(9)].into(),
            max_gap: 10_000,
        };
        assert_eq!(content.apply(&glue), gone(9));
    }

    #[test]
    fn notes_placed_and_set_one_by_one_go_on_without_the_one_that_is_gone() {
        let content = three();
        let set = |note| A::SetNote {
            id: ID,
            note: NoteId(note),
            value: Note::new(0, 100, 72, 1),
        };
        let each = A::Transform {
            id: ID,
            target: Vec::new().into(),
            steps: vec![set(1), set(9)],
        };
        assert_eq!(content.gone(&each), [NoteId(9)]);
        assert_eq!(content.apply(&each).expect("note 1").notes[&NoteId(1)].pitch, 72);
        let to = |note| NotePitch {
            note: NoteId(note),
            pitch: 61,
            channel: None,
        };
        let placed = A::PlaceNotes {
            id: ID,
            notes: vec![to(3), to(9)],
            ticks: 0,
            copies: Some(NoteId(20)),
            new: vec![],
            remove_events: vec![],
            add_events: vec![],
        };
        let after = content.apply(&placed).expect("note 3");
        assert_eq!(after.notes.keys().map(|id| id.0).collect::<Vec<_>>(), [1, 2, 3, 20]);
    }

    #[test]
    fn a_move_to_another_item_takes_the_notes_still_here() {
        let items = Items::from_items([
            three().item(ID, TrackId(1), 0.0, 4.0),
            MidiItem::new().item(ItemId(2), TrackId(2), 0.0, 4.0),
        ]);
        let put = A::MoveNotesToItem {
            id: ID,
            notes: vec![NoteId(1), NoteId(9)].into(),
            to: ItemId(2),
            first: NoteId(50),
            copy: false,
        };
        assert_eq!(put.gone(&items, &TempoMap::default()), [NoteId(9)]);
        let actions = put.to_item_actions(&items, &TempoMap::default()).expect("note 1 moved");
        assert_eq!(actions.len(), 2, "both items written");
    }
}
