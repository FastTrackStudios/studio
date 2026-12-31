//! The editor with no window: each gesture's action, each refusal, what's
//! drawn, and the invariants of snapping and of the camera.

use std::collections::BTreeSet;

use item::{Item, ItemId};
use midi_editor::{MidiLane, ShownLane};
use midi_item::{
    Body, CurveShape, Event, EventId, Lane, Message, MidiItem, MidiItemAction, MidiItemError, NewEvent, NewNote, Note, NoteId,
};
use proptest::prelude::*;
use spelling::Spelling;
use tempo_map::{TempoMap, TempoPoint, TimeSignature};
use timebase::{Ruler, Timebase};
use track::TrackId;

use super::camera::Camera;
use super::gesture::{self, At, Done, Edge, Editing, Grab, Hit, Key, Mods, Snap, Spell};
use super::layout::{BAR_H, KEYS_W, Layout, RULER_H, Spot, VELOCITY_H};
use super::measure::Measure;
use super::mouse::MidiBindings;
use super::pointer::Selected;
use super::{grid, lane_draw, lanes, roll};

const ITEM: ItemId = ItemId(7);
const BAR: i64 = 3840;

fn n(id: u64) -> NoteId {
    NoteId(id)
}

/// C E G on beat 1 of bar 1 (a bar long), D one beat into bar 2, and a CC 1
/// ramp; the key is Eb major (three flats).
fn content() -> MidiItem {
    let mut content = MidiItem::new();
    for (id, pitch) in [(1, 60u8), (2, 64), (3, 67)] {
        content.notes.insert(n(id), Note::new(0, BAR, pitch, 90));
    }
    content.notes.insert(n(4), Note::new(BAR + 960, 960, 62, 64));
    for (id, at, value) in [(1u64, 0i64, 10u8), (2, 1920, 90)] {
        let body = Body::Channel {
            channel: 0,
            message: Message::Controller { controller: 1, value },
            shape: CurveShape::Square,
        };
        content.events.insert(EventId(id), Event { at, body });
    }
    content.events.insert(
        EventId(3),
        Event {
            at: 0,
            body: Body::Key { sharps: -3, minor: false },
        },
    );
    content
}

fn none() -> BTreeSet<NoteId> {
    BTreeSet::new()
}

fn some(ids: &[u64]) -> BTreeSet<NoteId> {
    ids.iter().map(|id| n(*id)).collect()
}

/// The factory's mouse map, for every gesture a test makes.
fn factory() -> &'static MidiBindings {
    // layout:allow(static) the factory's mouse map, made once and only read, so every test's `Editing` can borrow it
    static FACTORY: std::sync::LazyLock<MidiBindings> = std::sync::LazyLock::new(MidiBindings::default);
    &FACTORY
}

/// What the editor shows as it opens: a sixteenth grid, snapping.
fn shown() -> &'static midi_editor::MidiView {
    // layout:allow(static) the view an editor opens with, made once and only read, so every test's `Editing` can borrow it
    static SHOWN: std::sync::LazyLock<midi_editor::MidiView> = std::sync::LazyLock::new(midi_editor::MidiView::default);
    &SHOWN
}

fn ed<'a>(content: &'a MidiItem, selection: &'a BTreeSet<NoteId>) -> Editing<'a> {
    Editing {
        item: ITEM,
        content,
        rows: None,
        selection,
        points: const { &BTreeSet::new() },
        lanes: &[],
        view: shown(),
        ids: 0,
        index: None,
        mouse: factory(),
        measure: None,
    }
}

fn at(ticks: i64, pitch: u8) -> At {
    At { ticks, pitch }
}

const PLAIN: Mods = Mods {
    shift: false,
    ctrl: false,
    alt: false,
};
const SHIFT: Mods = Mods {
    shift: true,
    ctrl: false,
    alt: false,
};
const CTRL: Mods = Mods {
    shift: false,
    ctrl: true,
    alt: false,
};
const ALT: Mods = Mods {
    shift: false,
    ctrl: false,
    alt: true,
};

/// Press, move to `to`, let go: the whole gesture.
fn gesture(ed: &Editing<'_>, hit: Hit, from: At, to: At, mods: Mods) -> Done {
    let (grab, snap) = gesture::press(ed, hit, from, mods).expect("grabs");
    gesture::release(ed, &grab, to, 0.0, snap)
}

/// What the contract makes of an action: the content after, or why not.
fn applied(content: &MidiItem, done: &Done) -> Result<MidiItem, MidiItemError> {
    content.apply(done.action.as_ref().expect("an action"))
}

// ── drawing a note ──────────────────────────────────────────────────────

#[test]
fn alt_drag_on_empty_roll_draws_a_note_as_long_as_the_drag_on_the_grid() {
    let c = content();
    let done = gesture(&ed(&c, &none()), Hit::Empty, at(250, 72), at(1210, 72), ALT);
    let note = Note::new(240, 960, 72, gesture::VELOCITY);
    assert_eq!(
        done.action,
        Some(MidiItemAction::AddNotes {
            id: ITEM,
            notes: vec![NewNote { id: n(5), note }]
        })
    );
    assert_eq!(done.selection, Some(some(&[5])), "the new note is selected");
}

#[test]
fn a_drawn_note_is_at_least_a_grid_cell_and_shift_draws_off_the_grid() {
    let c = content();
    let done = gesture(&ed(&c, &none()), Hit::Empty, at(250, 72), at(250, 72), ALT);
    let Some(MidiItemAction::AddNotes { notes, .. }) = done.action else {
        panic!("adds")
    };
    assert_eq!((notes[0].note.start, notes[0].note.length), (240, 240), "a click draws one cell");
    let free = Mods {
        shift: true,
        alt: true,
        ctrl: false,
    };
    let done = gesture(&ed(&c, &none()), Hit::Empty, at(250, 72), at(700, 72), free);
    let Some(MidiItemAction::AddNotes { notes, .. }) = done.action else {
        panic!("adds")
    };
    assert_eq!((notes[0].note.start, notes[0].note.length), (250, 450));
}

