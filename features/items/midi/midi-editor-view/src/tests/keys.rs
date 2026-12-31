//! The editor by its keys alone (#848): the edit cursor over the grid, the
//! ruler and the notes, what it selects on the way, and notes written, made
//! longer and louder where it is.

use std::collections::BTreeSet;

use dioxus::prelude::*;
use item::ItemId;
use key_bindings::CursorStep::{self, Bar, Beat, Chord, Grid, Row};
use midi_editor::{EditCursor, MidiEditorAction, MidiView};
use midi_item::{MidiItem, MidiItemAction, Note, NoteId};
use view_fixtures::midi::ids;
use view_shell::View;
use view_test::{Modifiers, Mounted};

use crate::model::cursor::moved;
use crate::model::gesture::{self, Done, Editing, Key};
use crate::model::measure::Measure;
use crate::model::mouse::MidiBindings;
use crate::model::step;

const Q: i64 = midi_item::TICKS_PER_QUARTER;
const ITEM: ItemId = ItemId(1);

fn opened() -> Mounted {
    Mounted::new(View::MidiEditor, view_fixtures::midi::midi())
}

fn content(editor: &Mounted) -> MidiItem {
    MidiItem::of(editor.project().items.get(ids::ITEM).expect("the item")).expect("a MIDI item")
}

fn cursor(editor: &mut Mounted) -> Option<(i64, u8)> {
    let cursor = editor.with_bench(|bench| bench.midi_view.peek().cursor);
    cursor.map(|cursor| (cursor.at, cursor.pitch))
}

fn selected(editor: &mut Mounted) -> Vec<u64> {
    editor.with_bench(|bench| bench.midi_selection.peek().notes.iter().map(|id| id.0).collect())
}

#[test]
fn a_phrase_can_be_written_and_edited_with_no_pointer_event() {
    let mut editor = opened();
    let was = content(&editor);
    // An octave under the first chord, three sixteenths, and one two keys up.
    editor.hold(Modifiers::SHIFT).key("ArrowDown");
    editor.hold(Modifiers::empty()).key("i").key("i").key("i");
    editor.key("ArrowUp").key("ArrowUp").key("i");
    assert_eq!(cursor(&mut editor), Some((Q, 41)), "after the last one, on its key");
    // Back to it: longer, and louder.
    editor.hold(Modifiers::SHIFT).key("Tab");
    editor.hold(Modifiers::ALT).key("ArrowRight");
    editor.hold(Modifiers::CONTROL).key("ArrowUp");
    let now = content(&editor);
    let written: Vec<(i64, i64, u8, u8)> = now
        .notes
        .iter()
        .filter(|(id, _)| !was.notes.contains_key(id))
        .map(|(_, note)| (note.start, note.length, note.pitch, note.velocity))
        .collect();
    assert_eq!(
        written,
        [(0, 240, 39, 100), (240, 240, 39, 100), (480, 240, 39, 100), (720, 480, 41, 108)]
    );
    assert_eq!(editor.applied().len(), 6, "an edit a key, an undo step each");
}

#[test]
fn the_cursor_is_drawn_and_kept_in_sight() {
    let mut editor = opened();
    assert!(editor.find("data-edit-cursor", "1.1").is_none(), "none until a key moves it");
    editor.key("PageDown").key("ArrowRight");
    let (x, _, _, tall) = editor.find("data-edit-cursor", "2.1").expect("a grid cell into bar 2");
    assert!(x > 0.0 && tall > 0.0);
    // Zoomed in on bar 1, each step still shows it.
    let camera = midi_editor::Camera {
        item: ids::ITEM,
        zoom: 200.0,
        row: 12.0,
        left: 0.0,
        top: 90.0,
    };
    editor.with_bench(|bench| {
        let mut view = bench.midi_view;
        let next = view.peek().apply(&MidiEditorAction::SetMidiCamera { camera: Some(camera) });
        view.set(next.expect("a camera"));
    });
    editor.settle();
    editor.key("PageDown").key("PageDown");
    let (x, y, _, _) = editor.find("data-edit-cursor", "4.1").expect("bar 4");
    let (roll_x, roll_y, roll_w, roll_h) = editor.find("data-roll", &ids::ITEM.0.to_string()).expect("the roll");
    assert!((roll_x..roll_x + roll_w).contains(&x), "{x} is over the roll");
    assert!((roll_y..roll_y + roll_h).contains(&y), "{y} is over the roll");
}

