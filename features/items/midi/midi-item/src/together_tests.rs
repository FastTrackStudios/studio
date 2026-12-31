extern crate std;

use std::{boxed::Box, vec, vec::Vec};

use item::{Item, ItemAction, Items};
use tempo_map::{TempoMap, TimeSignature};
use track::TrackId;

use super::*;
use crate::together::Together;
use MidiItemAction as A;

const FIRST: ItemId = ItemId(1);
const SECOND: ItemId = ItemId(2);

fn notes(of: &[(u64, i64, u8)]) -> MidiItem {
    let mut content = MidiItem::new();
    for (id, start, pitch) in of {
        content.notes.insert(NoteId(*id), Note::new(*start, 480, *pitch, 100));
    }
    content
}

fn at(content: &MidiItem, id: ItemId, position: f64, length: f64) -> Item {
    content.item(id, TrackId(id.0), position, length)
}

/// The items after `action`.
fn done(items: &Items, tempo: &TempoMap, action: &A) -> Result<Items, MidiItemError> {
    let mut all: Vec<Item> = items.all().into_iter().cloned().collect();
    for action in action.to_item_actions(items, tempo)? {
        match action {
            ItemAction::SetItemData { id, data } => all.iter_mut().find(|item| item.id == id).unwrap().data = data,
            ItemAction::TrimItem { id, start, end } => {
                let item = all.iter_mut().find(|item| item.id == id).unwrap();
                (item.position, item.length) = (start, end - start);
            }
            other => panic!("{other:?}"),
        }
    }
    Ok(Items::from_items(all))
}

fn content(items: &Items, id: ItemId) -> MidiItem {
    MidiItem::of(items.get(id).unwrap()).unwrap()
}

fn every() -> Target {
    Target::Where {
        filter: NoteFilter::default(),
    }
}

fn together(edit: A) -> A {
    A::EditItems {
        first: FIRST,
        others: vec![SECOND],
        edit: Box::new(edit),
        extend: false,
    }
}

/// At 120: the first from 0 s, the second from 2 s (4 quarters in).
fn pair() -> Items {
    Items::from_items([
        at(&notes(&[(1, 0, 60), (2, 960, 64)]), FIRST, 0.0, 2.0),
        at(&notes(&[(1, 0, 67), (9, 960, 72)]), SECOND, 2.0, 2.0),
    ])
}

fn all_of(items: &Items, tempo: &TempoMap) -> Together {
    Together::of(items.get(FIRST).unwrap(), items.all(), tempo).unwrap()
}

#[test]
fn two_items_on_different_rulers_line_up_in_project_time() {
    // Four quarters at the item's own 90 bpm; quarter 3 plays 2 s in.
    let own = Item {
        ruler: timebase::Ruler::from_igntempo(true, 90.0, 3, 4),
        ..at(&notes(&[(1, 2880, 50)]), SECOND, 1.0, 4.0)
    };
    let items = Items::from_items([at(&notes(&[(1, 0, 60)]), FIRST, 0.0, 4.0), own]);
    let song = TempoMap::constant(120.0, TimeSignature::COMMON);
    let all = all_of(&items, &song);
    let known = all.known(SECOND, NoteId(1)).unwrap();
    let note = all.content.notes[&known];
    // It plays at 3 s: quarter 6 at 120. Half a quarter at 90 is two thirds of one at 120.
    assert_eq!((note.start, note.length), (5760, 640));
    assert_eq!(all.own(known), (SECOND, NoteId(1)));
    // Moved a quarter of the first's, it plays half a second later: ¾ of its own quarter.
    let moved = together(A::MoveNotes {
        id: FIRST,
        notes: vec![known].into(),
        ticks: 960,
        semitones: 0,
    });
    let after = done(&items, &song, &moved).unwrap();
    assert_eq!(content(&after, SECOND).notes[&NoteId(1)], Note::new(2880 + 720, 480, 50, 100));
}

#[test]
fn an_edit_over_two_items_is_one_action_and_each_keeps_its_own() {
    let after = done(
        &pair(),
        &TempoMap::default(),
        &together(A::TransposeNotes {
            id: FIRST,
            notes: every(),
            semitones: 1,
        }),
    )
    .unwrap();
    assert_eq!(content(&after, FIRST), notes(&[(1, 0, 61), (2, 960, 65)]));
    assert_eq!(content(&after, SECOND), notes(&[(1, 0, 68), (9, 960, 73)]));
}

