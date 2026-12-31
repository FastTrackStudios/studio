extern crate std;

use std::vec;

use midi_item::{Note, NoteFilter, filter::Span};

use super::*;

const ITEM: ItemId = ItemId(1);

fn n(id: u64) -> NoteId {
    NoteId(id)
}

/// A bar of hi-hat sixteenths on 42, louder on the beat, and a kick on 36.
fn content() -> MidiItem {
    let mut content = MidiItem::new();
    for k in 0..16u64 {
        let velocity = if k % 4 == 0 { 110 } else { 70 };
        content.notes.insert(n(k + 1), Note::new(k as i64 * 240, 120, 42, velocity));
    }
    content.notes.insert(n(100), Note::new(0, 240, 36, 120));
    content
}

fn select(was: &MidiSelection, action: SelectionAction) -> MidiSelection {
    was.apply(&content(), &action).unwrap()
}

#[test]
fn select_notes_only_add_toggle_and_remove() {
    let none = MidiSelection::default();
    let one = select(
        &none,
        SelectionAction::SelectNotes {
            item: ITEM,
            notes: vec![n(1)],
            how: Pick::Only,
        },
    );
    assert_eq!(one.item, Some(ITEM));
    let two = select(
        &one,
        SelectionAction::SelectNotes {
            item: ITEM,
            notes: vec![n(2)],
            how: Pick::Add,
        },
    );
    assert_eq!(two.notes.len(), 2);
    let toggled = select(
        &two,
        SelectionAction::SelectNotes {
            item: ITEM,
            notes: vec![n(1), n(3)],
            how: Pick::Toggle,
        },
    );
    assert_eq!(toggled.notes.iter().copied().collect::<Vec<_>>(), vec![n(2), n(3)]);
    let removed = select(
        &toggled,
        SelectionAction::SelectNotes {
            item: ITEM,
            notes: vec![n(2)],
            how: Pick::Remove,
        },
    );
    assert_eq!(removed.notes.iter().copied().collect::<Vec<_>>(), vec![n(3)]);
    assert_eq!(
        none.apply(
            &content(),
            &SelectionAction::SelectNotes {
                item: ITEM,
                notes: vec![n(99)],
                how: Pick::Only
            }
        ),
        Err(SelectionError::NoSuchNote { note: n(99) })
    );
}

#[test]
fn select_where_takes_the_filter_s_notes() {
    let filter = NoteFilter {
        pitches: Some(vec![42]),
        velocity: Some(Span { low: 1, high: 80 }),
        ..NoteFilter::default()
    };
    let soft = select(
        &MidiSelection::default(),
        SelectionAction::SelectWhere {
            item: ITEM,
            filter,
            how: Pick::Only,
        },
    );
    assert_eq!(soft.notes.len(), 12, "the hi-hats off the beat");
}

#[test]
fn select_similar_by_pitch_and_beat_position() {
    let none = MidiSelection::default();
    let hats = select(
        &none,
        SelectionAction::SelectSimilar {
            item: ITEM,
            to: n(2),
            by: vec![Likeness::Pitch],
            bar: 3840,
            how: Pick::Only,
        },
    );
    assert_eq!(hats.notes.len(), 16);
    let on_the_beat = select(
        &none,
        SelectionAction::SelectSimilar {
            item: ITEM,
            to: n(1),
            by: vec![Likeness::Velocity, Likeness::Pitch],
            bar: 3840,
            how: Pick::Only,
        },
    );
    assert_eq!(on_the_beat.notes.len(), 4);
    let downbeats = select(
        &none,
        SelectionAction::SelectSimilar {
            item: ITEM,
            to: n(1),
            by: vec![Likeness::BeatPosition],
            bar: 960,
            how: Pick::Only,
        },
    );
    assert_eq!(downbeats.notes.len(), 5, "every beat's hi-hat and the kick");
    assert_eq!(
        none.apply(
            &content(),
            &SelectionAction::SelectSimilar {
                item: ITEM,
                to: n(1),
                by: vec![],
                bar: 960,
                how: Pick::Only
            }
        ),
        Err(SelectionError::NoLikeness)
    );
    assert_eq!(
        none.apply(
            &content(),
            &SelectionAction::SelectSimilar {
                item: ITEM,
                to: n(1),
                by: vec![Likeness::Pitch],
                bar: 0,
                how: Pick::Only
            }
        ),
        Err(SelectionError::BadBar)
    );
}

