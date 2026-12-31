//! Rows that aren't a key each (#843): what a gesture on the lines leaves in
//! the item's own notes, a group folded, a row muted or alone, and what
//! naming, reordering and taking a map come to.

use std::collections::BTreeSet;
use std::rc::Rc;

use item::ItemId;
use midi_editor::{Dial, MidiEditorAction, MidiView};
use midi_item::{Body, CurveShape, Event, EventId, Message, MidiItem, Note, NoteId};
use note_map::{MapOwner, NoteMap, NoteMapAction, Row, RowKey, Shape, While};
use track::TrackId;

use crate::model::gesture::{self, At, Done, Editing, Grab, Key, Snap};
use crate::model::mouse::MidiBindings;
use crate::model::rows::{self, Laid, Line, Names};

const ITEM: ItemId = ItemId(7);
const BEAT: i64 = 960;
const PEDAL: u8 = 4;

/// Top to bottom: a group of three, two of them one pitch told apart by a
/// controller; a group of one; a row in none.
fn map() -> NoteMap {
    let row = |pitch, name: &str, group: &str| Row {
        group: group.into(),
        ..Row::named(pitch, name)
    };
    let held = |low, high, unsent| {
        Some(While {
            controller: PEDAL,
            low,
            high,
            unsent,
        })
    };
    NoteMap {
        name: "Made up".into(),
        rows: vec![
            Row {
                held: held(0, 63, false),
                shape: Shape::Hit,
                ..row(46, "Open", "Metal")
            },
            Row {
                held: held(64, 127, true),
                shape: Shape::Hit,
                ..row(46, "Shut", "Metal")
            },
            row(49, "Splash", "Metal"),
            Row {
                length: Some(120),
                velocity: Some(111),
                channel: Some(9),
                colour: Some([200, 40, 40]),
                ..row(38, "Low", "Skins")
            },
            row(20, "Sweep", ""),
        ],
        ..NoteMap::default()
    }
}

/// A beat apart: on Shut, Splash, Low, and a C4 the map has no name for.
fn content() -> MidiItem {
    let mut content = MidiItem::new();
    let mut put = |id, start, pitch, channel| {
        let note = Note {
            channel,
            ..Note::new(start, BEAT, pitch, 90)
        };
        content.notes.insert(NoteId(id), note);
    };
    put(1, 0, 46, 0);
    put(2, BEAT, 49, 0);
    put(3, 2 * BEAT, 38, 9);
    put(4, 3 * BEAT, 60, 0);
    content
}

fn shown(actions: &[MidiEditorAction]) -> MidiView {
    let next = |view: MidiView, action| view.apply(action).expect("a view it can have");
    actions.iter().fold(MidiView::default(), next)
}

