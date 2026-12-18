//! `session point` reaches the MIDI editor: an input aimed at it (a
//! `midi.` target, a note's anchor, a window point over it, or what
//! follows a press there) is the editor's, through its tool host
//! (`fts.midi`) as the mouse's is; anything else goes where it went.

use midi_editor_view::remote::{Aim, PointerInput as Midi};
use midi_item::{MidiItem, Note, NoteId};
use project::{Project as _, ProjectState};
use timeline_view::PointerInput;
use timeline_view_model::pointing::Target;
use tool::{Button, Held};
use track::{Track, TrackId};

use super::common::{Room, Window, engine, run};
use crate::control::{to_midi, to_mixer};

/// The MIDI editor: the window's bottom, below y 400.
fn over((_, y): (f64, f64)) -> bool {
    y >= 400.0
}

fn target(words: &str) -> Target {
    Target::parse(words).expect("a target")
}

fn press(at: &str, held: Held) -> PointerInput {
    PointerInput::Press {
        at: target(at),
        held,
        button: Button::Left,
        clicks: 1,
    }
}

#[test]
fn a_midi_target_or_a_point_over_the_editor_is_the_editors() {
    assert_eq!(
        to_midi(&press("midi.note[pitch=60,at=bar 3]", Held::NONE), over, false),
        Some(Midi::Press {
            at: Aim::find("midi.note", "pitch=60,at=bar 3"),
            held: Held::NONE,
            clicks: 1
        }),
        "every field, past the first `=`"
    );
    assert!(matches!(
        to_midi(&press("note:7@end", Held::NONE), over, false),
        Some(Midi::Press { at: Aim::Anchor(_), .. })
    ));
    assert!(matches!(
        to_midi(&press("120,450", Held::NONE), over, false),
        Some(Midi::Press {
            at: Aim::Window { .. },
            ..
        })
    ));
    assert_eq!(to_midi(&press("120,100", Held::NONE), over, false), None, "over the arrangement");
    assert_eq!(
        to_midi(&press("t=2,track=1", Held::NONE), over, true),
        None,
        "a time is the arrangement's"
    );
    assert_eq!(to_midi(&press("item:3", Held::NONE), over, false), None);
    assert_eq!(
        to_midi(&press("mixer.fader[track=Bass]", Held::NONE), over, false),
        None,
        "the mixer's"
    );
    assert_eq!(
        to_mixer(&press("midi.note[pitch=60]", Held::NONE), |_| false, false),
        None,
        "and not the mixer's"
    );
}

#[test]
fn a_drag_begun_in_the_editor_stays_its_until_its_let_go() {
    let moved = PointerInput::Move {
        to: target("120,100"),
        held: Held::NONE,
    };
    assert!(
        matches!(to_midi(&moved, over, true), Some(Midi::Move { .. })),
        "dragged up out of the editor"
    );
    assert_eq!(to_midi(&moved, over, false), None, "the arrangement's own drag");
    let placed = PointerInput::Place { at: target("120,100") };
    assert!(
        matches!(to_midi(&placed, over, true), Some(Midi::Place { .. })),
        "a move's end, placed first, follows it"
    );
    let released = PointerInput::Release {
        at: None,
        held: Held::NONE,
    };
    assert_eq!(
        to_midi(&released, over, true),
        Some(Midi::Release {
            at: None,
            held: Held::NONE
        })
    );
    assert_eq!(to_midi(&released, over, false), None);
    let ctrl = Held { ctrl: true, ..Held::NONE };
    let wheel = PointerInput::Wheel {
        at: Some(target("10,450")),
        lines: 1.0,
        across: 0.0,
        held: ctrl,
    };
    assert!(
        matches!(to_midi(&wheel, over, false), Some(Midi::Wheel { held, .. }) if held == ctrl),
        "the keys held go with it: the mouse map's"
    );
}

const KEYS: TrackId = TrackId(1);

/// A window on the MIDI screenset, the editor open on item 10: one C4 a
/// quarter note long at its start.
fn midi_window() -> (Room, Window, std::rc::Rc<std::cell::RefCell<crate::studio::Studio>>) {
    let engine = engine();
    let mut content = MidiItem::new();
    content.notes.insert(NoteId(1), Note::new(0, 960, 60, 100));
    let song = ProjectState::from_parts([Track::new(KEYS, "Keys")], [content.item(item::ItemId(10), KEYS, 0.0, 4.0)]);
    engine.project.execute_all(song.building_actions()).expect("the song builds");
    let mut room = Room::new(engine, 0);
    let cody = room.join(1, "Cody");
    room.pump();
    run(
        &cody,
        timeline::TimelineAction::SelectItems {
            items: vec![item::ItemId(10)],
            how: timeline::Pick::Only,
        },
    )
    .expect("a selection");
    let mut window = Window::open_on(cody.clone(), None, "MIDI");
    window.settle();
    (room, window, cody)
}

