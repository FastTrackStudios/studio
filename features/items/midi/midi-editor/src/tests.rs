//! Every action and every refusal, with plain values.

use alloc::{string::ToString, vec, vec::Vec};

use item::ItemId;

use midi_item::{MidiItem, MidiItemAction, Note, NoteId};

use crate::panel::{DIALS, MODES, THEN};
use crate::{
    Asks, Camera, Dial, EditCursor, GRID, Inline, LaneDraw, MidiEditorAction as A, MidiEditorError, MidiLane, MidiTool, MidiView, Panel,
    PitchRange, ShownLane, lanes,
};

fn camera(item: u64) -> Camera {
    Camera {
        item: ItemId(item),
        zoom: 80.0,
        row: 12.0,
        left: 0.0,
        top: 96.0,
    }
}

#[test]
fn an_editor_opens_on_a_sixteenth_grid_snapping_on_the_first_lane_fitted() {
    let view = MidiView::default();
    assert_eq!((view.grid, view.snap, view.lane, view.camera), (GRID, true, 0, None));
}

#[test]
fn the_grid_is_set_and_a_grid_under_a_tick_is_refused() {
    let view = MidiView::default();
    assert_eq!(view.apply(&A::SetMidiGrid { ticks: 480 }).map(|v| v.grid), Ok(480));
    assert_eq!(view.apply(&A::SetMidiGrid { ticks: 0 }), Err(MidiEditorError::NoGrid));
    assert_eq!(view.apply(&A::SetMidiGrid { ticks: -240 }), Err(MidiEditorError::NoGrid));
}

#[test]
fn snap_is_set_and_toggled() {
    let view = MidiView::default();
    assert!(!view.apply(&A::SetMidiSnap { on: false }).expect("set").snap);
    assert!(!view.apply(&A::ToggleMidiSnap).expect("off").snap);
    assert!(
        view.apply(&A::ToggleMidiSnap)
            .and_then(|v| v.apply(&A::ToggleMidiSnap))
            .expect("on again")
            .snap
    );
}

#[test]
fn a_lane_is_shown_by_index_or_the_next() {
    let view = MidiView::default();
    assert_eq!(view.apply(&A::ShowMidiLane { index: 2 }).map(|v| v.lane), Ok(2));
    assert_eq!(
        view.apply(&A::NextMidiLane).and_then(|v| v.apply(&A::NextMidiLane)).map(|v| v.lane),
        Ok(2)
    );
    let last = MidiView {
        lane: u32::MAX,
        ..view.clone()
    };
    assert_eq!(
        last.apply(&A::NextMidiLane).map(|v| v.lane),
        Ok(0),
        "the editor wraps it anyway; the count never overflows"
    );
}

#[test]
fn a_camera_is_set_on_its_item_and_cleared_to_fit() {
    let view = MidiView::default()
        .apply(&A::SetMidiCamera { camera: Some(camera(7)) })
        .expect("set");
    assert_eq!(view.camera_on(ItemId(7)), Some(camera(7)));
    assert_eq!(view.camera_on(ItemId(8)), None, "another item opens fitted");
    assert_eq!(view.apply(&A::SetMidiCamera { camera: None }).map(|v| v.camera), Ok(None));
}

#[test]
fn a_camera_that_cannot_be_looked_through_is_refused() {
    let view = MidiView::default();
    for bad in [
        Camera { zoom: 0.0, ..camera(1) },
        Camera { row: -1.0, ..camera(1) },
        Camera {
            left: f64::INFINITY,
            ..camera(1)
        },
        Camera {
            top: f64::NAN,
            ..camera(1)
        },
    ] {
        assert_eq!(
            view.apply(&A::SetMidiCamera { camera: Some(bad) }),
            Err(MidiEditorError::NoSuchCamera),
            "{bad:?}"
        );
    }
}