#[test]
fn a_double_click_on_empty_roll_inserts_a_cell_long_note_and_on_a_note_erases_it() {
    let c = content();
    let done = gesture::double_click(&ed(&c, &none()), Hit::Empty, at(1000, 70), PLAIN);
    let Some(MidiItemAction::AddNotes { notes, .. }) = &done.action else {
        panic!("adds")
    };
    assert_eq!((notes[0].note.start, notes[0].note.length, notes[0].note.pitch), (960, 240, 70));
    let done = gesture::double_click(&ed(&c, &some(&[2])), Hit::Body(n(2)), at(1000, 64), PLAIN);
    assert_eq!(
        done.action,
        Some(MidiItemAction::RemoveNotes {
            id: ITEM,
            notes: vec![n(2)].into()
        })
    );
    assert!(!applied(&c, &done).expect("taken").notes.contains_key(&n(2)));
}

#[test]
fn new_ids_count_up_in_each_persons_own_span() {
    let c = content();
    assert_eq!(gesture::fresh_notes(&c, 0), n(5));
    assert_eq!(
        gesture::fresh_notes(&c, 3 * gesture::ID_SPAN),
        n(3 * gesture::ID_SPAN + 1),
        "another person never picks 5"
    );
    assert_eq!(gesture::fresh_event(&c, 0), EventId(4));
}

// ── selecting ───────────────────────────────────────────────────────────

#[test]
fn a_click_on_a_note_selects_it_only() {
    let c = content();
    let done = gesture(&ed(&c, &some(&[1, 2])), Hit::Body(n(4)), at(5000, 62), at(5000, 62), PLAIN);
    assert_eq!(
        done,
        Done {
            action: None,
            selection: Some(some(&[4])),
            ..Done::default()
        }
    );
}

#[test]
fn a_click_on_a_selected_note_selects_it_only_too() {
    let c = content();
    let done = gesture(&ed(&c, &some(&[1, 2])), Hit::Body(n(1)), at(100, 60), at(100, 60), PLAIN);
    assert_eq!(done.selection, Some(some(&[1])));
}

#[test]
fn ctrl_click_toggles_a_note_and_shift_click_adds_it() {
    let c = content();
    let sel = some(&[1, 2]);
    assert_eq!(
        gesture(&ed(&c, &sel), Hit::Body(n(2)), at(100, 64), at(100, 64), CTRL).selection,
        Some(some(&[1]))
    );
    assert_eq!(
        gesture(&ed(&c, &sel), Hit::Body(n(4)), at(5000, 62), at(5000, 62), CTRL).selection,
        Some(some(&[1, 2, 4]))
    );
    assert_eq!(
        gesture(&ed(&c, &sel), Hit::Body(n(4)), at(5000, 62), at(5000, 62), SHIFT).selection,
        Some(some(&[1, 2, 4]))
    );
}

#[test]
fn a_marquee_selects_the_notes_it_touches_and_shift_adds_them() {
    let c = content();
    // Over E and G in bar 1, from the middle of the bar.
    let done = gesture(&ed(&c, &some(&[4])), Hit::Empty, at(1000, 63), at(2000, 68), PLAIN);
    assert_eq!(
        done,
        Done {
            action: None,
            selection: Some(some(&[2, 3])),
            ..Done::default()
        }
    );
    let added = gesture(&ed(&c, &some(&[4])), Hit::Empty, at(1000, 63), at(2000, 68), SHIFT);
    assert_eq!(added.selection, Some(some(&[2, 3, 4])));
}

#[test]
fn a_click_on_empty_roll_selects_nothing() {
    let c = content();
    assert_eq!(
        gesture(&ed(&c, &some(&[1])), Hit::Empty, at(9000, 90), at(9000, 90), PLAIN),
        Done {
            action: None,
            selection: Some(none()),
            ..Done::default()
        }
    );
}

#[test]
fn a_click_on_a_key_selects_its_row_and_a_drag_every_row_between() {
    let c = content();
    let four = some(&[4]);
    let let_go = |mods, pitch| {
        let grab = gesture::press_key(&ed(&c, &four), 64, mods).expect("a key is a place");
        gesture::release(&ed(&c, &four), &grab, at(0, pitch), 0.0, Snap::Grid).selection
    };
    assert_eq!(let_go(PLAIN, 64), Some(some(&[2])));
    assert_eq!(let_go(SHIFT, 64), Some(some(&[2, 4])));
    assert_eq!(let_go(PLAIN, 67), Some(some(&[2, 3])), "up to the row it's let go on");
}

#[test]
fn ctrl_a_selects_every_note_and_escape_none() {
    let c = content();
    assert_eq!(gesture::key(&ed(&c, &none()), Key::SelectAll).selection, Some(some(&[1, 2, 3, 4])));
    assert_eq!(gesture::key(&ed(&c, &some(&[1])), Key::SelectNone).selection, Some(none()));
}

// ── moving and copying ──────────────────────────────────────────────────

#[test]
fn a_dragged_note_moves_in_time_and_pitch_on_the_grid() {
    let c = content();
    // D (bar 2, beat 2) grabbed and dragged 1,000 ticks later, up two.
    let done = gesture(&ed(&c, &none()), Hit::Body(n(4)), at(4900, 62), at(5900, 64), PLAIN);
    assert_eq!(
        done.action,
        Some(MidiItemAction::MoveNotes {
            id: ITEM,
            notes: vec![n(4)].into(),
            ticks: 960,
            semitones: 2
        }),
        "the start lands on the grid"
    );
    let after = applied(&c, &done).expect("taken");
    assert_eq!((after.notes[&n(4)].start, after.notes[&n(4)].pitch), (BAR + 1920, 64));
}

#[test]
fn shift_drags_off_the_grid() {
    let c = content();
    let done = gesture(&ed(&c, &none()), Hit::Body(n(4)), at(4900, 62), at(5900, 62), SHIFT);
    assert_eq!(
        done.action,
        Some(MidiItemAction::MoveNotes {
            id: ITEM,
            notes: vec![n(4)].into(),
            ticks: 1000,
            semitones: 0
        })
    );
}

