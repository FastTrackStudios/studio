//! The note editor in the window: a voice's notes found, dragged, undone and
//! typed, over the engine.

use super::common;

use audio_item::AudioItem;
use common::{Room, Window, engine};
use dioxus::prelude::{ReadableExt as _, WritableExt as _};
use item::{Item, ItemId};
use project::{Project, ProjectState};
use timeline_view_model::tools::Opens;
use tool::{Button, Held, Point};
use tool_host::host::Raw;
use track::{Track, TrackId};
use tuning_editor::TuningKey;
use vocal_tuning::{Note, NoteEdit, NoteId, Tuning};

const LEAD: ItemId = ItemId(20);

/// A lead with an A3 and a B3 on it, both sharp, the B3 late; a kick beside it.
fn room() -> Room {
    let engine = engine();
    let note = |id, start, sung| Note {
        id: NoteId(id),
        start,
        end: start + 1.0,
        sung,
        confidence: 0.9,
        edit: NoteEdit::NONE,
    };
    let tuning = Tuning {
        notes: vec![note(1, 1.0, 57.2), note(2, 3.1, 59.3)],
        bypass: false,
    };
    let audio = AudioItem::new("Media/lead.wav").to_data();
    let song = ProjectState::from_parts(
        [Track::new(TrackId(2), "Lead"), Track::new(TrackId(3), "Double")],
        [
            Item {
                data: tuning.write_into(&audio),
                ..Item::new(LEAD, TrackId(2), audio_item::KIND, 0.0, 8.0)
            },
            Item {
                data: audio,
                ..Item::new(ItemId(30), TrackId(3), audio_item::KIND, 0.0, 8.0)
            },
        ],
    );
    engine.project.execute_all(song.building_actions()).expect("the song builds");
    Room::new(engine, 0)
}

fn opened(room: &mut Room, item: ItemId) -> Window {
    let cody = room.join(1, "Cody");
    room.pump();
    let mut window = Window::open_on(cody, None, "MIDI");
    window.does(|screen| screen.open_editor(Opens::Item(item)));
    window.settle();
    window.does(|screen| {
        let mut shown = screen.tuning_shown;
        shown.with_mut(|shown| shown.open = true);
    });
    window.settle();
    assert!(
        window.does(|screen| screen.tuning_remote.sized((1000.0, 500.0))),
        "the note editor's shown"
    );
    window.settle();
    window
}

fn notes(window: &mut Window) -> Vec<Note> {
    window.does(|screen| {
        Tuning::from_data(&screen.project.peek().items.get(LEAD).expect("the lead").data)
            .expect("its notes")
            .notes
    })
}

/// The middle of a note as it's drawn.
fn middle(window: &mut Window, note: u32) -> Point {
    let drawn = window.does(|screen| screen.tuning_remote.geometry()).expect("drawn");
    let rect = drawn
        .of_kind("tuned-note")
        .find(|drawn| drawn.id.ends_with(&format!(":{note}")))
        .expect("the note's drawn")
        .rect;
    Point {
        x: rect.x + rect.w / 2.0,
        y: rect.y + rect.h / 2.0,
    }
}

fn feed(window: &mut Window, raw: Raw) {
    window.does(|screen| screen.tuning_remote.feed(&raw));
    window.settle();
}

fn key(window: &mut Window, keys: &str) {
    let chord = key_bindings::Keys::parse(keys).expect("keys").0.remove(0);
    assert!(
        window.does(|screen| {
            screen.key_in(key_bindings::Context::Custom(tuning_editor_view::CONTEXT.to_owned()));
            screen.key(chord, false, false)
        }),
        "{keys} is bound"
    );
    window.settle();
}