#[test]
fn an_item_in_front_the_others_behind_shown_and_locked() {
    let open = [1, 2, 3].map(ItemId);
    let view = MidiView::default();
    assert_eq!(view.items.front(&open), Some(ItemId(1)), "the first, until one is asked for");
    assert_eq!(view.items.front(&[]), None);
    let after = |view: &MidiView, action| view.apply(&action).expect("always allowed");
    let second = after(&view, A::FocusMidiItem { item: Some(ItemId(2)) });
    assert_eq!(
        (second.items.front(&open), second.behind(&open)),
        (Some(ItemId(2)), vec![ItemId(1), ItemId(3)])
    );
    assert_eq!(
        second.items.front(&[ItemId(3)]),
        Some(ItemId(3)),
        "one no longer open isn't in front"
    );
    let hidden = after(
        &second,
        A::ShowMidiItem {
            item: ItemId(1),
            shown: None,
        },
    );
    assert_eq!(hidden.behind(&open), [ItemId(3)]);
    let again = after(
        &hidden,
        A::ShowMidiItem {
            item: ItemId(1),
            shown: None,
        },
    );
    assert_eq!(again.items, second.items, "asked again, the other way");
    assert_eq!(hidden.with_front(&open), [], "only the front one is edited, until all are");
    let every = |value| A::SetMidiDial {
        dial: Dial::ItemsEdit,
        value: Some(value),
    };
    let all = after(&second, every(1.0));
    assert_eq!(all.with_front(&open), [ItemId(1), ItemId(3)]);
    let locked = after(
        &all,
        A::LockMidiItem {
            item: ItemId(3),
            locked: Some(true),
        },
    );
    assert_eq!(
        (locked.with_front(&open), locked.behind(&open).len()),
        (vec![ItemId(1)], 2),
        "drawn, not edited"
    );
}

#[test]
fn what_of_the_song_is_over_the_roll_is_chosen() {
    let shown = |value| {
        let dial = A::SetMidiDial {
            dial: Dial::Bands,
            value: Some(value),
        };
        MidiView::default().apply(&dial).expect("a word of it").bands()
    };
    assert_eq!(
        [0.0, 1.0, 2.0, 3.0].map(shown),
        [(true, true), (true, false), (false, true), (false, false)]
    );
}