#[test]
fn a_selected_note_dragged_moves_the_whole_selection() {
    let c = content();
    let done = gesture(&ed(&c, &some(&[1, 2, 3])), Hit::Body(n(2)), at(100, 64), at(100 + BAR, 65), PLAIN);
    assert_eq!(
        done.action,
        Some(MidiItemAction::MoveNotes {
            id: ITEM,
            notes: vec![n(1), n(2), n(3)].into(),
            ticks: BAR,
            semitones: 1
        })
    );
}

#[test]
fn a_drag_is_never_refused_it_stops_at_the_start_and_the_keyboards_ends() {
    let c = content();
    let before = gesture(&ed(&c, &none()), Hit::Body(n(4)), at(4900, 62), at(-9000, 62), PLAIN);
    assert_eq!(
        before.action,
        Some(MidiItemAction::MoveNotes {
            id: ITEM,
            notes: vec![n(4)].into(),
            ticks: -(BAR + 960),
            semitones: 0
        })
    );
    let up = gesture(&ed(&c, &some(&[1, 2, 3])), Hit::Body(n(3)), at(100, 67), at(100, 127), PLAIN);
    assert_eq!(
        up.action,
        Some(MidiItemAction::MoveNotes {
            id: ITEM,
            notes: vec![n(1), n(2), n(3)].into(),
            ticks: 0,
            semitones: 60
        }),
        "G stops at 127"
    );
    assert!(applied(&c, &up).is_ok());
}

#[test]
fn alt_drag_copies_and_selects_the_copies() {
    let c = content();
    let done = gesture(&ed(&c, &some(&[1, 2, 3])), Hit::Body(n(1)), at(100, 60), at(100 + BAR, 60), ALT);
    assert_eq!(
        done.action,
        Some(MidiItemAction::CopyNotes {
            id: ITEM,
            notes: vec![n(1), n(2), n(3)].into(),
            ticks: BAR,
            semitones: 0,
            first: n(5)
        })
    );
    assert_eq!(done.selection, Some(some(&[5, 6, 7])));
    let after = applied(&c, &done).expect("taken");
    assert_eq!(after.notes.len(), 7);
    assert_eq!(after.notes[&n(6)], Note::new(BAR, BAR, 64, 90));
}

#[test]
fn ctrl_drag_copies_too() {
    let c = content();
    let done = gesture(&ed(&c, &none()), Hit::Body(n(4)), at(4900, 62), at(4900, 74), CTRL);
    assert!(matches!(done.action, Some(MidiItemAction::CopyNotes { semitones: 12, .. })));
}

#[test]
fn ctrl_d_duplicates_the_selection_right_after_itself() {
    let c = content();
    let done = gesture::key(&ed(&c, &some(&[1, 2, 3])), Key::Duplicate);
    assert_eq!(
        done.action,
        Some(MidiItemAction::CopyNotes {
            id: ITEM,
            notes: vec![n(1), n(2), n(3)].into(),
            ticks: BAR,
            semitones: 0,
            first: n(5)
        })
    );
}

#[test]
fn arrows_nudge_by_a_cell_and_transpose_by_a_semitone_or_an_octave() {
    let c = content();
    let sel = some(&[4]);
    assert_eq!(
        gesture::key(&ed(&c, &sel), Key::Nudge(1)).action,
        Some(MidiItemAction::MoveNotes {
            id: ITEM,
            notes: vec![n(4)].into(),
            ticks: 240,
            semitones: 0
        })
    );
    assert_eq!(
        gesture::key(&ed(&c, &sel), Key::Nudge(-1)).action,
        Some(MidiItemAction::MoveNotes {
            id: ITEM,
            notes: vec![n(4)].into(),
            ticks: -240,
            semitones: 0
        })
    );
    assert_eq!(
        gesture::key(&ed(&c, &sel), Key::Transpose(1)).action,
        Some(MidiItemAction::TransposeNotes {
            id: ITEM,
            notes: vec![n(4)].into(),
            semitones: 1
        })
    );
    assert_eq!(
        gesture::key(&ed(&c, &sel), Key::Transpose(-12)).action,
        Some(MidiItemAction::TransposeNotes {
            id: ITEM,
            notes: vec![n(4)].into(),
            semitones: -12
        })
    );
    assert_eq!(
        gesture::key(&ed(&c, &some(&[1])), Key::Nudge(-1)),
        Done::default(),
        "at the start already: nothing"
    );
}

#[test]
fn a_transposition_past_the_keyboard_is_sent_and_refused() {
    let mut c = content();
    c.notes.insert(n(9), Note::new(0, 960, 127, 100));
    let done = gesture::key(&ed(&c, &some(&[9])), Key::Transpose(1));
    assert_eq!(applied(&c, &done), Err(MidiItemError::PitchOutOfRange));
}

// ── resizing ────────────────────────────────────────────────────────────

#[test]
fn a_notes_end_dragged_resizes_it_on_the_grid() {
    let c = content();
    let done = gesture(&ed(&c, &none()), Hit::Edge(n(4), Edge::End), at(5760, 62), at(6300, 62), PLAIN);
    assert_eq!(
        done.action,
        Some(MidiItemAction::ResizeNote {
            id: ITEM,
            note: n(4),
            start: BAR + 960,
            length: 1440
        })
    );
    assert_eq!(done.selection, Some(some(&[4])), "the resized note is selected");
}

#[test]
fn a_notes_start_dragged_moves_its_start_and_keeps_its_end() {
    let c = content();
    let done = gesture(
        &ed(&c, &some(&[4])),
        Hit::Edge(n(4), Edge::Start),
        at(4800, 62),
        at(4330, 62),
        PLAIN,
    );
    assert_eq!(
        done,
        Done {
            action: Some(MidiItemAction::ResizeNote {
                id: ITEM,
                note: n(4),
                start: 4320,
                length: 1440
            }),
            selection: None,
            ..Done::default()
        }
    );
}

