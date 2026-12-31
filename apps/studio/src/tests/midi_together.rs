//! Two people in one MIDI item (#897): each draws, moves and undoes without
//! losing the other's work, sees what's in the other's hand, and can look
//! where the other looks.

use std::{cell::RefCell, rc::Rc};

use super::common;

use common::{Room, Window, engine, run};
use item::ItemId;
use midi_editor::{Camera, MidiEditorAction, MidiTool};
use midi_editor_view::{Edit, model::gesture::ID_SPAN};
use midi_item::{MidiItem, MidiItemAction, NewNote, Note, NoteId};
use project::{Project, ProjectState};
use session::{PersonId, SessionAction};
use timeline::{Pick, TimelineAction};
use track::{Track, TrackId};

use crate::studio::Studio;

const ITEM: ItemId = ItemId(10);
const KEYS: TrackId = TrackId(1);

type Theirs = Rc<RefCell<Studio>>;

/// Two people with the item of a C4 and an E4 selected.
fn two() -> (Room, Theirs, Theirs) {
    let engine = engine();
    let mut content = MidiItem::new();
    content.notes.insert(NoteId(1), Note::new(0, 960, 60, 100));
    content.notes.insert(NoteId(2), Note::new(960, 960, 64, 100));
    let song = ProjectState::from_parts([Track::new(KEYS, "Keys")], [content.item(ITEM, KEYS, 0.0, 4.0)]);
    engine.project.execute_all(song.building_actions()).expect("the song builds");
    let mut room = Room::new(engine, 0);
    let (cody, ana) = (room.join(1, "Cody"), room.join(2, "Ana"));
    room.pump();
    for who in [&cody, &ana] {
        let select = TimelineAction::SelectItems {
            items: vec![ITEM],
            how: Pick::Only,
        };
        run(who, select).expect("a selection");
    }
    (room, cody, ana)
}

fn windows(room: &Room, cody: &Theirs, ana: &Theirs) -> (Window, Window) {
    (
        Window::open_on(cody.clone(), Some(room.hub.clone()), "MIDI"),
        Window::open_on(ana.clone(), None, "MIDI"),
    )
}

fn notes(who: &Theirs) -> MidiItem {
    MidiItem::of(who.borrow().project().items.get(ITEM).expect("the item")).expect("MIDI")
}

fn moved(note: u64, ticks: i64, semitones: i32) -> MidiItemAction {
    MidiItemAction::MoveNotes {
        id: ITEM,
        notes: vec![NoteId(note)].into(),
        ticks,
        semitones,
    }
}

/// What everyone has is what the engine plays.
fn all_equal(room: &Room, cody: &Theirs, ana: &Theirs) {
    assert_eq!(notes(cody), notes(ana), "the same on both sides");
    assert_eq!(room.engine.project.state(), cody.borrow().project(), "and in what the engine plays");
}

/// What Ana's window says reaches Cody's.
fn seen(room: &mut Room, anas: &mut Window, ana: &Theirs, codys: &mut Window) {
    for _ in 0..3 {
        anas.settle();
        anas.tick();
        room.now_ms += 200.0;
        ana.borrow_mut().send_presence(room.now_ms);
        room.pump();
        common::advance(1_100.0);
        codys.tick();
        codys.settle();
    }
}

#[test]
fn two_people_drawing_at_once_never_share_a_note_id() {
    let (mut room, cody, ana) = two();
    let (mut codys, mut anas) = windows(&room, &cody, &ana);
    let mut drawn = Vec::new();
    for turn in 0..4 {
        // Both before either hears of the other's.
        for (window, who, pitch) in [(&mut codys, &cody, 70), (&mut anas, &ana, 50)] {
            let id = midi_editor_view::model::gesture::fresh_notes(&notes(who), window.does(crate::screen::Screen::midi_ids));
            drawn.push(id);
            let added = MidiItemAction::AddNotes {
                id: ITEM,
                notes: vec![NewNote {
                    id,
                    note: Note::new(turn * 480, 480, pitch, 90),
                }],
            };
            window.does(|screen| screen.run_midi(added)).expect("taken");
        }
        room.pump();
    }
    let different: std::collections::BTreeSet<_> = drawn.iter().copied().collect();
    assert_eq!(different.len(), 8, "no id twice: {drawn:?}");
    assert!(drawn.iter().any(|id| id.0 / ID_SPAN == 1) && drawn.iter().any(|id| id.0 / ID_SPAN == 2));
    assert_eq!(notes(&cody).notes.len(), 10, "every note of both");
    all_equal(&room, &cody, &ana);
}

#[test]
fn two_people_moving_different_notes_both_keep_their_move() {
    let (mut room, cody, ana) = two();
    run(&cody, moved(1, 480, 0)).expect("taken");
    run(&ana, moved(2, 0, 3)).expect("taken");
    room.pump();
    let after = notes(&cody);
    assert_eq!((after.notes[&NoteId(1)].start, after.notes[&NoteId(2)].pitch), (480, 67));
    all_equal(&room, &cody, &ana);
}