/// One `session point` step, as the control socket takes it: on the
/// window, traced as the agent's pointer, the window drawn after.
fn point(window: &mut Window, input: PointerInput) -> serde_json::Value {
    let pointed = window.does(|screen| screen.from(crate::studio::Source::AgentPointer, || crate::control::point_in(screen, input)));
    window.settle();
    pointed.unwrap_or_else(|why| panic!("the editor took it: {why}"))
}

fn notes(studio: &std::rc::Rc<std::cell::RefCell<crate::studio::Studio>>) -> Vec<Note> {
    let item = studio.borrow().project().items.get(item::ItemId(10)).cloned().expect("the item");
    MidiItem::of(&item).expect("MIDI").notes.into_values().collect()
}

fn committed(pointed: &serde_json::Value) -> Vec<String> {
    pointed["committed"]
        .as_array()
        .expect("a list")
        .iter()
        .map(|name| name.as_str().expect("a name").to_owned())
        .collect()
}

#[test]
fn session_point_draws_a_note_in_the_editor_and_moves_one() {
    let (_room, mut window, cody) = midi_window();

    // Alt-drag on the empty roll: the mouse map's `midi.draw_note`.
    let alt = Held { alt: true, ..Held::NONE };
    let pressed = point(&mut window, press("midi.empty[pitch=64,t=1]", alt));
    assert_eq!(
        (pressed["on"].as_str(), pressed["dragging"].as_bool()),
        (Some("midi"), Some(true)),
        "{pressed}"
    );
    point(
        &mut window,
        PointerInput::Move {
            to: target("midi.empty[pitch=64,t=2]"),
            held: alt,
        },
    );
    let drawn = point(&mut window, PointerInput::Release { at: None, held: alt });
    assert!(
        committed(&drawn).iter().any(|name| name.starts_with("midi_item.")),
        "the note's action: {drawn}"
    );
    let e4: Vec<(i64, i64)> = notes(&cody)
        .iter()
        .filter(|note| note.pitch == 64)
        .map(|note| (note.start, note.length))
        .collect();
    assert_eq!(e4, [(960, 960)], "an E4 from beat 2 to beat 3");

    // The C4 dragged up two rows: a move, committed when it's let go.
    let held = point(&mut window, press("midi.note[pitch=60]", Held::NONE));
    assert!(
        committed(&held).iter().all(|name| !name.starts_with("midi_item.")),
        "nothing moved yet: {held}"
    );
    point(
        &mut window,
        PointerInput::Move {
            to: target("midi.empty[pitch=62,t=0.5]"),
            held: Held::NONE,
        },
    );
    let moved = point(
        &mut window,
        PointerInput::Release {
            at: None,
            held: Held::NONE,
        },
    );
    assert!(
        committed(&moved).iter().any(|name| name.starts_with("midi_item.")),
        "the move's action: {moved}"
    );
    let pitches: Vec<(u8, i64)> = notes(&cody).iter().map(|note| (note.pitch, note.start)).collect();
    assert!(
        pitches.contains(&(62, 0)) && !pitches.iter().any(|(pitch, _)| *pitch == 60),
        "the C4 is a D4 now: {pitches:?}"
    );
}

#[test]
fn a_midi_target_the_editor_doesnt_draw_is_refused() {
    let (_room, mut window, cody) = midi_window();
    let refused = window.does(|screen| crate::control::point_in(screen, press("midi.note[pitch=72]", Held::NONE)));
    assert!(
        refused.as_ref().is_err_and(|why| why.contains("no note")),
        "no C5 drawn: {refused:?}"
    );
    // The Edit screenset: the arrangement over the mixer, no MIDI editor.
    let mut edit = Window::open_on(cody, None, "Edit");
    edit.settle();
    let refused = edit.does(|screen| crate::control::point_in(screen, press("midi.note[pitch=60]", Held::NONE)));
    assert!(refused.as_ref().is_err_and(|why| why.contains("no MIDI editor")), "{refused:?}");
}