#[test]
fn an_edge_never_passes_the_other_nor_the_content_start() {
    let c = content();
    let end = gesture(&ed(&c, &none()), Hit::Edge(n(4), Edge::End), at(5760, 62), at(0, 62), PLAIN);
    assert_eq!(
        end.action,
        Some(MidiItemAction::ResizeNote {
            id: ITEM,
            note: n(4),
            start: BAR + 960,
            length: 1
        })
    );
    let start = gesture(&ed(&c, &none()), Hit::Edge(n(1), Edge::Start), at(0, 60), at(-500, 60), PLAIN);
    assert_eq!(start.action, None, "already at the start");
}

// ── removing, quantizing, muting ────────────────────────────────────────

#[test]
fn delete_removes_the_selection_and_with_none_does_nothing() {
    let c = content();
    let done = gesture::key(&ed(&c, &some(&[2, 3])), Key::Delete);
    assert_eq!(
        done,
        Done {
            action: Some(MidiItemAction::RemoveNotes {
                id: ITEM,
                notes: vec![n(2), n(3)].into()
            }),
            selection: Some(none()),
            ..Done::default()
        }
    );
    assert_eq!(gesture::key(&ed(&c, &none()), Key::Delete), Done::default());
}

#[test]
fn q_quantizes_the_selection_to_the_grid() {
    let mut c = content();
    c.notes.insert(n(9), Note::new(250, 100, 72, 100));
    let done = gesture::key(&ed(&c, &some(&[9])), Key::Quantize);
    assert_eq!(
        done.action,
        Some(MidiItemAction::Quantize {
            id: ITEM,
            notes: vec![n(9)].into(),
            grid: 240,
            offset: 0,
            strength: 1.0,
            ends: false
        })
    );
    assert_eq!(applied(&c, &done).expect("taken").notes[&n(9)].start, 240);
}

#[test]
fn m_mutes_and_again_unmutes() {
    let c = content();
    let done = gesture::key(&ed(&c, &some(&[4])), Key::ToggleMute);
    let muted = applied(&c, &done).expect("taken");
    assert!(muted.notes[&n(4)].muted);
    assert_eq!(
        gesture::key(&ed(&muted, &some(&[4])), Key::ToggleMute).action,
        Some(MidiItemAction::SetNotesMuted {
            id: ITEM,
            notes: vec![n(4)].into(),
            muted: false
        })
    );
}

// ── velocity ────────────────────────────────────────────────────────────

#[test]
fn a_stem_dragged_sets_that_notes_velocity() {
    let c = content();
    let grab = lanes::press_stem(&c, n(4), &none()).expect("a note");
    let done = gesture::release(&ed(&c, &none()), &grab, at(0, 0), 110.0, Snap::Grid);
    assert_eq!(
        done.action,
        Some(MidiItemAction::SetVelocity {
            id: ITEM,
            notes: vec![n(4)].into(),
            velocity: 110
        })
    );
}

#[test]
fn a_selected_stem_dragged_moves_every_selected_velocity_by_as_much() {
    let c = content();
    let grab = lanes::press_stem(&c, n(1), &some(&[1, 2, 4])).expect("a note");
    let done = gesture::release(&ed(&c, &some(&[1, 2, 4])), &grab, at(0, 0), 100.0, Snap::Grid);
    assert_eq!(
        done.action,
        Some(MidiItemAction::NudgeVelocity {
            id: ITEM,
            notes: vec![n(1), n(2), n(4)].into(),
            by: 10
        })
    );
    let after = applied(&c, &done).expect("taken");
    assert_eq!(after.notes[&n(4)].velocity, 74);
}

#[test]
fn a_stem_let_go_where_it_was_sends_nothing() {
    let c = content();
    let grab = lanes::press_stem(&c, n(4), &none()).expect("a note");
    assert_eq!(
        gesture::release(&ed(&c, &none()), &grab, at(0, 0), 64.0, Snap::Grid),
        Done::default()
    );
}

#[test]
fn the_velocity_lane_reads_its_top_as_127_and_its_bottom_as_1() {
    assert_eq!(lanes::value_at(None, 0.0, 64.0), 127.0);
    assert_eq!(lanes::value_at(None, 64.0, 64.0), 1.0);
    assert_eq!(lanes::value_at(None, 999.0, 64.0), 1.0, "past the bottom: the least");
}

#[test]
fn a_stem_is_found_by_its_notes_start_a_selected_one_first() {
    let c = content();
    let camera = Camera {
        zoom: 96.0,
        row: 10.0,
        left: 0.0,
        top: 80.0,
        lines: 128.0,
        first: 0.0,
    };
    assert_eq!(
        lanes::stem_at(&c, &camera, 2.0, &some(&[3])),
        Some(n(3)),
        "the chord's stems are one; the selected one wins"
    );
    assert_eq!(lanes::stem_at(&c, &camera, 50.0, &none()), None);
}

// ── controller lanes (`model::lane_draw` has its own in `tests::lanes`) ──

/// `what` on `channel`.
const fn on(channel: u8, what: Lane) -> MidiLane {
    MidiLane::Channel { channel, what }
}

/// The lane the item has, as tall as one opens.
const MODULATION: ShownLane = ShownLane {
    lane: on(0, Lane::Controller(1)),
    height: 72.0,
};

#[test]
fn the_lanes_are_each_controller_the_item_has() {
    let c = content();
    assert_eq!(lanes::lanes(&c), [(0, Lane::Controller(1))]);
    assert_eq!(lanes::lanes(&MidiItem::new()), []);
    assert_eq!(lanes::lane_name(MODULATION.lane), "CC 1");
    assert_eq!(lanes::lane_name(on(1, Lane::PitchBend)), "Pitch bend · ch 2");
}

