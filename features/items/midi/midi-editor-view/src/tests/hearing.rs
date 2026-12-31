//! What an edit is heard as (#850): the note pressed, drawn, moved, a key of
//! the piano, the ruler scrubbed; and that whatever started sounding is let
//! go of, however the gesture ends.

use dioxus::prelude::*;
use midi_audition::{HeardNote, MidiAuditionAction as A};
use view_fixtures::midi::ids;
use view_shell::View;
use view_test::{Modifiers, Mounted};

fn opened() -> Mounted {
    Mounted::new(View::MidiEditor, view_fixtures::midi::midi())
}

/// What was asked to be heard since the last look: each ask's keys.
fn heard(editor: &mut Mounted) -> Vec<Vec<u8>> {
    let asked = editor.with_bench(|bench| std::mem::take(&mut *bench.midi_heard.borrow_mut()));
    let keys = |ask: A| match ask {
        A::HearNotes { item, notes, .. } => {
            assert_eq!(item, ids::ITEM);
            Some(notes.iter().map(|note: &HeardNote| note.pitch).collect())
        }
        A::SoloItems { .. } => None,
    };
    asked.into_iter().filter_map(keys).collect()
}

#[test]
fn a_note_pressed_and_moved_is_heard_on_each_key_and_let_go_of() {
    let mut editor = opened();
    let (x, y) = editor.middle("data-note", &ids::EB_ROOT.0.to_string()).expect("the note");
    let (_, _, _, row) = editor.find("data-note", &ids::EB_ROOT.0.to_string()).expect("the note");
    editor.down((x, y));
    assert_eq!(heard(&mut editor), [vec![51]], "as it's taken hold of");
    editor.move_to((x, y + row), true);
    editor.move_to((x, y + 2.0 * row), true);
    let moved = heard(&mut editor);
    assert_eq!(moved.last(), Some(&vec![49]), "on the key it's over: {moved:?}");
    editor.up((x, y + 2.0 * row));
    assert_eq!(heard(&mut editor).last(), Some(&Vec::new()), "let go");
}

#[test]
fn a_cancelled_drag_lets_go_of_its_note() {
    let mut editor = opened();
    let (x, y) = editor.middle("data-note", &ids::EB_ROOT.0.to_string()).expect("the note");
    editor.down((x, y));
    editor.move_to((x + 30.0, y), true);
    assert!(!heard(&mut editor).is_empty());
    editor.key("Escape");
    assert_eq!(heard(&mut editor).last(), Some(&Vec::new()));
}

#[test]
fn a_key_of_the_piano_is_struck_harder_to_its_right() {
    let mut editor = opened();
    let (x, y, w, h) = editor.find("data-key", "60").expect("middle C");
    let mut velocity = |at: f32| {
        editor.down((x + w * at, y + h / 2.0));
        let asked = editor.with_bench(|bench| std::mem::take(&mut *bench.midi_heard.borrow_mut()));
        editor.up((x + w * at, y + h / 2.0));
        // Letting go is said too.
        editor.with_bench(|bench| bench.midi_heard.borrow_mut().clear());
        match asked.first() {
            Some(A::HearNotes { notes, .. }) => (notes[0].pitch, notes[0].velocity),
            other => panic!("a key is heard, not {other:?}"),
        }
    };
    let (soft, hard) = (velocity(0.1), velocity(0.6));
    assert_eq!((soft.0, hard.0), (60, 60));
    assert!(soft.1 < hard.1, "{} then {}", soft.1, hard.1);
}

#[test]
fn nothing_is_heard_with_hear_off_but_a_scrub_and_a_chord_asked_for() {
    let mut editor = opened();
    editor.with_bench(|bench| {
        let mut view = bench.midi_view;
        let off = view.peek().apply(&midi_editor::MidiEditorAction::HearMidiEdits { on: Some(false) });
        view.set(off.expect("nothing refused"));
    });
    editor.settle();
    let (x, y) = editor.middle("data-note", &ids::EB_ROOT.0.to_string()).expect("the note");
    editor.click((x, y));
    editor.key("ArrowUp");
    assert_eq!(heard(&mut editor), Vec::<Vec<u8>>::new());
    editor.key("h");
    assert_eq!(heard(&mut editor), [vec![52]], "asked for: the note selected");
    let (_, ruler) = editor.middle("data-roll-ruler", "true").expect("the ruler");
    editor.hold(Modifiers::ALT);
    editor.down((x, ruler));
    let under = heard(&mut editor);
    assert!(under[0].len() > 1, "the chord under the pointer: {under:?}");
    editor.up((x, ruler));
    assert_eq!(heard(&mut editor).last(), Some(&Vec::new()));
}

#[test]
fn a_note_written_or_moved_by_a_key_is_heard_for_a_moment() {
    let mut editor = opened();
    editor.key("i");
    assert_eq!(heard(&mut editor).len(), 1, "written");
    editor.key("Tab");
    editor.key("ArrowUp");
    let asked = editor.with_bench(|bench| bench.midi_heard.borrow().clone());
    assert_eq!(asked.len(), 2, "come to, and put on another key");
    assert!(
        asked.iter().all(|ask| matches!(ask, A::HearNotes { ms: Some(_), .. })),
        "each ends by itself"
    );
}

#[test]
fn an_editor_closed_with_solo_on_lets_everything_be_heard_again() {
    let mut editor = opened();
    editor.with_bench(|bench| {
        let mut view = bench.midi_view;
        let on = view.peek().apply(&midi_editor::MidiEditorAction::SoloMidiItems { on: None });
        view.set(on.expect("nothing refused"));
    });
    editor.settle();
    let all = editor.with_bench(|bench| bench.midi_heard.clone());
    assert_eq!(*all.borrow(), [A::SoloItems { items: vec![ids::ITEM] }]);
    drop(editor);
    assert_eq!(all.borrow().last(), Some(&A::SoloItems { items: vec![] }));
}
