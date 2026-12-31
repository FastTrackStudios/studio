//! Several items in one editor (#842): the front one's notes with the
//! others behind it, placed by when they play whatever their rulers; a
//! ghost pressed, a locked one passed through; an edit over two items one
//! action.

use dioxus::prelude::*;
use item::ItemId;
use midi_editor::{Dial, MidiEditorAction as A, Panel};
use midi_item::{MidiItem, NoteId};
use timeline_view_model::Edit;
use view_fixtures::midi::{beside, ids};
use view_shell::View;
use view_test::{Modifiers, Mounted};

fn opened(view: &[A]) -> Mounted {
    let mut editor = Mounted::new(View::MidiEditor, view_fixtures::midi::midi_items());
    shown(&mut editor, view);
    editor
}

/// The view after `actions`, as the shell runs them.
fn shown(editor: &mut Mounted, actions: &[A]) {
    editor.with_bench(|bench| {
        for action in actions {
            let next = bench.midi_view.peek().apply(action).expect("a view it can have");
            let mut view = bench.midi_view;
            view.set(next);
        }
    });
    editor.settle();
}

fn notes(editor: &Mounted, item: ItemId) -> MidiItem {
    MidiItem::of(editor.project().items.get(item).expect("the item")).expect("a MIDI item")
}

fn together() -> A {
    A::SetMidiDial {
        dial: Dial::ItemsEdit,
        value: Some(1.0),
    }
}

/// Every note there is, a semitone up, by the keys.
fn everything_up(editor: &mut Mounted) {
    let at = editor.middle("data-note", "101").expect("the melody's first note");
    editor.click(at).hold(Modifiers::CONTROL).key("a");
    editor.hold(Modifiers::empty()).key("ArrowUp");
}

/// How many of `of`'s notes are behind.
fn ghosts(editor: &Mounted, of: &str) -> usize {
    let words = format!("data-ghost-of={of}");
    editor.tree().lines().filter(|line| line.contains(&words)).count()
}

#[test]
fn two_items_on_different_rulers_line_up_in_project_time() {
    let editor = opened(&[]);
    // The pad's quarter is half as fast: its second note, the higher, plays
    // from bar 3 to 4.
    let (left, _, width, _) = editor.find("data-ghost-of", "Pad").expect("its notes are behind");
    let at = |beat| editor.find("data-roll-beat", beat).expect("on the ruler").0;
    assert!((left - at("3.1")).abs() <= 1.0, "{left} is where bar 3 is, {}", at("3.1"));
    assert!((left + width - at("4.1")).abs() <= 1.0, "and lasts until bar 4");
}

#[test]
fn a_ghost_pressed_brings_its_item_to_the_front_where_it_was() {
    let mut editor = opened(&[]);
    assert_eq!((ghosts(&editor, "Bass"), ghosts(&editor, "Keys")), (4, 0));
    let was = editor.find("data-ghost-of", "Bass").expect("behind");
    editor.click(editor.middle("data-ghost-of", "Bass").expect("behind"));
    assert_eq!(ghosts(&editor, "Bass"), 0, "it's in front");
    assert!(ghosts(&editor, "Keys") > 0, "the keys are behind");
    let now = editor.find("data-note", "1").expect("the bass's first note");
    assert!((now.0 - was.0).abs() <= 1.0 && (now.1 - was.1).abs() <= 1.0, "nothing jumped");
    assert_eq!(editor.applied().len(), 0, "the song is as it was");
}

#[test]
fn a_ghost_note_is_not_hit_when_its_item_is_locked() {
    let mut editor = opened(&[A::LockMidiItem {
        item: beside::BASS_ITEM,
        locked: Some(true),
    }]);
    let at = editor.middle("data-ghost-of", "Bass").expect("still drawn");
    editor.click(at);
    assert_eq!(ghosts(&editor, "Bass"), 4, "still behind");
    assert_eq!(editor.with_bench(|bench| bench.midi_view.peek().items.focus), None);
}

#[test]
fn an_item_hidden_is_not_drawn_and_not_edited() {
    let mut editor = opened(&[
        together(),
        A::ShowMidiItem {
            item: beside::BASS_ITEM,
            shown: Some(false),
        },
    ]);
    assert_eq!(ghosts(&editor, "Bass"), 0);
    everything_up(&mut editor);
    assert_eq!(notes(&editor, beside::BASS_ITEM).notes[&NoteId(1)].pitch, 39);
    assert_eq!(notes(&editor, ids::ITEM).notes[&ids::EB_ROOT].pitch, 52);
}