#[test]
fn a_click_on_a_lane_adds_a_point_on_the_grid() {
    let c = content();
    let grab = Grab::NewPoint { shown: MODULATION };
    let done = gesture::release(&ed(&c, &none()), &grab, at(1000, 0), 64.0, Snap::Grid);
    let event = Event {
        at: 960,
        body: Body::Channel {
            channel: 0,
            message: Message::Controller { controller: 1, value: 64 },
            shape: CurveShape::Square,
        },
    };
    assert_eq!(
        done.action,
        Some(MidiItemAction::AddEvents {
            id: ITEM,
            events: vec![NewEvent { id: EventId(4), event }]
        })
    );
}

#[test]
fn a_point_dragged_moves_in_time_and_value() {
    let c = content();
    let camera = Camera {
        zoom: 96.0,
        row: 10.0,
        left: 0.0,
        top: 80.0,
        lines: 128.0,
        first: 0.0,
    };
    let nothing = none();
    let e = ed(&c, &nothing);
    let y = lanes::y_of(Some(MODULATION.lane), 90.0, 72.0);
    let grab = lane_draw::press(&e, MODULATION, &camera, (camera.x_of(1920.0), y), PLAIN).expect("a point");
    let Grab::Points {
        events, at: 1920, value, ..
    } = &grab
    else {
        panic!("the point there: {grab:?}")
    };
    assert_eq!((events, *value), (&BTreeSet::from([EventId(2)]), 90.0));
    let done = gesture::release(&e, &grab, at(2900, 0), 40.0, Snap::Grid);
    let moved = &applied(&c, &done).expect("taken").events[&EventId(2)];
    assert_eq!(moved.at, 2880, "to the grid");
    assert!(
        matches!(
            &moved.body,
            Body::Channel {
                message: Message::Controller { value: 40, .. },
                ..
            }
        ),
        "{moved:?}"
    );
}

#[test]
fn a_press_away_from_every_point_is_a_new_one() {
    let c = content();
    let camera = Camera {
        zoom: 96.0,
        row: 10.0,
        left: 0.0,
        top: 80.0,
        lines: 128.0,
        first: 0.0,
    };
    assert_eq!(
        lane_draw::press(&ed(&c, &none()), MODULATION, &camera, (300.0, 5.0), PLAIN),
        Some(Grab::NewPoint { shown: MODULATION })
    );
}

#[test]
fn a_pitch_bend_lane_runs_from_minus_8192_to_8191() {
    let bend = ShownLane::new(on(0, Lane::PitchBend));
    assert_eq!(lanes::value_at(Some(bend.lane), 0.0, 72.0), 8191.0);
    assert_eq!(lanes::value_at(Some(bend.lane), 72.0, 72.0), -8192.0);
    let grab = Grab::NewPoint { shown: bend };
    let done = gesture::release(&ed(&content(), &none()), &grab, at(0, 0), 8191.0, Snap::Grid);
    assert!(applied(&content(), &done).is_ok());
}

#[test]
fn a_double_click_on_a_point_removes_it() {
    let c = content();
    let action = gesture::remove_point(ITEM, EventId(1));
    assert!(!c.apply(&action).expect("taken").events.contains_key(&EventId(1)));
}

// ── spelling ────────────────────────────────────────────────────────────

fn spelt(text: &str) -> Spelling {
    Spelling::parse(text).expect("a spelling")
}

#[test]
fn notes_and_keys_are_named_by_the_spelling_rule_in_the_items_key() {
    let mut c = content();
    c.notes.insert(n(9), Note::new(0, 960, 61, 100));
    let names = roll::spellings(&c);
    assert_eq!(roll::name(names[&n(9)], 61), "Db4", "in Eb major a C#/Db is a Db");
    assert_eq!(roll::key_name(70, roll::key_at(&c, 0)), "Bb4");
    assert_eq!(roll::key_name(70, None), "Bb4", "C major's raised degrees aside, a flat");
    assert_eq!(roll::key_name(60, None), "C4");
}

#[test]
fn a_spelling_a_person_chose_wins_and_is_kept_for_the_region() {
    let mut c = content();
    c.notes.insert(
        n(9),
        Note {
            spelling: Some(spelt("C#")),
            ..Note::new(0, 960, 61, 100)
        },
    );
    c.notes.insert(n(10), Note::new(960, 960, 73, 100));
    let names = roll::spellings(&c);
    assert_eq!(names[&n(9)], spelt("C#"));
    assert_eq!(names[&n(10)], spelt("C#"), "the region remembers the choice");
}

#[test]
fn an_octave_is_the_letters_so_b_sharp_3_is_middle_c() {
    assert_eq!(roll::name(spelt("B#"), 60), "B#3");
    assert_eq!(roll::name(spelt("Cb"), 59), "Cb4");
}

#[test]
fn sharp_flat_and_n_set_and_clear_the_selections_spelling() {
    let mut c = content();
    c.notes.insert(n(9), Note::new(0, 960, 61, 100));
    let sel = some(&[9]);
    let sharps = applied(&c, &gesture::key(&ed(&c, &sel), Key::Spell(Spell::Sharps))).expect("taken");
    assert_eq!(sharps.notes[&n(9)].spelling, Some(spelt("C#")));
    let flats = applied(&sharps, &gesture::key(&ed(&sharps, &sel), Key::Spell(Spell::Flats))).expect("taken");
    assert_eq!(flats.notes[&n(9)].spelling, Some(spelt("Db")));
    let cleared = gesture::key(&ed(&flats, &sel), Key::Spell(Spell::ByRule));
    assert_eq!(
        cleared.action,
        Some(MidiItemAction::ClearNoteSpelling {
            id: ITEM,
            notes: vec![n(9)].into()
        })
    );
    assert_eq!(applied(&flats, &cleared).expect("taken").notes[&n(9)].spelling, None);
}

#[test]
fn a_key_with_nothing_selected_asks_for_nothing() {
    let c = content();
    for key in [
        Key::Delete,
        Key::Lengthen(1),
        Key::Louder(1),
        Key::Duplicate,
        Key::Quantize,
        Key::ToggleMute,
        Key::Spell(Spell::Sharps),
        Key::Spell(Spell::Flats),
        Key::Spell(Spell::ByRule),
    ] {
        assert_eq!(gesture::key(&ed(&c, &none()), key), Done::default(), "{key:?}");
    }
}

