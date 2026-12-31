//! The MIDI screenset: the arrangement over the MIDI editor, opened on the
//! MIDI item a person has selected. Two people editing one item see each
//! other's notes arrive and each other's pointer.

use super::common;

use common::{Room, Window, engine, run};
use dioxus::prelude::*;
use midi_item::{MidiItem, MidiItemAction, NewNote, Note, NoteId};
use project::{Project, ProjectState};
use timeline::{Pick, TimelineAction};
use track::{Track, TrackId};

const KEYS: TrackId = TrackId(1);

fn room() -> Room {
    let engine = engine();
    let mut content = MidiItem::new();
    content.notes.insert(NoteId(1), Note::new(0, 960, 60, 100));
    let song = ProjectState::from_parts([Track::new(KEYS, "Keys")], [content.item(item::ItemId(10), KEYS, 0.0, 4.0)]);
    engine.project.execute_all(song.building_actions()).expect("the song builds");
    Room::new(engine, 0)
}

fn select_the_item(studio: &std::rc::Rc<std::cell::RefCell<crate::studio::Studio>>) {
    run(
        studio,
        TimelineAction::SelectItems {
            items: vec![item::ItemId(10)],
            how: Pick::Only,
        },
    )
    .expect("a selection");
}

#[test]
fn the_midi_screenset_opens_the_editor_on_the_selected_midi_item() {
    let mut room = room();
    let cody = room.join(1, "Cody");
    room.pump();
    let mut window = Window::open_on(cody.clone(), None, "MIDI");
    assert!(
        window.html().contains(r#"data-midi-editor="none""#),
        "nothing selected: it says to select one"
    );
    select_the_item(&cody);
    window.does(crate::screen::Screen::redraw);
    window.settle();
    let html = window.html();
    assert!(html.contains(r#"data-midi-editor="10""#), "the editor on item 10");
    assert!(html.find("data-lanes") < html.find("data-midi-editor"), "under the arrangement");
    assert!(window.midi_shows("note", "note_name", "C4"), "its note, named");
}

#[test]
fn a_note_one_person_adds_arrives_in_the_others_editor() {
    let mut room = room();
    let (cody, ana) = (room.join(1, "Cody"), room.join(2, "Ana"));
    room.pump();
    select_the_item(&cody);
    select_the_item(&ana);
    let mut codys = Window::open_on(cody.clone(), Some(room.hub.clone()), "MIDI");
    let mut anas = Window::open_on(ana.clone(), None, "MIDI");

    // What Ana's editor sends when she draws a note: an id from her span.
    let id = NoteId(2 * midi_editor_view::model::gesture::ID_SPAN + 1);
    let added = MidiItemAction::AddNotes {
        id: item::ItemId(10),
        notes: vec![NewNote {
            id,
            note: Note::new(960, 960, 64, 90),
        }],
    };
    anas.does(|screen| screen.run_midi(added)).expect("taken");
    room.pump();
    codys.tick();
    codys.settle();
    assert!(codys.midi_shows("note", "note", &id.0.to_string()), "Ana's E4 in Cody's editor");
    assert_eq!(room.engine.project.state(), cody.borrow().project(), "and in what the engine plays");

    // Cody moves it; Ana sees it move.
    let moved = MidiItemAction::MoveNotes {
        id: item::ItemId(10),
        notes: vec![id].into(),
        ticks: 960,
        semitones: 0,
    };
    codys.does(|screen| screen.run_midi(moved)).expect("taken");
    room.pump();
    anas.tick();
    let item = ana.borrow().project().items.get(item::ItemId(10)).cloned().expect("the item");
    assert_eq!(MidiItem::of(&item).expect("MIDI").notes[&id].start, 1920);
}

#[test]
fn a_refused_midi_edit_is_said_and_changes_nothing() {
    let mut room = room();
    let cody = room.join(1, "Cody");
    room.pump();
    select_the_item(&cody);
    let mut window = Window::open_on(cody.clone(), None, "MIDI");
    let before = cody.borrow().project();
    let up = MidiItemAction::TransposeNotes {
        id: item::ItemId(10),
        notes: vec![NoteId(1)].into(),
        semitones: 100,
    };
    assert!(window.does(|screen| screen.run_midi(up)).is_err());
    assert_eq!(cody.borrow().project(), before);
    assert!(
        window.does(|screen| screen.refused.peek().clone()).is_some(),
        "on the window's line"
    );
}

#[test]
fn another_persons_pointer_over_the_item_is_drawn_in_the_editor() {
    let mut room = room();
    let (cody, ana) = (room.join(1, "Cody"), room.join(2, "Ana"));
    room.pump();
    select_the_item(&cody);
    select_the_item(&ana);
    let mut codys = Window::open_on(cody.clone(), Some(room.hub.clone()), "MIDI");
    let mut anas = Window::open_on(ana.clone(), None, "MIDI");

    // What Ana's editor reports as her pointer crosses beat 2 of the item.
    let item = ana.borrow().project().items.get(item::ItemId(10)).cloned().expect("the item");
    anas.does(|screen| {
        screen.midi_pointer(
            &item,
            Some(midi_editor_view::Pointing {
                ticks: 960.0,
                pitch: Some(64),
            }),
        )
    });
    room.now_ms += 200.0;
    ana.borrow_mut().send_presence(room.now_ms);
    room.pump();
    codys.tick();
    codys.settle();

    let pointer = cody.borrow().others()[0].presence.pointer.expect("Ana's pointer");
    assert_eq!(pointer.track, Some(KEYS));
    assert!((pointer.seconds - 0.5).abs() < 1e-9, "beat 2 at 120 bpm: {}", pointer.seconds);
    assert!(
        codys.midi_shows("pointer", "pointer", "Ana"),
        "drawn in Cody's editor with her name"
    );
}

/// A key pressed in the MIDI editor (the panel said so), as the window runs it.
fn key_in_midi(window: &mut Window, keys: &str) -> bool {
    let chord = key_bindings::Keys::parse(keys).expect("keys").0.remove(0);
    window.does(|screen| {
        screen.key_in(key_bindings::Context::Midi);
        screen.key(chord, false, false)
    })
}

#[test]
fn the_midi_editors_keys_are_the_keymaps_and_its_selection_is_our_presence() {
    let mut room = room();
    let cody = room.join(1, "Cody");
    room.pump();
    select_the_item(&cody);
    let mut window = Window::open_on(cody.clone(), None, "MIDI");

    assert!(
        key_in_midi(&mut window, "<C-a>"),
        "the keymap's ctrl+A, in the MIDI editor's context"
    );
    let selected = cody.borrow().midi_selection().clone();
    assert_eq!(
        (selected.item, selected.notes.into_iter().collect::<Vec<_>>()),
        (Some(item::ItemId(10)), vec![NoteId(1)]),
        "every note: a midi_selection"
    );
    assert_eq!(cody.borrow().presence().midi.notes.len(), 1, "sent as our presence");

    assert!(key_in_midi(&mut window, "<S-up>"), "shift+↑");
    let pitch = |studio: &std::rc::Rc<std::cell::RefCell<crate::studio::Studio>>| {
        MidiItem::of(studio.borrow().project().items.get(item::ItemId(10)).expect("the item"))
            .expect("MIDI")
            .notes[&NoteId(1)]
            .pitch
    };
    assert_eq!(pitch(&cody), 72, "an octave up");

    assert!(key_in_midi(&mut window, "<delete>"), "Delete: the notes, not the item");
    let item = cody
        .borrow()
        .project()
        .items
        .get(item::ItemId(10))
        .cloned()
        .expect("the item is still there");
    assert!(MidiItem::of(&item).expect("MIDI").notes.is_empty(), "its note is gone");
    assert!(cody.borrow().midi_selection().notes.is_empty(), "and nothing is selected");
}

#[test]
fn the_midi_editors_grid_and_snap_are_the_windows_own_actions() {
    let mut room = room();
    let cody = room.join(1, "Cody");
    room.pump();
    select_the_item(&cody);
    let mut window = Window::open_on(cody.clone(), None, "MIDI");
    window.does(|screen| {
        screen.run_action(actions::Action::MidiEditor(midi_editor::MidiEditorAction::SetMidiGrid {
            ticks: 480,
        }))
    });
    assert!(key_in_midi(&mut window, "s"), "s: snap");
    let view = cody.borrow().midi_view().clone();
    assert_eq!((view.grid, view.snap), (480, false));
    window.settle();
    let drawn = window.screen.midi_geometry.borrow().clone().expect("drawn");
    let has = |anchor: &tool::Anchor, field: &str, value: &tool::Value| {
        anchor.fields.iter().any(|(name, have)| &**name == field && have == value)
    };
    assert!(
        drawn
            .of_kind("control")
            .any(|anchor| has(anchor, "control", &tool::Value::Text("snap".into())) && has(anchor, "on", &tool::Value::Flag(false))),
        "the tool bar shows snap off"
    );
    assert!(
        drawn
            .of_kind("grid")
            .any(|anchor| has(anchor, "grid", &tool::Value::Text("1/8".into())) && has(anchor, "selected", &tool::Value::Flag(true))),
        "and the grid chosen"
    );
}

#[test]
fn another_persons_selected_notes_are_drawn_in_the_editor() {
    let mut room = room();
    let (cody, ana) = (room.join(1, "Cody"), room.join(2, "Ana"));
    room.pump();
    select_the_item(&cody);
    select_the_item(&ana);
    let mut codys = Window::open_on(cody.clone(), Some(room.hub.clone()), "MIDI");
    let mut anas = Window::open_on(ana.clone(), None, "MIDI");
    let picks = |notes: Vec<NoteId>| {
        midi_editor_view::Edit::Select(midi_selection::SelectionAction::SelectNotes {
            item: item::ItemId(10),
            notes,
            how: midi_selection::Pick::Only,
        })
    };
    let mut seen_after = |edit| {
        anas.does(|screen| screen.run_midi_edit(edit)).expect("selected");
        room.now_ms += 200.0;
        ana.borrow_mut().send_presence(room.now_ms);
        room.pump();
        codys.tick();
        codys.settle();
        codys.midi_shows("held", "person", "Ana")
    };
    assert!(seen_after(picks(vec![NoteId(1)])), "the C4, held by Ana");
    if let Some(folder) = std::env::var_os("PHONE_PICTURES") {
        let (mut window, _screen) = super::toolbars::drawn::drawn((1280, 800), cody.clone(), "MIDI");
        super::strip_lists::settle(&mut window, 200.0);
        let to = std::path::Path::new(&folder).join("a69-1137-notes.png");
        headless_window::write_png(&to, &window.pixels()).expect("written");
    }
    assert!(!seen_after(picks(Vec::new())), "let go of");
    assert!(cody.borrow().midi_selection().notes.is_empty(), "Cody's own selection is his");
}

#[test]
fn a_tools_key_held_is_that_tool_until_its_let_go_and_never_the_arrangements_action() {
    use midi_editor::MidiTool;
    let mut room = room();
    let cody = room.join(1, "Cody");
    room.pump();
    select_the_item(&cody);
    let mut window = Window::open_on(cody.clone(), None, "MIDI");
    let hand = || cody.borrow().midi_view().tool_now();
    let before = cody.borrow().project();
    for (key, tool) in [
        ("d", MidiTool::Draw),
        ("p", MidiTool::Paint),
        ("e", MidiTool::Erase),
        ("x", MidiTool::Split),
        ("g", MidiTool::Glue),
        ("k", MidiTool::Mute),
        ("v", MidiTool::Loudness),
        ("a", MidiTool::Lasso),
    ] {
        assert!(key_in_midi(&mut window, key), "{key} is the keymap's");
        assert_eq!(hand(), tool, "{key} down");
        window.does(|screen| screen.key_up(key, false));
        assert_eq!(hand(), MidiTool::Pointer, "{key} let go");
    }
    assert!(key_in_midi(&mut window, "2") && hand() == MidiTool::Draw, "2 takes it up for good");
    assert_eq!(cody.borrow().project(), before, "no item deleted, joined or split");
}

#[test]
fn a_panel_kept_in_one_window_is_there_in_the_next() {
    use midi_editor::{Dial, MidiEditorAction as A, Panel};
    let mut room = room();
    let (cody, ana) = (room.join(1, "Cody"), room.join(2, "Ana"));
    room.pump();
    let mut window = Window::open_on(cody.clone(), Some(room.hub.clone()), "MIDI");
    for action in [
        A::SetMidiDial {
            dial: Dial::StrumSpread,
            value: Some(120.0),
        },
        A::KeepMidiPreset {
            panel: Panel::Strum,
            name: Some("Slow".into()),
        },
    ] {
        window.does(|screen| screen.run_action(actions::Action::MidiEditor(action)));
    }
    common::advance(2_000.0);
    window.tick();
    let kept = room.engine.device_settings().midi_presets;
    assert_eq!(kept.len(), 1, "with this device's settings");
    assert_eq!((kept[0].name.as_str(), kept[0].dials[&Dial::StrumSpread]), ("Slow", 120.0));
    let mut next = Window::open_on(ana.clone(), Some(room.hub.clone()), "MIDI");
    common::advance(2_000.0);
    next.tick();
    assert_eq!(ana.borrow().midi_view().presets, kept);
}

/// The chart's keys write on an item's staff: with step input on and the
/// staff shown, `6` then `g` is a half-note G at the cursor, in this
/// window's own notes; Escape gives the keys back to the keymap.
#[test]
fn the_charts_note_input_writes_on_a_midi_items_staff() {
    use midi_editor::MidiEditorAction as A;
    let mut room = room();
    let cody = room.join(1, "Cody");
    room.pump();
    select_the_item(&cody);
    let mut window = Window::open_on(cody.clone(), None, "MIDI");
    let notes = || {
        MidiItem::of(cody.borrow().project().items.get(item::ItemId(10)).expect("the item"))
            .expect("MIDI")
            .notes
    };
    let on = |window: &mut Window, action: A| {
        window
            .does(|screen| screen.run_midi_edit(midi_editor_view::Edit::View(action)))
            .expect("shown");
    };
    on(&mut window, A::SetMidiStep { on: Some(true) });
    on(&mut window, A::SetMidiStaff { on: Some(true) });
    assert!(key_in_midi(&mut window, "<right>"), "past the C4: a quarter on");
    assert!(key_in_midi(&mut window, "6"), "a half note");
    assert!(key_in_midi(&mut window, "g"));
    let written: Vec<_> = notes().values().map(|note| (note.start, note.length, note.pitch)).collect();
    assert_eq!(written, [(0, 960, 60), (960, 1920, 55)], "the G under middle C, the nearest");
    assert!(key_in_midi(&mut window, "B"), "a capital: on its chord");
    assert_eq!(notes().len(), 3);

    assert!(key_in_midi(&mut window, "<escape>"), "out of note input");
    key_in_midi(&mut window, "g");
    assert_eq!(notes().len(), 3, "the keymap's again");
}