#[test]
fn invert_selects_what_wasn_t() {
    let one = select(
        &MidiSelection::default(),
        SelectionAction::SelectNotes {
            item: ITEM,
            notes: vec![n(100)],
            how: Pick::Only,
        },
    );
    let inverted = select(&one, SelectionAction::InvertSelection { item: ITEM });
    assert_eq!(inverted.notes.len(), 16);
    assert!(!inverted.notes.contains(&n(100)));
}

#[test]
fn picking_in_another_item_starts_afresh_and_none_clears() {
    let one = select(
        &MidiSelection::default(),
        SelectionAction::SelectNotes {
            item: ITEM,
            notes: vec![n(1)],
            how: Pick::Only,
        },
    );
    let other = select(
        &one,
        SelectionAction::SelectNotes {
            item: ItemId(2),
            notes: vec![n(2)],
            how: Pick::Add,
        },
    );
    assert_eq!(other.notes.len(), 1, "item 1's selection isn't added to item 2's");
    assert_eq!(select(&other, SelectionAction::SelectNone), MidiSelection::default());
}

#[test]
fn a_selection_keeps_only_what_is_still_there() {
    let all = select(&MidiSelection::default(), SelectionAction::InvertSelection { item: ITEM });
    let mut less = content();
    less.notes.remove(&n(1));
    assert_eq!(all.kept(&less).notes.len(), 16);
}

#[test]
fn a_selection_is_never_document_state_it_reads_as_json() {
    let one = select(
        &MidiSelection::default(),
        SelectionAction::SelectNotes {
            item: ITEM,
            notes: vec![n(1)],
            how: Pick::Only,
        },
    );
    let text = serde_json::to_string(&one).unwrap();
    assert_eq!(serde_json::from_str::<MidiSelection>(&text).unwrap(), one);
    let action: SelectionAction = serde_json::from_str(r#"{"action": "select_where", "item": 1, "filter": {"pitches": [42]}}"#).unwrap();
    assert!(matches!(action, SelectionAction::SelectWhere { how: Pick::Only, .. }));
}

#[test]
fn notes_are_selected_in_the_items_beside_until_only_some_are() {
    let beside = |was: &MidiSelection, item, notes: Vec<NoteId>| select(was, SelectionAction::SelectBeside { item, notes });
    let one = beside(&MidiSelection::default(), ITEM, vec![n(1)]);
    assert_eq!(
        (one.item, one.notes.len(), one.more.len()),
        (Some(ITEM), 1, 0),
        "the first is the main one"
    );
    let two = beside(&one, ItemId(2), vec![n(2), n(3)]);
    assert_eq!((two.notes.len(), two.more[&ItemId(2)].len()), (1, 2));
    let more = SelectionAction::SelectNotes {
        item: ITEM,
        notes: vec![n(4)],
        how: Pick::Add,
    };
    assert_eq!(select(&two, more).more, two.more, "one more here leaves those there");
    assert_eq!(beside(&two, ItemId(2), Vec::new()).more.len(), 0);
    let only = SelectionAction::SelectNotes {
        item: ITEM,
        notes: vec![n(4)],
        how: Pick::Only,
    };
    assert_eq!(select(&two, only).more.len(), 0);
    let gone = SelectionAction::SelectBeside {
        item: ItemId(2),
        notes: vec![n(99)],
    };
    assert_eq!(two.apply(&content(), &gone), Err(SelectionError::NoSuchNote { note: n(99) }));
}