// ── what's drawn ────────────────────────────────────────────────────────

#[test]
fn a_note_is_drawn_where_its_ticks_and_pitch_are() {
    let c = content();
    let camera = Camera {
        zoom: 96.0,
        row: 10.0,
        left: 0.0,
        top: 80.0,
        lines: 128.0,
        first: 0.0,
    };
    let measure = Measure::of(&midi(&c), &TempoMap::default());
    let shown = roll::shown(&c, &roll::spellings(&c), &camera, (2000.0, 400.0), &some(&[4]), |at| {
        measure.bar_at(at as f64).bar
    });
    let d = shown.iter().find(|note| note.id == n(4)).expect("drawn");
    assert_eq!((d.x, d.y, d.w, d.h), (480.0, 170.0, 96.0, 9.0));
    assert_eq!((d.name.as_str(), d.bar, d.selected, d.velocity), ("D4", 2, true, 64));
}

#[test]
fn a_note_off_screen_isnt_drawn() {
    let c = content();
    let camera = Camera {
        zoom: 96.0,
        row: 10.0,
        left: 9000.0,
        top: 80.0,
        lines: 128.0,
        first: 0.0,
    };
    assert!(roll::shown(&c, &roll::spellings(&c), &camera, (200.0, 400.0), &none(), |_| 1).is_empty());
}

#[test]
fn a_hit_is_a_body_an_edge_or_nothing() {
    let c = content();
    let camera = Camera {
        zoom: 96.0,
        row: 10.0,
        left: 0.0,
        top: 80.0,
        lines: 128.0,
        first: 0.0,
    };
    let y = camera.y_of(62) + 5.0;
    assert_eq!(gesture::hit(&c, &camera, 520.0, y), Hit::Body(n(4)));
    assert_eq!(gesture::hit(&c, &camera, 482.0, y), Hit::Edge(n(4), Edge::Start));
    assert_eq!(gesture::hit(&c, &camera, 574.0, y), Hit::Edge(n(4), Edge::End));
    assert_eq!(gesture::hit(&c, &camera, 700.0, y), Hit::Empty);
}

#[test]
fn a_note_s_edges_are_as_wide_as_the_look_says() {
    let c = content();
    let camera = Camera {
        zoom: 96.0,
        row: 10.0,
        left: 0.0,
        top: 80.0,
        lines: 128.0,
        first: 0.0,
    };
    let y = camera.y_of(62) + 5.0;
    // A look whose start is the left 40% of a note, its end the last 10 px.
    let wide = |w: f64, _: f64| (w * 0.4, 10.0);
    assert_eq!(
        gesture::hit_with(&c, &camera, (510.0, y), &wide, &|_| false),
        Hit::Edge(n(4), Edge::Start),
        "inside 40%"
    );
    assert_eq!(gesture::hit(&c, &camera, 510.0, y), Hit::Body(n(4)), "the default's 5 px");
    assert_eq!(
        gesture::hit_with(&c, &camera, (570.0, y), &wide, &|_| false),
        Hit::Edge(n(4), Edge::End)
    );
    // A look with no edge areas: a note is all body.
    assert_eq!(
        gesture::hit_with(&c, &camera, (481.0, y), &|_, _| (0.0, 0.0), &|_| false),
        Hit::Body(n(4))
    );
}

#[test]
fn a_selection_drops_notes_someone_removed() {
    let mut c = content();
    c.notes.remove(&n(2));
    let had = Selected {
        notes: some(&[1, 2]),
        points: BTreeSet::from([EventId(2), EventId(77)]),
        more: std::collections::BTreeMap::new(),
    };
    assert_eq!(
        had.kept(&c),
        Selected {
            notes: some(&[1]),
            points: BTreeSet::from([EventId(2)]),
            more: std::collections::BTreeMap::new(),
        }
    );
}

#[test]
fn a_preview_is_the_contracts_own_result_and_none_when_refused() {
    let (c, nothing) = (content(), none());
    let e = ed(&c, &nothing);
    let (grab, snap) = gesture::press(&e, Hit::Body(n(4)), at(4900, 62), PLAIN).expect("grabs");
    let near = [n(1), n(2)];
    let preview = gesture::preview(&e, &grab, at(5900, 62), 0.0, snap, &near).expect("a change");
    assert_eq!(preview.notes[&n(4)].start, BAR + 1920);
    assert_eq!(
        preview.notes.keys().copied().collect::<Vec<_>>(),
        [n(1), n(2), n(4)],
        "what's near, and what's held"
    );
    assert_eq!(gesture::preview(&e, &grab, at(4900, 62), 0.0, snap, &near), None, "nothing moved");
}

/// A drag in 100,000 notes, ten of them held: what's drawn is what the
/// whole item's edit would show there, spelt and all, and costs the few.
#[test]
fn a_drag_in_100k_notes_reads_what_is_near_and_what_is_held() {
    let notes = (0..100_000u64).map(|k| {
        let pitch = 36 + ((k * 7) % 60) as u8;
        (n(k), Note::new((k / 8) as i64 * 240, 240, pitch, 100))
    });
    let c = MidiItem {
        notes: notes.collect(),
        ..MidiItem::new()
    };
    let held: std::collections::BTreeSet<NoteId> = (50_000..50_010).map(n).collect();
    let e = ed(&c, &held);
    let first = c.notes[&n(50_000)];
    let from = at(first.start + 10, first.pitch);
    let (grab, snap) = gesture::press(&e, Hit::Body(n(50_000)), from, PLAIN).expect("grabs");
    let to = at(first.start + 10 + 960, first.pitch + 1);
    let index = crate::model::index::NoteIndex::of(&c);
    let near = index.within((first.start - 3840, first.start + 3840), (0, 127)).0;
    let preview = gesture::preview(&e, &grab, to, 0.0, snap, &near).expect("a change");
    assert!(preview.notes.len() <= near.len() + held.len(), "{} notes", preview.notes.len());
    let whole = c
        .apply(&gesture::release(&e, &grab, to, 0.0, snap).action.expect("an edit"))
        .expect("taken");
    assert!(preview.notes.iter().all(|(id, note)| whole.notes[id] == *note));
    let (spelt, all) = (roll::spellings(&c), roll::spellings(&whole));
    let written = roll::respelt(&preview, &c, &spelt);
    assert!(written.iter().all(|(id, spelling)| all[id] == *spelling));
}