#[test]
fn tab_goes_from_note_to_note_and_a_bracket_from_chord_to_chord() {
    let mut editor = opened();
    editor.key("Tab");
    assert_eq!(selected(&mut editor), [ids::EB_ROOT.0], "the first note, the chord's lowest");
    editor.key("]");
    let second = content(&editor);
    let starts: BTreeSet<i64> = selected(&mut editor).iter().map(|id| second.notes[&NoteId(*id)].start).collect();
    assert_eq!(starts, BTreeSet::from([Q]), "everything that starts on beat 2");
    editor.hold(Modifiers::SHIFT).key("}");
    assert_eq!(selected(&mut editor).len(), 2, "and what starts on beat 3");
}

// ── each step by itself ─────────────────────────────────────────────────

/// Two notes on beat 1, one on beat 3, one off the grid in bar 2.
fn four() -> MidiItem {
    let notes = [(0, 60), (0, 64), (2 * Q, 67), (4 * Q + 100, 60)];
    MidiItem {
        notes: (1..)
            .map(NoteId)
            .zip(notes.map(|(at, pitch)| Note::new(at, 240, pitch, 100)))
            .collect(),
        length: 8 * Q,
        ..MidiItem::new()
    }
}

/// `view` with the cursor at `at` on `pitch`.
fn at(at: i64, pitch: u8) -> MidiView {
    let cursor = EditCursor {
        item: ITEM,
        at,
        pitch,
        anchor: None,
    };
    let put = MidiEditorAction::SetMidiCursor { cursor: Some(cursor) };
    MidiView::default().apply(&put).expect("somewhere")
}