#[test]
fn an_edit_of_one_items_notes_writes_only_that_item() {
    let items = pair();
    let all = all_of(&items, &TempoMap::default());
    let gone = together(A::RemoveNotes {
        id: FIRST,
        notes: vec![all.known(SECOND, NoteId(9)).unwrap()].into(),
    });
    let actions = gone.to_item_actions(&items, &TempoMap::default()).unwrap();
    assert!(matches!(&actions[..], [ItemAction::SetItemData { id: SECOND, .. }]), "{actions:?}");
    let after = done(&items, &TempoMap::default(), &gone).unwrap();
    assert_eq!(content(&after, SECOND), notes(&[(1, 0, 67)]));
}

#[test]
fn an_item_before_the_first_moves_everything_later_by_whole_notes() {
    let items = Items::from_items([
        at(&notes(&[(1, 0, 60)]), FIRST, 2.5, 2.0),
        at(&notes(&[(1, 0, 67)]), SECOND, 0.0, 2.0),
    ]);
    let all = all_of(&items, &TempoMap::default());
    // The second starts 5 quarters before: two whole notes.
    assert_eq!(all.ahead, 7680);
    assert_eq!(all.content.notes[&NoteId(1)].start, 7680);
    let known = all.known(SECOND, NoteId(1)).unwrap();
    assert_eq!(all.content.notes[&known].start, 7680 - 4800);
    let same = all.after(&A::AddNotes { id: FIRST, notes: vec![] }).unwrap();
    assert_eq!(all.split(&same), vec![], "shown and put back, nothing moved");
}

#[test]
fn what_is_made_from_a_note_stays_in_its_item_and_what_is_drawn_is_the_firsts() {
    let items = pair();
    let all = all_of(&items, &TempoMap::default());
    let theirs = all.known(SECOND, NoteId(1)).unwrap();
    let after = |edit| done(&items, &TempoMap::default(), &together(edit)).unwrap();
    let copied = after(A::CopyNotes {
        id: FIRST,
        notes: vec![NoteId(1), theirs].into(),
        ticks: 480,
        semitones: 0,
        first: NoteId(100),
    });
    assert_eq!(content(&copied, FIRST).notes[&NoteId(100)].start, 480);
    let made: Vec<Note> = content(&copied, SECOND).notes.values().copied().collect();
    assert_eq!(made.len(), 3);
    assert!(made.contains(&Note::new(480, 480, 67, 100)));
    // The id the editor picked is still how it's known, so it can select it.
    assert!(all_of(&copied, &TempoMap::default()).content.notes.contains_key(&NoteId(101)));

    let cut = after(A::SplitNote {
        id: FIRST,
        note: theirs,
        at: 3840 + 240,
        new_id: NoteId(200),
    });
    assert_eq!(content(&cut, FIRST), content(&items, FIRST));
    assert_eq!(content(&cut, SECOND).notes.len(), 3);

    let drawn = after(A::AddNotes {
        id: FIRST,
        notes: vec![NewNote {
            id: NoteId(300),
            note: Note::new(3900, 240, 67, 90),
        }],
    });
    assert_eq!(content(&drawn, FIRST).notes[&NoteId(300)].start, 3900);
    assert_eq!(content(&drawn, SECOND), content(&items, SECOND));
}

#[test]
fn only_notes_that_sound_in_their_item_are_shown_and_the_rest_are_kept() {
    let mut items = pair();
    let mut second = items.get(SECOND).unwrap().clone();
    // From its second quarter on: note 1 is before its start.
    (second.offset, second.length) = (0.5, 1.0);
    items = Items::from_items([items.get(FIRST).unwrap().clone(), second]);
    let all = all_of(&items, &TempoMap::default());
    assert_eq!(all.known(SECOND, NoteId(1)), None);
    let known = all.known(SECOND, NoteId(9)).unwrap();
    assert_eq!(all.content.notes[&known].start, 3840);
    let cleared = done(
        &items,
        &TempoMap::default(),
        &together(A::RemoveNotes { id: FIRST, notes: every() }),
    )
    .unwrap();
    assert_eq!(content(&cleared, SECOND), notes(&[(1, 0, 67)]));
}

#[test]
fn drawing_past_the_end_lengthens_the_item_when_asked() {
    let add = |extend| A::EditItems {
        first: FIRST,
        others: vec![],
        edit: Box::new(A::AddNotes {
            id: FIRST,
            notes: vec![NewNote {
                id: NoteId(3),
                note: Note::new(4800, 960, 60, 100),
            }],
        }),
        extend,
    };
    let length = |extend| {
        let after = done(&pair(), &TempoMap::default(), &add(extend)).unwrap();
        after.get(FIRST).unwrap().length
    };
    assert_eq!(length(false), 2.0);
    assert!((length(true) - 3.0).abs() < 1e-9);
}