#[test]
fn a_move_across_two_items_is_one_undo_step() {
    let mut editor = opened(&[together()]);
    everything_up(&mut editor);
    let pitch = |item, id| notes(&editor, item).notes[&NoteId(id)].pitch;
    assert_eq!(
        (pitch(ids::ITEM, 1), pitch(beside::BASS_ITEM, 1), pitch(beside::PAD_ITEM, 1)),
        (52, 40, 68)
    );
    let applied = editor.applied();
    assert!(
        matches!(&applied[..], [Edit::Together(items)] if items.len() == 3),
        "one action, one step: {applied:?}"
    );
}

#[test]
fn notes_sent_to_another_item_are_followed_there_and_a_copy_is_not() {
    let press = |value| A::SetMidiDial {
        dial: Dial::ItemsPress,
        value: Some(value),
    };
    for (value, left, there) in [(1.0, 23, 7), (2.0, 26, 7)] {
        let mut editor = opened(&[A::SetMidiPanel { panel: Some(Panel::Items) }, press(value)]);
        editor.with_bench(|bench| {
            let notes = [NoteId(1), NoteId(2), NoteId(3)];
            let mut selection = bench.midi_selection;
            selection.set(midi_selection::MidiSelection {
                item: Some(ids::ITEM),
                notes: notes.into(),
                ..Default::default()
            });
        });
        editor.settle();
        let (x, y, _, h) = editor.find("data-open-item", "Bass").expect("in the list");
        editor.click((x + 20.0, y + h / 2.0));
        assert_eq!(notes(&editor, ids::ITEM).notes.len(), left);
        assert_eq!(notes(&editor, beside::BASS_ITEM).notes.len(), there);
        assert_eq!(editor.applied().len(), 1, "one step");
        let front = editor.with_bench(|bench| bench.midi_view.peek().items.focus);
        assert_eq!(front, (value < 2.0).then_some(beside::BASS_ITEM));
    }
}

#[test]
fn the_songs_chords_and_sections_are_over_the_roll_and_can_be_put_away() {
    let mut editor = opened(&[]);
    let there = |editor: &Mounted, kind, name| editor.find(kind, name).is_some();
    assert!(there(&editor, "data-song-chord", "Cm"));
    let bar = |beat| editor.find("data-roll-beat", beat).expect("on the ruler").0;
    let (x, ..) = editor.find("data-song-chord", "Cm").expect("over the roll");
    assert!((x - bar("2.1")).abs() <= 1.0, "it starts with its bar");
    let marked = editor.tree().lines().filter(|line| line.contains("data-song-marker=")).count();
    assert!(marked >= 2, "the two sections");
    let off = A::SetMidiDial {
        dial: Dial::Bands,
        value: Some(3.0),
    };
    let top = editor.find("data-keys", "true").expect("the keys").1;
    shown(&mut editor, &[off]);
    assert!(!there(&editor, "data-song-chord", "Cm"));
    assert!(editor.find("data-keys", "true").expect("the keys").1 < top, "the roll has the room");
}

#[test]
fn one_item_open_has_no_list_and_no_ends() {
    let editor = Mounted::new(View::MidiEditor, view_fixtures::midi::midi());
    assert!(!editor.tree().contains("data-midi-panel=Items"));
}

#[test]
fn a_song_and_its_first_section_dont_print_over_each_other() {
    let mark = |name: &str, from: f64, to: Option<f64>| midi_editor::BandMark {
        from,
        to,
        name: name.into(),
        colour: None,
        tones: 0,
    };
    let bands = midi_editor::Bands {
        chords: Vec::new(),
        markers: vec![
            mark("Small Room", 0.0, Some(8.0)),
            mark("VS", 0.0, Some(4.0)),
            mark("Fill", 3.0, None),
            mark("CH", 4.0, Some(8.0)),
        ],
    };
    let item = MidiItem::new().item(ids::ITEM, ids::TRACK, 0.0, 8.0);
    let tempo = tempo_map::TempoMap::default();
    let shown = crate::open_items::song_bands(&bands, &midi_editor::MidiView::default(), (&item, &tempo, 0));
    let names: Vec<&str> = shown[0].marks.iter().map(|(_, _, mark)| mark.name.as_str()).collect();
    assert_eq!(names, ["VS", "Fill", "CH"]);
}