/// The multi-tool's shape names each note it sets, so it reads those; a
/// transform with any other step may read them all.
#[test]
fn a_shape_reads_what_is_near_and_what_it_sets() {
    let c = content();
    let later = Note {
        start: c.notes[&n(4)].start + 240,
        ..c.notes[&n(4)]
    };
    let shape = |steps| MidiItemAction::Transform {
        id: ITEM,
        target: [n(4)].into(),
        steps,
    };
    let set = MidiItemAction::SetNote {
        id: ITEM,
        note: n(4),
        value: later,
    };
    let drawn = gesture::shown(&c, &shape(vec![set.clone()]), &[n(1)]).expect("taken");
    assert_eq!(drawn.notes.keys().copied().collect::<Vec<_>>(), [n(1), n(4)]);
    assert_eq!(drawn.notes[&n(4)], later);
    let nudge = MidiItemAction::NudgeVelocity {
        id: ITEM,
        notes: [n(4)].into(),
        by: 1,
    };
    let both = shape(vec![set, nudge]);
    assert_eq!(gesture::shown(&c, &both, &[n(1)]), c.apply(&both).ok(), "the whole item");
}

#[test]
fn the_editor_opens_on_the_first_selected_midi_item() {
    let audio = Item::new(ItemId(1), TrackId(1), "audio", 0.0, 1.0);
    let midi = midi(&content());
    let items = [audio, midi];
    assert_eq!(
        super::beside::opened_all(&items, &[ItemId(1), ITEM]).first().map(|item| item.id),
        Some(ITEM)
    );
    assert_eq!(super::beside::opened_all(&items, &[ItemId(1)]).first(), None);
}

// ── the ruler ───────────────────────────────────────────────────────────

fn midi(content: &MidiItem) -> Item {
    content.item(ITEM, TrackId(1), 0.0, 8.0)
}

#[test]
fn the_ruler_counts_the_songs_bars_from_where_the_item_starts() {
    let tempo = TempoMap::constant(120.0, TimeSignature::COMMON);
    // At 2 s (bar 2 at 120 bpm), the item's first tick is bar 2's first beat.
    let item = Item {
        position: 2.0,
        ..midi(&content())
    };
    let measure = Measure::of(&item, &tempo);
    assert_eq!(measure.bar_at(0.0).bar, 2);
    let marks = measure.marks(0.0, 2.0 * BAR as f64);
    assert_eq!(
        marks
            .iter()
            .filter(|mark| mark.beat == 1)
            .map(|mark| (mark.bar, mark.ticks))
            .collect::<Vec<_>>(),
        [(2, 0.0), (3, 3840.0), (4, 7680.0)]
    );
    assert_eq!(marks.len(), 9, "two bars of four beats, and the next bar line");
}

#[test]
fn the_ruler_follows_a_meter_change_in_the_song() {
    let tempo = TempoMap::from_points(
        120.0,
        TimeSignature::COMMON,
        [TempoPoint {
            signature: Some(TimeSignature::new(3, 4)),
            ..TempoPoint::new(2.0, 120.0)
        }],
    );
    let measure = Measure::of(&midi(&content()), &tempo);
    let bars: Vec<f64> = measure
        .marks(0.0, 3.0 * BAR as f64)
        .iter()
        .filter(|mark| mark.beat == 1)
        .map(|mark| mark.ticks)
        .collect();
    assert_eq!(bars, [0.0, 3840.0, 6720.0, 9600.0], "a bar of 4/4, then bars of 3/4");
}

#[test]
fn an_item_on_its_own_ruler_counts_its_own_meter() {
    let tempo = TempoMap::constant(140.0, TimeSignature::COMMON);
    let item = Item {
        position: 3.0,
        ruler: Ruler::from_igntempo(true, 90.0, 3, 4),
        ..midi(&content())
    };
    let measure = Measure::of(&item, &tempo);
    let bars: Vec<(i32, f64)> = measure
        .marks(0.0, 6000.0)
        .iter()
        .filter(|mark| mark.beat == 1)
        .map(|mark| (mark.bar, mark.ticks))
        .collect();
    assert_eq!(bars, [(1, 0.0), (2, 2880.0), (3, 5760.0)]);
}

#[test]
fn a_tick_plays_at_the_seconds_its_ruler_says_and_back() {
    let tempo = TempoMap::constant(120.0, TimeSignature::COMMON);
    let item = Item {
        position: 2.0,
        ..midi(&content())
    };
    let seconds = super::measure::seconds_of(&item, &tempo, Timebase::Beats, 960.0).expect("beats");
    assert!((seconds - 2.5).abs() < 1e-9, "a quarter note in at 120 bpm: {seconds}");
    let ticks = super::measure::ticks_at(&item, &tempo, Timebase::Beats, 2.5).expect("beats");
    assert!((ticks - 960.0).abs() < 1e-6);
}

// ── the layout ──────────────────────────────────────────────────────────