#[test]
fn notes_move_to_another_item_and_play_when_they_did() {
    let put = |notes: Vec<NoteId>, copy| A::MoveNotesToItem {
        id: SECOND,
        notes: notes.into(),
        to: FIRST,
        first: NoteId(50),
        copy,
    };
    let after = done(&pair(), &TempoMap::default(), &put(vec![NoteId(9)], false)).unwrap();
    assert_eq!(content(&after, FIRST).notes[&NoteId(50)], Note::new(4800, 480, 72, 100));
    assert_eq!(content(&after, SECOND), notes(&[(1, 0, 67)]));
    let copied = done(&pair(), &TempoMap::default(), &put(vec![NoteId(9)], true)).unwrap();
    assert_eq!(content(&copied, SECOND).notes.len(), 2);

    let refused = |action: A| done(&pair(), &TempoMap::default(), &action).unwrap_err();
    assert_eq!(refused(put(vec![NoteId(7)], false)), MidiItemError::NoSuchNote { note: NoteId(7) });
    let to = |id, to| A::MoveNotesToItem {
        id,
        notes: vec![NoteId(1)].into(),
        to,
        first: NoteId(50),
        copy: false,
    };
    assert_eq!(refused(to(FIRST, FIRST)), MidiItemError::NotTogether);
    assert_eq!(refused(to(FIRST, ItemId(8))), MidiItemError::NoSuchItem { id: ItemId(8) });
    // The second's content starts 2 s in: the first's opening note is before it.
    assert_eq!(refused(to(FIRST, SECOND)), MidiItemError::BeforeTheContent);
}

#[test]
fn a_notes_expression_and_notation_go_with_it() {
    let mut second = notes(&[(1, 0, 67)]);
    second.events.insert(
        EventId(4),
        Event {
            at: 240,
            body: Body::Expression {
                note: NoteId(1),
                dimension: Dimension::Volume,
                value: 1.0,
            },
        },
    );
    let items = Items::from_items([at(&notes(&[]), FIRST, 0.0, 2.0), at(&second, SECOND, 2.0, 2.0)]);
    let all = all_of(&items, &TempoMap::default());
    let shown = all.content.events.values().next().unwrap();
    assert_eq!(shown.at, 3840 + 240);
    assert_eq!(all.split(&all), vec![]);
    let moved = A::MoveNotesToItem {
        id: SECOND,
        notes: vec![NoteId(1)].into(),
        to: FIRST,
        first: NoteId(50),
        copy: false,
    };
    let after = done(&items, &TempoMap::default(), &moved).unwrap();
    assert!(content(&after, SECOND).events.is_empty());
    let first = content(&after, FIRST);
    let event = first.events.values().next().unwrap();
    assert_eq!(event.at, 4080);
    assert!(matches!(&event.body, Body::Expression { note: NoteId(50), .. }));
    // Gone with it when it's removed over both, too.
    let gone = done(
        &items,
        &TempoMap::default(),
        &together(A::RemoveNotes { id: FIRST, notes: every() }),
    )
    .unwrap();
    assert!(content(&gone, SECOND).events.is_empty());
}

#[test]
fn what_cannot_be_done_over_several_is_refused() {
    let nested = together(together(A::SetContentLength { id: FIRST, length: 0 }));
    let refused = |action: A| done(&pair(), &TempoMap::default(), &action).unwrap_err();
    assert_eq!(refused(nested), MidiItemError::NotTogether);
    let join = together(A::JoinItems {
        first: FIRST,
        second: SECOND,
    });
    assert_eq!(refused(join), MidiItemError::NotTogether);
    let nowhere = A::EditItems {
        first: FIRST,
        others: vec![ItemId(8)],
        edit: Box::new(A::SetContentLength { id: FIRST, length: 0 }),
        extend: false,
    };
    assert_eq!(refused(nowhere), MidiItemError::NoSuchItem { id: ItemId(8) });
}

#[test]
fn it_reads_as_json() {
    let action: A = serde_json::from_str(
        r#"{"action": "edit_items", "first": 1, "others": [2],
            "edit": {"action": "transpose_notes", "id": 1, "notes": [1], "semitones": 2}}"#,
    )
    .unwrap();
    let edit = A::TransposeNotes {
        id: FIRST,
        notes: vec![NoteId(1)].into(),
        semitones: 2,
    };
    assert_eq!(action, together(edit));
}