#[test]
fn a_note_dragged_is_one_step_and_undone_as_one() {
    let mut room = room();
    let mut window = opened(&mut room, LEAD);
    assert!(window.html().contains(r#"data-tuning-editor="Lead""#));
    let (at, held) = (middle(&mut window, 1), Held::NONE);
    let up = middle(&mut window, 2).y - at.y;
    feed(
        &mut window,
        Raw::Down {
            at,
            held,
            button: Button::Left,
            clicks: 1,
        },
    );
    for part in [0.2, 0.6, 1.0] {
        feed(
            &mut window,
            Raw::Move {
                at: Point {
                    x: at.x,
                    y: at.y + up * part,
                },
                held,
            },
        );
        assert_eq!(notes(&mut window)[0].edit, NoteEdit::NONE, "held: nothing's written");
    }
    assert!(window.html().contains(r#"data-said="B3""#), "it says where it's gone");
    feed(
        &mut window,
        Raw::Up {
            at: Point { x: at.x, y: at.y + up },
            held,
        },
    );
    assert!((notes(&mut window)[0].pitch() - 59.0).abs() < 1e-9, "on the scale's note");

    window.does(|screen| screen.run_command(key_bindings::Command::Undo));
    window.settle();
    assert_eq!(notes(&mut window)[0].edit, NoteEdit::NONE, "one step back");
}

#[test]
fn its_keys_pick_snap_split_and_put_back() {
    let mut room = room();
    let mut window = opened(&mut room, LEAD);
    key(&mut window, "<right>");
    assert!(
        !window.html().contains(r#"aria-label="Pitch" aria-valuetext="""#),
        "a picked note's pitch is shown"
    );
    key(&mut window, "<up>");
    assert!((notes(&mut window)[0].pitch() - 59.0).abs() < 1e-9);
    key(&mut window, "<backspace>");
    assert_eq!(notes(&mut window)[0].edit, NoteEdit::NONE);
    key(&mut window, "<escape>");
    assert!(window.html().contains(r#"data-value="Pitch""#), "its place stays, with none picked");
    key(&mut window, "s");
    assert!(
        notes(&mut window)
            .iter()
            .all(|note| (note.pitch() - note.pitch().round()).abs() < (note.sung - note.sung.round()).abs()),
        "both nearer"
    );
    key(&mut window, "b");
    assert!(
        window.does(|screen| Tuning::from_data(&screen.project.peek().items.get(LEAD).unwrap().data)
            .unwrap()
            .bypass),
        "as recorded"
    );
    key(&mut window, "2");
    assert_eq!(
        window.does(|screen| screen.tuning_shown.peek().tool),
        tuning_editor::TuningTool::Vibrato
    );
}

#[test]
fn its_q_moves_the_notes_to_the_grid_in_one_step() {
    let mut room = room();
    let mut window = opened(&mut room, LEAD);
    // At 120 a sixteenth is 0.125 s: the A3 is on a line, the B3 isn't.
    let off = |note: &Note| (note.plays().0 * 8.0 - (note.plays().0 * 8.0).round()).abs() / 8.0;
    assert!(off(&notes(&mut window)[1]) > 0.01);
    key(&mut window, "q");
    let moved = notes(&mut window);
    assert_eq!(moved[0].edit, NoteEdit::NONE, "on its line already");
    assert!(off(&moved[1]) < 1e-3, "{:?}", moved[1]);
    let (start, end) = moved[1].plays();
    assert!((end - start - 1.0).abs() < 1e-3, "as long as it was");
    window.does(|screen| screen.run_command(key_bindings::Command::Undo));
    window.settle();
    assert_eq!(notes(&mut window)[1].edit, NoteEdit::NONE, "one step back");
}

#[test]
fn a_take_not_heard_yet_offers_to_find_its_notes() {
    let mut room = room();
    let mut window = opened(&mut room, ItemId(30));
    assert!(window.html().contains("Find the notes"));
    assert!(
        window.does(|screen| screen.tuning_remote.key(TuningKey::Snap)),
        "a key does nothing, and nothing breaks"
    );
    window.does(|screen| {
        let mut shown = screen.tuning_shown;
        shown.with_mut(|shown| shown.open = false);
    });
    window.settle();
    assert!(window.html().contains(r#"data-audio-editor="Double""#), "back to the audio");
}