#[test]
fn a_point_is_in_the_part_it_looks_in() {
    let layout = Layout {
        bands: 0.0,
        staff: 0.0,
        ruler: RULER_H,
        velocity: VELOCITY_H,
        keys: KEYS_W,
        width: 800.0,
        height: 500.0,
        lanes: vec![72.0],
        bar: BAR_H,
    };
    assert_eq!(layout.locate(100.0, 100.0), Some(Spot::Roll { x: 44.0, y: 76.0 }));
    assert_eq!(layout.locate(10.0, 100.0), Some(Spot::Keys { y: 76.0 }));
    assert_eq!(layout.locate(100.0, 10.0), Some(Spot::Ruler { x: 44.0 }));
    assert_eq!(layout.locate(100.0, 500.0 - 72.0 - 10.0), Some(Spot::Velocity { x: 44.0, y: 54.0 }));
    assert_eq!(layout.locate(100.0, 490.0), Some(Spot::Lane { lane: 0, x: 44.0, y: 62.0 }));
    assert_eq!(layout.locate(10.0, 490.0), Some(Spot::LaneName { lane: 0 }));
    assert_eq!(layout.locate(100.0, 500.0 - 72.0 + 2.0), Some(Spot::LaneTop { lane: 0 }));
    assert_eq!(layout.locate(10.0, 10.0), Some(Spot::Gutter));
    assert_eq!(layout.locate(900.0, 10.0), None);
    let no_lane = Layout {
        lanes: Vec::new(),
        ..layout
    };
    assert_eq!(no_lane.locate(100.0, 490.0), Some(Spot::Velocity { x: 44.0, y: 54.0 }));
}

#[test]
fn the_camera_fits_the_notes_it_opens_on() {
    let camera = Camera::fitting(0, 8 * BAR, 48, 79, 1000.0, 400.0);
    assert!(
        camera.x_of(8.0 * BAR as f64) <= 1000.0 && camera.x_of(8.0 * BAR as f64) > 900.0,
        "eight bars fill the width"
    );
    assert!(
        camera.y_of(79) >= 0.0 && camera.y_of(48) + camera.row <= 400.0,
        "every pitch on screen"
    );
}

// ── properties ──────────────────────────────────────────────────────────

fn camera() -> impl Strategy<Value = Camera> {
    (4.0..2000.0f64, 4.0..40.0f64, 0.0..1_000_000.0f64, 0.0..128.0f64).prop_map(|(zoom, row, left, top)| Camera {
        zoom,
        row,
        left,
        top,
        lines: 128.0,
        first: 0.0,
    })
}

proptest! {
    #[test]
    fn snapping_lands_on_the_grid_and_never_moves_more_than_half_a_cell(at in -1_000_000i64..1_000_000, cell in 1i64..4000) {
        let snapped = grid::nearest(at, cell);
        prop_assert_eq!(snapped.rem_euclid(cell), 0);
        prop_assert!((snapped - at).abs() * 2 <= cell);
        prop_assert_eq!(grid::nearest(snapped, cell), snapped, "a snapped place stays put");
        let floor = grid::floor(at, cell);
        prop_assert!(floor <= at && at - floor < cell && floor.rem_euclid(cell) == 0);
        prop_assert_eq!(grid::snap(at, cell, false), at);
    }

    #[test]
    fn ticks_and_pixels_map_both_ways(camera in camera(), ticks in 0.0..10_000_000.0f64) {
        let back = camera.ticks_at(camera.x_of(ticks));
        prop_assert!((back - ticks).abs() <= 1e-6 * ticks.max(1.0));
    }

    #[test]
    fn a_pitch_is_found_inside_its_own_row(camera in camera(), pitch in 0u8..128, inside in 0.0..1.0f64) {
        let y = camera.y_of(pitch) + inside * camera.row * 0.999;
        prop_assert_eq!(camera.pitch_at(y), Some(pitch));
    }

    #[test]
    fn zooming_keeps_the_tick_under_the_pointer(camera in camera(), factor in 0.5..2.0f64, x in 0.0..2000.0f64) {
        let before = camera.ticks_at(x);
        let after = camera.zoom_around(factor, x);
        prop_assert!(after.zoom >= super::camera::ZOOM.0 && after.zoom <= super::camera::ZOOM.1);
        if after.left > 0.0 {
            prop_assert!((after.ticks_at(x) - before).abs() <= 1e-6 * before.max(1.0));
        }
    }

    #[test]
    fn a_held_camera_never_shows_past_the_keyboard(camera in camera(), height in 50.0..2000.0f64, dy in -5000.0..5000.0f64) {
        let held = camera.scrolled(0.0, dy, height);
        prop_assert!(held.top <= 128.0);
        prop_assert!(held.top * held.row >= height.min(128.0 * held.row) - 1e-6);
        prop_assert!(held.left >= 0.0);
    }

    #[test]
    fn a_drag_of_any_note_anywhere_is_never_refused(id in 1u64..5, to_ticks in -20_000i64..40_000, to_pitch in 0u8..128, shift in any::<bool>()) {
        let c = content();
        let selection = some(&[1, 2, 3, 4]);
        let e = ed(&c, &selection);
        let note = c.notes[&n(id)];
        let mods = Mods { shift, ..PLAIN };
        let done = gesture(&e, Hit::Body(n(id)), at(note.start, note.pitch), at(to_ticks, to_pitch), mods);
        if let Some(action) = &done.action {
            prop_assert!(c.apply(action).is_ok(), "{action:?}");
        }
    }
}

#[test]
fn ctrl_i_inverts_the_selection() {
    let c = content();
    let selection = BTreeSet::from([n(1)]);
    let done = gesture::key(&ed(&c, &selection), Key::InvertSelection);
    let inverted = done.selection.expect("a selection");
    assert_eq!(inverted.len(), c.notes.len() - 1);
    assert!(!inverted.contains(&n(1)));
    assert_eq!(done.action, None, "selecting is never an edit");
}

#[test]
fn shift_double_click_selects_every_note_on_its_pitch() {
    let mut c = content();
    let pitch = c.notes[&n(1)].pitch;
    c.notes.insert(n(77), midi_item::Note::new(5000, 100, pitch, 90));
    let none = BTreeSet::new();
    let done = gesture::double_click(&ed(&c, &none), Hit::Body(n(1)), at(0, pitch), SHIFT);
    assert_eq!(done.selection, Some(BTreeSet::from([n(1), n(77)])));
    assert_eq!(done.action, None, "not erased");
}