#[test]
fn actions_read_as_json_by_name() {
    let read: A = serde_json::from_str(r#"{"action": "set_midi_grid", "ticks": 480}"#).expect("reads");
    assert_eq!(read, A::SetMidiGrid { ticks: 480 });
    let read: A = serde_json::from_str(r#"{"action": "set_midi_camera"}"#).expect("no camera: fitted");
    assert_eq!(read, A::SetMidiCamera { camera: None });
    let view: MidiView = serde_json::from_str("{}").expect("every field has a default");
    assert_eq!(view, MidiView::default());
}

const ITEM: ItemId = ItemId(1);

/// A C major chord on the first beat, an E just after the second, a loud
/// F# off the beat of the third.
fn content() -> MidiItem {
    let mut content = MidiItem::new();
    let notes = [(0, 60, 90), (0, 64, 80), (0, 67, 70), (970, 64, 50), (2400, 66, 120)];
    for (n, (start, pitch, velocity)) in notes.into_iter().enumerate() {
        content.notes.insert(NoteId(n as u64 + 1), Note::new(start, 400, pitch, velocity));
    }
    content
}

fn open(panel: Panel, dials: &[(Dial, f64)]) -> MidiView {
    dials.iter().fold(
        MidiView::default().apply(&A::SetMidiPanel { panel: Some(panel) }).expect("opened"),
        |view, (dial, value)| {
            view.apply(&A::SetMidiDial {
                dial: *dial,
                value: Some(*value),
            })
            .expect("turned")
        },
    )
}

/// The content after the panel's one edit of `notes`.
fn after(view: &MidiView, notes: &[u64]) -> MidiItem {
    let notes: Vec<NoteId> = notes.iter().map(|id| NoteId(*id)).collect();
    match view.asks(ITEM, &content(), &notes) {
        Asks::Edit(action) => content().apply(&action).expect("taken"),
        other => panic!("an edit: {other:?}"),
    }
}

#[test]
fn every_dial_has_one_line_and_starts_inside_its_range() {
    for spec in &DIALS {
        assert_eq!(DIALS.iter().filter(|other| other.dial == spec.dial).count(), 1, "{spec:?}");
        assert_eq!(spec.held(spec.start), spec.start, "{spec:?}");
        assert!(spec.words.is_empty() || spec.words.len() as f64 == spec.high + 1.0, "{spec:?}");
    }
    for panel in Panel::EDITS {
        assert!(panel.dials().count() > 0, "{panel:?} has dials");
    }
}

#[test]
fn a_tool_is_taken_up_and_one_held_over_it_lets_go_to_it() {
    let drawing = MidiView::default()
        .apply(&A::SetMidiTool { tool: MidiTool::Draw })
        .expect("taken up");
    let cutting = drawing
        .apply(&A::HoldMidiTool {
            tool: Some(MidiTool::Split),
        })
        .expect("held");
    assert_eq!(cutting.tool_now(), MidiTool::Split);
    let back = cutting.apply(&A::HoldMidiTool { tool: None }).expect("let go");
    assert_eq!(back.tool_now(), MidiTool::Draw);
}

#[test]
fn a_dial_past_its_end_is_refused_and_none_puts_it_back() {
    let dial = Dial::QuantizeStrength;
    let view = open(Panel::Quantize, &[(dial, 49.6)]);
    assert_eq!(view.dial(dial), 50.0, "on its step");
    assert_eq!(
        view.apply(&A::SetMidiDial { dial, value: Some(101.0) }),
        Err(MidiEditorError::OutOfRange { dial, low: 0, high: 100 })
    );
    assert_eq!(
        view.apply(&A::SetMidiDial {
            dial,
            value: Some(f64::NAN)
        })
        .is_err(),
        true
    );
    let back = view.apply(&A::SetMidiDial { dial, value: None }).expect("back");
    assert_eq!(back.dials.len(), 0);
}

#[test]
fn each_panel_is_one_edit_of_the_notes_selected_or_of_all() {
    let view = open(Panel::Quantize, &[(Dial::QuantizeStrength, 50.0)]);
    assert_eq!(after(&view, &[4]).notes[&NoteId(4)].start, 965, "half way to the grid");
    let view = open(Panel::Quantize, &[(Dial::QuantizeSwing, 100.0)]);
    assert_eq!(after(&view, &[]).notes[&NoteId(5)].start, 2400, "an even sixteenth stays");
    let view = open(Panel::Strum, &[(Dial::StrumSpread, 100.0)]);
    let strummed = after(&view, &[1, 2, 3]);
    assert_eq!([1, 2, 3].map(|id| strummed.notes[&NoteId(id)].start), [0, 50, 100]);
    let view = open(Panel::Length, &[(Dial::LengthScale, 50.0)]);
    assert_eq!(after(&view, &[1]).notes[&NoteId(1)].length, 200);
    let view = open(Panel::Velocity, &[(Dial::VelocityAdd, 10.0), (Dial::VelocityHigh, 100.0)]);
    let louder = after(&view, &[]);
    assert_eq!([1, 5].map(|id| louder.notes[&NoteId(id)].velocity), [100, 100]);
    let view = open(Panel::Transpose, &[(Dial::TransposeSteps, 1.0)]);
    let up = after(&view, &[1, 2, 3]);
    assert_eq!([1, 2, 3].map(|id| up.notes[&NoteId(id)].pitch), [62, 65, 69], "D minor, in C");
    let view = open(Panel::Humanize, &[]);
    let once = after(&view, &[]);
    assert_eq!(once, after(&view, &[]), "one variation is one outcome");
    assert_ne!(once, content());
}

#[test]
fn a_panel_left_where_it_starts_asks_for_nothing_and_a_closed_one_neither() {
    for panel in [Panel::Length, Panel::Velocity, Panel::Transpose, Panel::Scale, Panel::Tools] {
        assert_eq!(open(panel, &[]).asks(ITEM, &content(), &[]), Asks::Nothing, "{panel:?}");
    }
    let closed = open(Panel::Quantize, &[]).apply(&A::SetMidiPanel { panel: None }).expect("closed");
    assert_eq!(closed.asks(ITEM, &content(), &[]), Asks::Nothing);
}

#[test]
fn a_groove_takes_the_grids_place_and_an_empty_one_is_refused() {
    let groove = midi_item::tools::Groove {
        name: "late".into(),
        length: 960,
        steps: vec![midi_item::tools::GrooveStep {
            at: 30,
            velocity: 1.0,
            length: 1.0,
        }],
    };
    let view = open(Panel::Quantize, &[])
        .apply(&A::SetMidiGroove {
            groove: Some(groove.clone()),
        })
        .expect("learnt");
    assert_eq!(after(&view, &[1, 4]).notes[&NoteId(4)].start, 990);
    let empty = midi_item::tools::Groove { steps: vec![], ..groove };
    assert_eq!(
        view.apply(&A::SetMidiGroove { groove: Some(empty) }),
        Err(MidiEditorError::EmptyGroove)
    );
}

#[test]
fn a_filter_selects_what_it_finds_or_runs_another_panel_on_it() {
    let off = (Dial::FilterPlace, 2.0);
    let view = open(Panel::Filter, &[off]);
    let Asks::Select(filter) = view.asks(ITEM, &content(), &[]) else {
        panic!("selects")
    };
    assert_eq!(content().matching(&filter), vec![NoteId(5)], "the one off the beat, on the grid");
    let then = |name: &str| {
        (
            Dial::FilterThen,
            THEN.iter().position(|then| *then == name).expect("offered") as f64,
        )
    };
    let softer = open(Panel::Filter, &[off, then("Velocity"), (Dial::VelocityAdd, -20.0)]);
    let done = after(&softer, &[1]);
    assert_eq!(done.notes[&NoteId(5)].velocity, 100, "the filter's note, not the selected one");
    assert_eq!(done.notes[&NoteId(1)].velocity, 90);
    let gone = open(Panel::Filter, &[(Dial::FilterScale, 2.0), then("Delete")]);
    assert!(!after(&gone, &[]).notes.contains_key(&NoteId(5)), "F# isn't in C major");
    let muted = open(Panel::Filter, &[(Dial::FilterVelocityHigh, 60.0), then("Mute")]);
    assert!(after(&muted, &[]).notes[&NoteId(4)].muted);
}

#[test]
fn a_panel_is_kept_by_name_recalled_and_forgotten() {
    let view = open(
        Panel::Filter,
        &[(Dial::FilterPlace, 2.0), (Dial::FilterThen, 5.0), (Dial::VelocityAdd, -20.0)],
    );
    let kept = view
        .apply(&A::KeepMidiPreset {
            panel: Panel::Filter,
            name: None,
        })
        .expect("kept");
    let name = kept.presets[0].name.clone();
    assert_eq!(name, "Add -20, Off beats, Velocity");
    let cleared = MidiView {
        dials: Default::default(),
        panel: None,
        ..kept.clone()
    };
    let recall = A::RecallMidiPreset {
        panel: Panel::Filter,
        name: name.clone(),
    };
    let back = cleared.apply(&recall).expect("recalled");
    assert_eq!((&back.dials, back.panel), (&view.dials, Some(Panel::Filter)));
    let gone = back
        .apply(&A::ForgetMidiPreset {
            panel: Panel::Filter,
            name: name.clone(),
        })
        .expect("forgotten");
    assert_eq!(gone.apply(&recall), Err(MidiEditorError::NoSuchPreset { name }));
}

#[test]
fn the_scale_is_the_items_key_until_one_is_chosen() {
    let mut keyed = content();
    keyed.events.insert(
        midi_item::EventId(1),
        midi_item::Event {
            at: 0,
            body: midi_item::Body::Key { sharps: -3, minor: true },
        },
    );
    let scale = MidiView::default().scale(&keyed);
    assert_eq!((scale.root.pitch_class(), scale.steps.as_slice()), (0, MODES[1].1), "C minor");
    let chosen = open(Panel::Scale, &[(Dial::ScaleRoot, 2.0), (Dial::ScaleMode, 3.0)]).scale(&keyed);
    assert_eq!((chosen.root.to_string().as_str(), chosen.steps.as_slice()), ("C#", MODES[3].1));
}

#[test]
fn an_edit_is_a_transform_so_it_is_one_undo_step() {
    let Asks::Edit(action) = open(Panel::Quantize, &[]).asks(ITEM, &content(), &[]) else {
        panic!("an edit")
    };
    assert!(matches!(action, MidiItemAction::Transform { .. }));
}

#[test]
fn lanes_stack_in_order_each_once_and_no_shorter_than_its_name() {
    use midi_item::{Dimension, Lane};
    let modulation = MidiLane::Channel {
        channel: 0,
        what: Lane::Controller(1),
    };
    let tuning = MidiLane::Notes {
        dimension: Dimension::Tuning,
    };
    let view = MidiView::default();
    let has = [(0, Lane::Controller(1)), (0, Lane::PitchBend)];
    assert_eq!(view.shown_lanes(&[]), vec![], "nothing there, nothing shown");
    assert_eq!(view.shown_lanes(&has), vec![ShownLane::new(modulation)], "the item's first");
    let set = |lanes: Vec<ShownLane>| view.apply(&A::SetMidiLanes { lanes: Some(lanes) });
    let both = set(lanes::toggled(&view.shown_lanes(&has), tuning)).expect("two");
    assert_eq!(both.shown_lanes(&has).len(), 2);
    let turned = both.apply(&A::NextMidiLane).expect("turned");
    assert_eq!(turned.shown_lanes(&has)[0].lane, tuning, "the top one under the others");
    assert_eq!(lanes::toggled(&turned.shown_lanes(&has), tuning), vec![ShownLane::new(modulation)]);
    assert_eq!(set(vec![]).expect("none at all").shown_lanes(&has), vec![]);
    for bad in [
        vec![ShownLane::new(tuning), ShownLane::new(tuning)],
        vec![ShownLane { lane: tuning, height: 4.0 }],
        vec![ShownLane::new(MidiLane::Channel {
            channel: 16,
            what: Lane::PitchBend,
        })],
    ] {
        assert_eq!(set(bad), Err(MidiEditorError::BadLanes));
    }
}

#[test]
fn a_lane_dials_words_are_what_it_draws() {
    assert_eq!(Dial::LaneDraw.spec().words.len(), LaneDraw::ALL.len());
}

#[test]
fn a_cursor_is_put_somewhere_in_one_item_and_refused_nowhere() {
    let cursor = |at, pitch| EditCursor {
        item: ItemId(7),
        at,
        pitch,
        anchor: None,
    };
    let put = |cursor| MidiView::default().apply(&A::SetMidiCursor { cursor });
    let view = put(Some(cursor(960, 60))).expect("a cursor");
    assert_eq!(view.cursor_on(ItemId(7)), Some(cursor(960, 60)));
    assert_eq!(view.cursor_on(ItemId(8)), None, "another item's is no use here");
    assert_eq!(put(None).expect("none").cursor, None);
    for nowhere in [cursor(-1, 60), cursor(0, 128)] {
        assert_eq!(put(Some(nowhere)), Err(MidiEditorError::NoSuchCursor));
    }
}

#[test]
fn an_item_is_edited_in_the_arrangement_until_its_left_or_another_is() {
    let view = MidiView {
        panel: Some(Panel::Quantize),
        ..MidiView::default()
    };
    let edit = |item: Option<u64>| A::EditMidiInline { item: item.map(ItemId) };
    let rows = |low, high| A::SetMidiInlineRows {
        rows: Some(PitchRange { low, high }),
    };
    assert_eq!(view.apply(&rows(60, 72)), Err(MidiEditorError::NotInline));
    let open = view.apply(&edit(Some(3))).expect("taken");
    assert_eq!(
        (open.inlined(), open.panel),
        (Some(ItemId(3)), None),
        "a panel's preview isn't seen there"
    );
    let tall = open.apply(&rows(60, 72)).expect("a range");
    assert_eq!(tall.apply(&edit(Some(3))).expect("the same"), tall, "the same item keeps its rows");
    for bad in [rows(72, 60), rows(60, 63), rows(120, 128)] {
        assert_eq!(tall.apply(&bad), Err(MidiEditorError::BadInlineRows), "{bad:?}");
    }
    let next = tall.apply(&edit(Some(4))).expect("another");
    assert_eq!(
        next.inline,
        Some(Inline {
            item: ItemId(4),
            rows: None
        })
    );
    assert_eq!(next.apply(&edit(None)).expect("left").inline, None);
}

#[test]
fn a_range_of_pitches_stays_among_those_there_are() {
    let range = PitchRange { low: 60, high: 71 };
    assert_eq!(range.rows(), 12);
    assert_eq!(range.from_low(125), PitchRange { low: 116, high: 127 });
    assert_eq!(range.from_low(-3), PitchRange { low: 0, high: 11 });
    assert_eq!(range.resized(6), PitchRange { low: 63, high: 68 });
    assert_eq!(range.resized(1).rows(), PitchRange::LEAST);
    assert_eq!(range.resized(500), PitchRange { low: 0, high: 127 });
}