/// A note is one field of the item, so the later of two moves at once is
/// the whole note's: never one person's time with the other's pitch.
#[test]
fn two_people_moving_the_same_note_end_equal_on_both_sides() {
    let (mut room, cody, ana) = two();
    run(&cody, moved(1, 480, 0)).expect("taken");
    run(&ana, moved(1, 0, 5)).expect("taken");
    room.pump();
    all_equal(&room, &cody, &ana);
    let note = notes(&cody).notes[&NoteId(1)];
    assert!(
        [(480, 60), (0, 65)].contains(&(note.start, note.pitch)),
        "one of the two moves, whole: {note:?}"
    );
}

#[test]
fn undo_is_per_person() {
    use project::HistoryAction;
    let (mut room, cody, ana) = two();
    run(&cody, moved(1, 480, 0)).expect("taken");
    room.pump();
    run(&ana, moved(2, 0, 3)).expect("taken");
    room.pump();
    run(&cody, HistoryAction::Undo).expect("his own step");
    room.pump();
    let after = notes(&ana);
    assert_eq!(
        (after.notes[&NoteId(1)].start, after.notes[&NoteId(2)].pitch),
        (0, 67),
        "Ana's stays"
    );
    all_equal(&room, &cody, &ana);
}

/// The note in Ana's hand is in Cody's editor before she lets go, with her
/// tool by her name; the song has nothing of it.
#[test]
fn what_someone_is_drawing_is_seen_before_its_let_go() {
    let (mut room, cody, ana) = two();
    let (mut codys, mut anas) = windows(&room, &cody, &ana);
    let draws = Edit::View(MidiEditorAction::SetMidiTool { tool: MidiTool::Draw });
    anas.does(|screen| screen.run_midi_edit(draws)).expect("a tool");
    seen(&mut room, &mut anas, &ana, &mut codys);
    let doing = ana.borrow().presence().in_midi.expect("she's in the editor");
    assert_eq!((doing.item, doing.tool.as_str()), (ITEM, "Draw"));
    assert!(doing.looks.is_some_and(|looks| looks.is_somewhere()), "and what her roll shows");
    assert!(!codys.midi_shows("draft", "person", "Ana"), "nothing in her hand");

    let before = cody.borrow().project();
    let drawing = session::in_midi::InMidi {
        drafts: vec![session::in_midi::Draft {
            start: 1_920,
            length: 480,
            pitch: 67,
        }],
        ..doing
    };
    ana.borrow_mut().is_in_midi(Some(drawing));
    // By the windows' clock, as her own window has sent it so far.
    common::advance(200.0);
    ana.borrow_mut().send_presence(common::now_ms());
    room.pump();
    codys.tick();
    codys.settle();
    assert!(codys.midi_shows("draft", "person", "Ana"));
    assert!(codys.midi_shows("draft", "draft_start", "1920") && codys.midi_shows("draft", "draft_pitch", "67"));
    assert_eq!(cody.borrow().project(), before, "the song is as it was");

    seen(&mut room, &mut anas, &ana, &mut codys);
    assert!(!codys.midi_shows("draft", "person", "Ana"), "let go of");
}

/// Cody follows Ana: his roll shows her bars and rows, until he moves it.
#[test]
fn one_follows_anothers_midi_editor_until_they_move_their_own() {
    let (mut room, cody, ana) = two();
    let (mut codys, mut anas) = windows(&room, &cody, &ana);
    run(&cody, SessionAction::Follow { whom: Some(PersonId(2)) }).expect("they're here");
    let camera = |zoom: f64, left: f64, top: f64| {
        Edit::View(MidiEditorAction::SetMidiCamera {
            camera: Some(Camera {
                item: ITEM,
                zoom,
                row: 12.0,
                left,
                top,
            }),
        })
    };
    anas.does(|screen| screen.run_midi_edit(camera(200.0, 480.0, 80.0))).expect("moved");
    seen(&mut room, &mut anas, &ana, &mut codys);
    let looks = |who: &Theirs| who.borrow().presence().in_midi.and_then(|midi| midi.looks).expect("a roll");
    let near = |a: session::in_midi::Looks, b: session::in_midi::Looks| {
        (a.from - b.from).abs() < 1.0 && (a.to - b.to).abs() < 1.0 && (a.top - b.top).abs() < 0.01
    };
    assert!((looks(&ana).from - 480.0).abs() < 1.0, "she moved: {:?}", looks(&ana));
    codys.tick();
    assert!(near(looks(&cody), looks(&ana)), "{:?} is {:?}", looks(&cody), looks(&ana));

    codys
        .does(|screen| screen.run_midi_edit(camera(100.0, 0.0, 90.0)))
        .expect("his own");
    // At once, not when people are next looked at.
    for _ in 0..4 {
        codys.tick();
        codys.settle();
    }
    assert_eq!(cody.borrow().session().follows(PersonId(1)), None, "he follows no longer");
    assert!(looks(&cody).from.abs() < 1.0, "and looks where he put it: {:?}", looks(&cody));
}