/// What `work` asks of `content` on its rows, `selected` selected.
fn asked(view: &MidiView, content: &MidiItem, selected: &[u64], work: impl FnOnce(&Editing<'_>, &Laid) -> Done) -> Done {
    let laid = Laid::of(view, content, Some(&map()), None).expect("named rows");
    let selected: BTreeSet<NoteId> = selected.iter().copied().map(NoteId).collect();
    let ed = Editing {
        item: ITEM,
        content: &laid.content,
        rows: Some(laid.beside(content)),
        selection: &selected,
        points: &BTreeSet::new(),
        lanes: &[],
        view,
        ids: 0,
        index: None,
        mouse: &MidiBindings::default(),
        measure: None,
    };
    work(&ed, &laid)
}

/// The line called `name`: a group's header or a row.
fn line(laid: &Laid, name: &str) -> u8 {
    let lines = laid.lines();
    let called = |line: &u8| match lines.get(*line) {
        Some(Line::Group { name: group, .. }) => group == name,
        Some(Line::Row(_)) => lines.row(*line).is_some_and(|row| row.name == name),
        _ => false,
    };
    (0..lines.len() as u8)
        .find(called)
        .unwrap_or_else(|| panic!("no line called {name}"))
}

/// `note` dragged by its body to the row called `to`, `ticks` later.
fn dragged(content: &MidiItem, note: u64, to: &str, ticks: i64) -> MidiItem {
    let done = asked(&MidiView::default(), content, &[note], |ed, laid| {
        let own = ed.content.notes[&NoteId(note)];
        let grab = Grab::Move {
            notes: vec![NoteId(note)],
            from: At {
                ticks: own.start,
                pitch: own.pitch,
            },
            anchor: own.start,
            copy: false,
            still: false,
            on_click: BTreeSet::new(),
        };
        let at = At {
            ticks: own.start + ticks,
            pitch: line(laid, to),
        };
        gesture::release(ed, &grab, at, 0.0, Snap::Free)
    });
    content.apply(&done.action.expect("one action")).expect("taken")
}

/// The item after a note drawn on the row called `on`.
fn drawn(content: &MidiItem, on: &str, long: i64) -> Option<MidiItem> {
    let done = asked(&MidiView::default(), content, &[], |ed, laid| {
        let (start, pitch) = (5 * BEAT, line(laid, on));
        let at = At {
            ticks: start + long,
            pitch,
        };
        gesture::release(ed, &Grab::Draw { start, pitch }, at, 0.0, Snap::Free)
    });
    Some(content.apply(&done.action?).expect("taken"))
}

fn names_on(laid: &Laid, content: &MidiItem) -> Vec<(u64, String)> {
    let ids: Vec<NoteId> = content.notes.keys().copied().collect();
    laid.lines()
        .named(content, &ids)
        .into_iter()
        .map(|(id, (name, _))| (id.0, name))
        .collect()
}

#[test]
fn rows_are_the_maps_in_its_order_with_its_groups_and_then_what_it_doesnt_name() {
    let laid = Laid::of(&MidiView::default(), &content(), Some(&map()), None).expect("named rows");
    let lines = laid.lines();
    let said: Vec<String> = (0..lines.len() as u8)
        .rev()
        .map(|line| match lines.get(line).expect("a line") {
            Line::Group { name, .. } => format!("[{name}]"),
            Line::Row(_) => lines.row(line).expect("a row").name.clone(),
            Line::Pitch(pitch) => pitch.to_string(),
        })
        .collect();
    assert_eq!(said, ["[Metal]", "Open", "Shut", "Splash", "[Skins]", "Low", "Sweep", "60"]);
    // The pedal isn't sent yet, so the first note is Shut's.
    assert_eq!(
        names_on(&laid, &content()),
        [(1, "Shut".into()), (2, "Splash".into()), (3, "Low".into())]
    );
}

#[test]
fn with_no_map_or_the_keys_chosen_a_row_is_a_key() {
    assert!(Laid::of(&MidiView::default(), &content(), None, None).is_none());
    let keys = shown(&[MidiEditorAction::SetMidiDial {
        dial: Dial::RowsShown,
        value: Some(1.0),
    }]);
    assert!(Laid::of(&keys, &content(), Some(&map()), None).is_none());
}

#[test]
fn a_folded_groups_notes_are_on_its_header_and_stay_what_they_were() {
    let view = shown(&[MidiEditorAction::FoldMidiRows {
        group: "Metal".into(),
        folded: Some(true),
    }]);
    let content = content();
    let laid = Laid::of(&view, &content, Some(&map()), None).expect("named rows");
    let header = line(&laid, "Metal");
    assert_eq!(laid.lines().len(), 5);
    assert_eq!([1, 2].map(|id| laid.content.notes[&NoteId(id)].pitch), [header; 2]);
    // Both a beat later: each still its own pitch.
    let done = asked(&view, &content, &[1, 2], |ed, _| gesture::key(ed, Key::Nudge(4)));
    let after = content.apply(&done.action.expect("one action")).expect("taken");
    assert_eq!([1, 2].map(|id| after.notes[&NoteId(id)].pitch), [46, 49]);
    assert!(after.notes[&NoteId(1)].start > 0);
}

#[test]
fn a_note_drawn_on_a_row_is_the_rows() {
    let after = drawn(&content(), "Low", 1).expect("a note");
    let new = after.notes.values().find(|note| note.start == 5 * BEAT).expect("the new note");
    assert_eq!((new.pitch, new.channel, new.length, new.velocity), (38, 9, 120, 111));
    // Dragged longer than a cell, it's as long as it was drawn.
    let after = drawn(&content(), "Low", 2 * BEAT).expect("a note");
    let new = after.notes.values().find(|note| note.start == 5 * BEAT).expect("the new note");
    assert_eq!(new.length, 2 * BEAT);
    assert_eq!(drawn(&content(), "Skins", 1), None, "a header holds no note");
}

#[test]
fn a_note_put_on_another_row_takes_its_pitch_and_channel() {
    let after = dragged(&content(), 2, "Low", BEAT);
    let moved = after.notes[&NoteId(2)];
    assert_eq!((moved.pitch, moved.channel, moved.start, moved.velocity), (38, 9, 2 * BEAT, 90));
}

#[test]
fn one_pitch_told_apart_by_a_controller_goes_from_row_to_row() {
    let after = dragged(&content(), 1, "Open", 0);
    assert_eq!(after.notes[&NoteId(1)].pitch, 46, "the same pitch");
    let laid = Laid::of(&MidiView::default(), &after, Some(&map()), None).expect("named rows");
    assert_eq!(names_on(&laid, &after)[0], (1, "Open".into()), "the pedal says open there");
    // And back.
    let back = dragged(&after, 1, "Shut", 0);
    let laid = Laid::of(&MidiView::default(), &back, Some(&map()), None).expect("named rows");
    assert_eq!(names_on(&laid, &back)[0], (1, "Shut".into()));
}

#[test]
fn opening_one_note_leaves_the_others_on_their_rows() {
    let mut content = content();
    content.notes.insert(NoteId(5), Note::new(4 * BEAT, BEAT, 46, 90));
    let body = Body::Channel {
        channel: 0,
        message: Message::Controller {
            controller: PEDAL,
            value: 100,
        },
        shape: CurveShape::Square,
    };
    content.events.insert(EventId(1), Event { at: 0, body });
    let after = dragged(&content, 1, "Open", 0);
    let laid = Laid::of(&MidiView::default(), &after, Some(&map()), None).expect("named rows");
    let names = names_on(&laid, &after);
    assert_eq!((names[0].1.as_str(), names[3].1.as_str()), ("Open", "Shut"));
}

#[test]
fn a_step_up_goes_a_row_and_over_a_header() {
    let content = content();
    let done = asked(&MidiView::default(), &content, &[3], |ed, _| gesture::key(ed, Key::Transpose(1)));
    let after = content.apply(&done.action.expect("one action")).expect("taken");
    assert_eq!(after.notes[&NoteId(3)].pitch, 49, "Low's next row up is Splash");
}

#[test]
fn a_row_is_muted_and_played_alone_and_back() {
    let content = content();
    let muted = |content: &MidiItem| -> Vec<u64> { content.notes.iter().filter(|(_, note)| note.muted).map(|(id, _)| id.0).collect() };
    let press = |content: &MidiItem, does: fn(&Editing<'_>, u8) -> Done| {
        let done = asked(&MidiView::default(), content, &[], |ed, laid| does(ed, line(laid, "Splash")));
        content.apply(&done.action.expect("one action")).expect("taken")
    };
    let silent = press(&content, rows::mute);
    assert_eq!(muted(&silent), [2]);
    assert_eq!(muted(&press(&silent, rows::mute)), Vec::<u64>::new());
    let alone = press(&content, rows::solo);
    assert_eq!(muted(&alone), [1, 3, 4]);
    assert_eq!(muted(&press(&alone, rows::solo)), Vec::<u64>::new());
}

fn names(owner: Option<MapOwner>, map: Option<NoteMap>) -> Names {
    Names {
        item: ITEM,
        track: TrackId(3),
        owner,
        map: map.map(Rc::new),
        programs: vec![note_map::ProgramName {
            name: "Warm pad".into(),
            program: 4,
            ..note_map::ProgramName::default()
        }],
        library: Rc::new(note_map_library::all()),
    }
}

#[test]
fn the_first_name_typed_starts_the_tracks_map_and_a_later_one_changes_its_row() {
    let track = MapOwner::Track(TrackId(3));
    let typed = names(None, None).changed(RowKey::of_pitch(60), |row| row.name = "Swell".into());
    assert!(matches!(typed, Some(NoteMapAction::AddNoteName { owner, row, .. }) if owner == track && row.name == "Swell"));
    let key = map().rows[3].key();
    let typed = names(Some(track), Some(map())).changed(key, |row| row.name = "Lower".into());
    assert!(matches!(typed, Some(NoteMapAction::SetNoteName { row, value, .. }) if row == key && value.name == "Lower"));
}

#[test]
fn an_instruments_own_names_are_copied_to_the_track_when_one_is_changed() {
    let typed = names(None, Some(map())).changed(RowKey::of_pitch(49), |row| row.name = "Wash".into());
    let Some(NoteMapAction::SetNoteNames { owner, map: kept }) = typed else {
        panic!("a copy: {typed:?}")
    };
    assert_eq!((owner, kept.rows.len()), (MapOwner::Track(TrackId(3)), 5));
    assert_eq!(kept.programs[0].name, "Warm pad", "the track's programs keep their names");
    assert_eq!(kept.row(RowKey::of_pitch(49)).expect("the row").name, "Wash");
}

#[test]
fn a_row_dragged_takes_the_others_place() {
    let owner = MapOwner::Item(ITEM);
    let moved = names(Some(owner), Some(map())).moved(RowKey::of_pitch(49), map().rows[0].key());
    assert!(matches!(moved, Some(NoteMapAction::MoveNoteName { to: 0, .. })), "{moved:?}");
}

#[test]
fn a_map_taken_with_its_notes_rewrites_them_for_it() {
    let library = note_map_library::all();
    // Two maps with a part in common on another pitch.
    let found = library.iter().find_map(|from| {
        let pair = library.iter().filter(|to| to.name != from.name).find_map(|to| {
            let row = from.rows.iter().find(|row| {
                let same = |other: &&Row| other.part == row.part;
                !row.part.is_empty()
                    && row.held.is_none()
                    && to
                        .rows
                        .iter()
                        .find(same)
                        .is_some_and(|other| other.pitch != row.pitch && other.held.is_none())
            })?;
            Some((row.clone(), to.clone()))
        })?;
        Some((from.clone(), pair))
    });
    let (from, (row, to)) = found.expect("two maps that differ");
    let mut content = MidiItem::new();
    let note = Note {
        channel: row.channel.unwrap_or(0),
        ..Note::new(0, BEAT, row.pitch, 90)
    };
    content.notes.insert(NoteId(1), note);
    let names = names(Some(MapOwner::Track(TrackId(3))), Some(from));
    let (rewritten, taken) = names.taken(&to.name, &content, 0, true);
    assert!(matches!(
        taken,
        Some(NoteMapAction::SetNoteNames {
            owner: MapOwner::Item(ITEM),
            ..
        })
    ));
    let after = content.apply(&rewritten.expect("its notes")).expect("taken");
    let own = after.notes[&NoteId(1)];
    let now = to.row_of(own.pitch, own.channel, |_| None).expect("a row of the new map");
    assert_eq!(to.rows[now].part, row.part);
    // Names only: no note is touched, and the track has it.
    let (rewritten, taken) = names.taken(&to.name, &content, 0, false);
    assert_eq!(rewritten, None);
    let Some(NoteMapAction::SetNoteNames { owner, map }) = taken else {
        panic!("a map: {taken:?}")
    };
    assert_eq!(owner, MapOwner::Track(TrackId(3)));
    assert_eq!((map.rows, map.programs), (to.rows, names.programs.clone()));
}

/// What a row is for is data: no word of a kit in the editor's own code.
#[test]
fn nothing_in_the_editor_names_a_drum() {
    let sources = [
        include_str!("../view.rs"),
        include_str!("../model/rows.rs"),
        include_str!("../model/bar.rs"),
        include_str!("../model/pointer.rs"),
        include_str!("../model/gesture.rs"),
        include_str!("../model/roll.rs"),
        include_str!("../../../midi-editor/src/lib.rs"),
        include_str!("../../../midi-editor/src/panel.rs"),
        include_str!("../../../midi-editor/src/rows.rs"),
        include_str!("../../../midi-editor-canvas/src/lib.rs"),
        include_str!("../../../note-map/src/lib.rs"),
        include_str!("../../../note-map/src/convert.rs"),
    ];
    for source in sources {
        for word in source.to_lowercase().split(|c: char| !c.is_ascii_alphabetic()) {
            let named = ["drum", "drums", "kick", "snare", "hihat", "cymbal", "tom", "toms"].contains(&word);
            assert!(!named, "`{word}` in the editor's code");
        }
    }
}