fn asked(view: &MidiView, chosen: &[u64], work: impl FnOnce(&Editing<'_>) -> Done) -> Done {
    let content = four();
    // Three beats a bar, so a bar isn't a round number of anything.
    let tempo = tempo_map::TempoMap::constant(120.0, tempo_map::TimeSignature::new(3, 4));
    let item = content.item(ITEM, track::TrackId(1), 0.0, 4.0);
    work(&Editing {
        item: ITEM,
        content: &content,
        rows: None,
        selection: &chosen.iter().copied().map(NoteId).collect(),
        points: &BTreeSet::new(),
        lanes: &[],
        view,
        ids: 0,
        index: None,
        mouse: &MidiBindings::default(),
        measure: Some(&Measure::of(&item, &tempo)),
    })
}

/// Where the cursor is after, and the notes selected if that changed.
fn gone(done: &Done) -> (Option<(i64, u8)>, Option<Vec<u64>>) {
    let cursor = match &done.view {
        Some(MidiEditorAction::SetMidiCursor { cursor: Some(cursor) }) => Some((cursor.at, cursor.pitch)),
        _ => None,
    };
    (cursor, done.selection.as_ref().map(|notes| notes.iter().map(|id| id.0).collect()))
}

#[test]
fn a_step_goes_by_the_grid_the_beat_the_bar_or_a_row() {
    let go = |from: i64, to: CursorStep, by: i32| gone(&asked(&at(from, 60), &[], |ed| moved(ed, to, by, false))).0;
    assert_eq!(go(0, Grid, 1), Some((240, 60)));
    assert_eq!(go(100, Grid, 1), Some((240, 60)), "off the grid: to the next line");
    assert_eq!(go(300, Grid, -1), Some((240, 60)));
    assert_eq!(go(0, Grid, -1), Some((0, 60)), "never before the item");
    assert_eq!(go(100, Beat, 2), Some((2 * Q, 60)));
    assert_eq!(go(Q, Bar, 1), Some((3 * Q, 60)), "three beats a bar");
    assert_eq!(go(7 * Q, Bar, -2), Some((3 * Q, 60)));
    assert_eq!(go(Q, Bar, -3), Some((0, 60)));
    assert_eq!(go(0, Row, 2), Some((0, 62)));
    assert_eq!(go(0, Row, -90), Some((0, 0)), "the keyboard's end");
}

#[test]
fn extending_selects_what_the_cursor_passes_and_gives_it_back() {
    let mut view = at(0, 60);
    let mut chosen = Vec::new();
    let mut extended = |to, by| {
        let done = asked(&view, &chosen, |ed| moved(ed, to, by, true));
        view = view.apply(done.view.as_ref().expect("moved")).expect("somewhere");
        chosen = gone(&done).1.expect("a selection");
        chosen.clone()
    };
    assert_eq!(extended(Bar, 1), [1, 2, 3]);
    assert_eq!(extended(Beat, -1), [1, 2], "beat 3's isn't passed any more");
    assert_eq!(extended(Bar, 2), [1, 2, 3, 4]);
}

#[test]
fn from_note_to_note_is_in_the_order_they_play() {
    let go = |from: i64, chosen: &[u64], to, by, extend| gone(&asked(&at(from, 60), chosen, |ed| moved(ed, to, by, extend)));
    let note = CursorStep::Note;
    assert_eq!(
        go(0, &[], note, 1, false),
        (Some((0, 60)), Some(vec![1])),
        "the one under the cursor first"
    );
    assert_eq!(go(0, &[1], note, 1, false), (Some((0, 64)), Some(vec![2])));
    assert_eq!(go(0, &[1], note, 1, true), (Some((0, 64)), Some(vec![1, 2])));
    assert_eq!(go(0, &[3], note, 1, false).1, Some(vec![4]), "from what the pointer selected");
    assert_eq!(go(0, &[1], Chord, 1, false).1, Some(vec![3]), "over the rest of its chord");
    assert_eq!(go(2 * Q, &[3], Chord, -1, false), (Some((0, 64)), Some(vec![1, 2])));
    assert_eq!(go(0, &[4], note, 1, false), (None, None), "none after the last");
}

#[test]
fn length_and_velocity_go_by_a_step_and_stop_where_they_must() {
    let key = |key| {
        asked(&MidiView::default(), &[1, 3], |ed| gesture::key(ed, key))
            .action
            .expect("an edit")
    };
    let lengths = |action: &MidiItemAction| four().apply(action).expect("taken").notes[&NoteId(1)].length;
    assert_eq!(lengths(&key(Key::Lengthen(1))), 480);
    assert_eq!(lengths(&key(Key::Lengthen(-1))), 240, "a grid cell is the shortest");
    let louder = four().apply(&key(Key::Louder(50))).expect("taken");
    assert_eq!((louder.notes[&NoteId(1)].velocity, louder.notes[&NoteId(2)].velocity), (127, 100));
}

/// The four notes after `done`'s edit, by where they start and end.
fn spans(done: &Done) -> Vec<(i64, i64, u8)> {
    let edit = done.action.as_ref().expect("an edit");
    let after = four().apply(edit).expect("taken");
    after.notes.values().map(|note| (note.start, note.end(), note.pitch)).collect()
}

#[test]
fn a_chord_played_is_written_a_grid_cell_long_and_the_cursor_goes_on() {
    let done = asked(&at(3 * Q, 60), &[1], |ed| step::written(ed, &[(62, 90), (65, 70)]));
    assert_eq!(gone(&done), (Some((3 * Q + 240, 62)), Some(vec![])), "and nothing is selected");
    let written = spans(&done);
    assert_eq!(written.len(), 6);
    assert_eq!(written[4..], [(3 * Q, 3 * Q + 240, 62), (3 * Q, 3 * Q + 240, 65)]);
    let rested = asked(&at(3 * Q, 60), &[], step::rested);
    assert!(rested.action.is_none());
    assert_eq!(gone(&rested).0, Some((3 * Q + 240, 60)));
}

#[test]
fn a_tie_lengthens_what_ends_at_the_cursor_and_back_undoes_it() {
    let tied = asked(&at(240, 60), &[], step::tied);
    assert_eq!(gone(&tied).0, Some((480, 60)));
    assert_eq!(spans(&tied)[..2], [(0, 480, 60), (0, 480, 64)]);
    let nothing = asked(&at(Q, 60), &[], step::tied);
    assert!(nothing.action.is_none() && nothing.view.is_none(), "nothing ends there");

    let back = asked(&at(240, 60), &[], step::back);
    assert_eq!(gone(&back).0, Some((0, 60)));
    assert_eq!(spans(&back).len(), 2, "the chord is gone");
    let start = asked(&at(0, 60), &[], step::back);
    assert!(start.action.is_none() && start.view.is_none(), "never before the item");
}

#[test]
fn delete_with_nothing_selected_takes_the_last_step_back_only_in_step_input() {
    let on = at(240, 60).apply(&MidiEditorAction::SetMidiStep { on: Some(true) }).expect("on");
    let delete = |view: &MidiView| asked(view, &[], |ed| gesture::key(ed, Key::Delete));
    assert_eq!(gone(&delete(&on)).0, Some((0, 60)));
    assert_eq!(gone(&delete(&at(240, 60))).0, None);
}

#[test]
fn a_note_coming_in_is_drawn_where_its_played() {
    let tempo = tempo_map::TempoMap::constant(120.0, tempo_map::TimeSignature::new(4, 4));
    let item = four().item(ITEM, track::TrackId(1), 2.0, 4.0);
    let note = crate::Incoming {
        start: 2.5,
        end: 3.0,
        pitch: 61,
        velocity: 80,
    };
    let (start, end, row) = note.on(&item, &tempo, None).expect("on a beat ruler");
    assert!(
        (start - Q as f64).abs() < 1e-6 && (end - 2.0 * Q as f64).abs() < 1e-6,
        "{start} {end}"
    );
    assert_eq!(row, 61);
}
