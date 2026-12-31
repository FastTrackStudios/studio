//! The lanes (#841): what each way of drawing in one leaves in the item,
//! points moved together, and a lane added, stacked and resized.

use std::collections::BTreeSet;

use item::ItemId;
use midi_editor::{Dial, LaneDraw, MidiEditorAction, MidiLane, MidiView, ShownLane};
use midi_item::{Body, CurveShape, Dimension, Event, EventId, Lane, Message, MidiItem, Note, NoteId};

use crate::model::camera::Camera;
use crate::model::gesture::{self, At, Done, Editing, Grab, Key, Mods, Snap};
use crate::model::mouse::MidiBindings;
use crate::model::{lane_draw, lanes};

const ITEM: ItemId = ItemId(7);
const BAR: i64 = 3840;
const PLAIN: Mods = Mods {
    shift: false,
    ctrl: false,
    alt: false,
};
const CTRL: Mods = Mods { ctrl: true, ..PLAIN };
const ALT: Mods = Mods { alt: true, ..PLAIN };
const MODULATION: ShownLane = ShownLane::new(MidiLane::Channel {
    channel: 0,
    what: Lane::Controller(1),
});
const BEND: ShownLane = ShownLane::new(MidiLane::Channel {
    channel: 0,
    what: Lane::PitchBend,
});
const TUNING: ShownLane = ShownLane::new(MidiLane::Notes {
    dimension: Dimension::Tuning,
});
const CAMERA: Camera = Camera {
    zoom: 96.0,
    row: 10.0,
    left: 0.0,
    top: 0.0,
    lines: 128.0,
    first: 0.0,
};

/// A bar-long C4, and two points of modulation: 10 at the start, 90 at the
/// half bar.
fn content() -> MidiItem {
    let mut content = MidiItem::new();
    content.notes.insert(NoteId(1), Note::new(0, BAR, 60, 90));
    for (id, at, value) in [(1u64, 0i64, 10u8), (2, 1920, 90)] {
        let body = Body::Channel {
            channel: 0,
            message: Message::Controller { controller: 1, value },
            shape: CurveShape::Square,
        };
        content.events.insert(EventId(id), Event { at, body });
    }
    content
}

fn showing(dials: &[(Dial, f64)]) -> MidiView {
    dials.iter().fold(MidiView::default(), |view, (dial, value)| {
        let action = MidiEditorAction::SetMidiDial {
            dial: *dial,
            value: Some(*value),
        };
        view.apply(&action).expect("a setting it has")
    })
}

/// What `work` asks of `content` with `points` selected and the dials so.
fn asked(content: &MidiItem, dials: &[(Dial, f64)], points: &[u64], work: impl FnOnce(&Editing<'_>) -> Done) -> Done {
    let points: BTreeSet<EventId> = points.iter().copied().map(EventId).collect();
    work(&Editing {
        item: ITEM,
        content,
        rows: None,
        selection: &BTreeSet::new(),
        points: &points,
        lanes: &[MODULATION],
        view: &showing(dials),
        ids: 0,
        index: None,
        mouse: &MidiBindings::default(),
        measure: None,
    })
}

/// `draw` pressed at the first of `path` and let go at the last, a tick and
/// a value each.
fn drawn(content: &MidiItem, shown: ShownLane, draw: LaneDraw, dials: &[(Dial, f64)], path: &[(i64, f64)]) -> MidiItem {
    let grab = Grab::LaneStroke {
        shown,
        draw,
        path: path.to_vec(),
    };
    let (at, value) = path[path.len() - 1];
    let done = asked(content, dials, &[], |ed| {
        gesture::release(ed, &grab, At { ticks: at, pitch: 0 }, value, Snap::Free)
    });
    content.apply(&done.action.expect("one action")).expect("taken")
}

/// `lane`'s points: each one's tick and value.
fn marks(content: &MidiItem, shown: ShownLane) -> Vec<(i64, f64)> {
    lanes::points(content, shown.lane, &BTreeSet::new())
        .iter()
        .map(|point| (point.at, point.value))
        .collect()
}

/// How the item's points go to the next, when all go the same way.
fn shape(content: &MidiItem) -> Option<CurveShape> {
    let mut shapes = content.events.values().filter_map(|event| match event.body {
        Body::Channel { shape, .. } => Some(shape),
        _ => None,
    });
    let first = shapes.next()?;
    shapes.all(|shape| shape == first).then_some(first)
}

#[test]
fn a_line_is_two_points_and_straight_between_them_over_what_was_there() {
    let after = drawn(&content(), MODULATION, LaneDraw::Line, &[], &[(0, 20.0), (BAR, 100.0)]);
    assert_eq!(marks(&after, MODULATION), [(0, 20.0), (BAR, 100.0)]);
    assert_eq!(shape(&after), Some(CurveShape::Linear));
}

#[test]
fn a_line_drawn_backwards_is_the_same_line() {
    let after = drawn(&content(), MODULATION, LaneDraw::Line, &[], &[(BAR, 100.0), (0, 20.0)]);
    assert_eq!(marks(&after, MODULATION), [(0, 20.0), (BAR, 100.0)]);
}

#[test]
fn a_curve_eases_and_the_panels_curve_goes_before_it() {
    let path = [(0, 20.0), (BAR, 100.0)];
    let eased = drawn(&content(), MODULATION, LaneDraw::Curve, &[], &path);
    assert_eq!(shape(&eased), Some(CurveShape::SlowStartEnd));
    let fast = drawn(&content(), MODULATION, LaneDraw::Curve, &[(Dial::LaneCurve, 4.0)], &path);
    assert_eq!(shape(&fast), Some(CurveShape::FastStart));
}

#[test]
fn a_shape_goes_round_as_many_times_as_the_panel_says() {
    let path = [(0, 20.0), (BAR, 100.0)];
    for draw in [LaneDraw::Sine, LaneDraw::Triangle, LaneDraw::Square] {
        let after = drawn(&content(), MODULATION, draw, &[(Dial::LaneCycles, 2.0)], &path);
        assert_eq!(
            marks(&after, MODULATION),
            [(0, 20.0), (960, 100.0), (1920, 20.0), (2880, 100.0), (BAR, 20.0)],
            "{draw:?}: two peaks"
        );
    }
    let saw = drawn(&content(), MODULATION, LaneDraw::Saw, &[(Dial::LaneCycles, 2.0)], &path);
    assert_eq!(marks(&saw, MODULATION), [(0, 20.0), (1919, 100.0), (1920, 20.0), (BAR - 1, 100.0)]);
}

#[test]
fn random_is_a_value_a_grid_cell_between_the_two_heights_and_the_same_again() {
    let draw = || drawn(&content(), MODULATION, LaneDraw::Random, &[], &[(0, 20.0), (BAR, 100.0)]);
    let values = marks(&draw(), MODULATION);
    let grid = MidiView::default().grid;
    assert_eq!(values.len() as i64, BAR / grid + 1);
    assert!(
        values.iter().all(|(at, value)| at % grid == 0 && (20.0..=100.0).contains(value)),
        "{values:?}"
    );
    assert_eq!(marks(&draw(), MODULATION), values);
}

#[test]
fn a_freehand_stroke_keeps_the_points_that_shape_it() {
    // Up to the middle and down again, a mark every ten ticks.
    let path: Vec<(i64, f64)> = (0..=192)
        .map(|n| (n * 10, if n <= 96 { n as f64 } else { (192 - n) as f64 }))
        .collect();
    let after = drawn(&content(), MODULATION, LaneDraw::Freehand, &[], &path);
    let kept = marks(&after, MODULATION);
    assert!(kept.len() < 8, "not one a mark: {kept:?}");
    // What's sent: the points, and what the lines between them pass through.
    let mut heard = kept;
    heard.extend(after.curved(10).iter().map(|(at, _, message)| (*at, f64::from(message.value()))));
    heard.sort_by_key(|(at, _)| *at);
    for (at, value) in &path {
        let last = heard.iter().rfind(|(then, _)| then <= at).expect("a value by then");
        assert!((last.1 - value).abs() <= 3.0, "at {at}: {value} drawn, {last:?} heard");
    }
}

#[test]
fn steps_make_a_curve_a_staircase() {
    let after = drawn(
        &content(),
        MODULATION,
        LaneDraw::Line,
        &[(Dial::LaneSteps, 3.0)],
        &[(0, 0.0), (BAR, 127.0)],
    );
    let values: BTreeSet<i64> = marks(&after, MODULATION).iter().map(|mark| mark.1 as i64).collect();
    assert_eq!(values.len(), 3, "three heights: {values:?}");
    assert_eq!(shape(&after), Some(CurveShape::Square));
}

#[test]
fn a_bend_is_drawn_on_an_item_that_has_none() {
    let after = drawn(&content(), BEND, LaneDraw::Line, &[], &[(0, 0.0), (960, 8191.0)]);
    assert_eq!(marks(&after, BEND), [(0, 0.0), (960, 8191.0)]);
    assert_eq!(
        marks(&after, MODULATION),
        marks(&content(), MODULATION),
        "the other lane is as it was"
    );
}

#[test]
fn a_note_is_bent_on_its_own_along_a_curve() {
    let after = drawn(&content(), TUNING, LaneDraw::Line, &[], &[(0, 0.0), (960, 2.0)]);
    let points = lanes::points(&after, TUNING.lane, &BTreeSet::new());
    assert!(points.len() > 10, "a curve is as many points as it takes: {}", points.len());
    assert!(points.iter().all(|point| point.note == Some(NoteId(1))), "all of them the note's");
    assert!(points.windows(2).all(|two| two[0].value < two[1].value), "on the way up");
    assert!((points[points.len() - 1].value - 2.0).abs() < 1e-9);
    assert_eq!(after.notes, content().notes);
}

#[test]
fn a_note_bend_away_from_every_note_is_nothing() {
    let grab = Grab::LaneStroke {
        shown: TUNING,
        draw: LaneDraw::Line,
        path: vec![(2 * BAR, 0.0), (3 * BAR, 1.0)],
    };
    let done = asked(&content(), &[], &[], |ed| {
        gesture::release(ed, &grab, At { ticks: 3 * BAR, pitch: 0 }, 1.0, Snap::Free)
    });
    assert_eq!(done, Done::default());
}

#[test]
fn a_points_drag_moves_every_point_selected_and_keeps_their_shape() {
    let content = content();
    let y = lanes::y_of(Some(MODULATION.lane), 10.0, MODULATION.height);
    let grab = asked_grab(&content, &[1, 2], (0.0, y), PLAIN);
    let done = asked(&content, &[], &[1, 2], |ed| {
        gesture::release(ed, &grab, At { ticks: 960, pitch: 0 }, 30.0, Snap::Grid)
    });
    let after = content.apply(&done.action.expect("one action")).expect("taken");
    assert_eq!(marks(&after, MODULATION), [(960, 30.0), (2880, 110.0)]);
}

#[test]
fn points_moved_past_the_top_stop_together() {
    let content = content();
    let grab = asked_grab(
        &content,
        &[1, 2],
        (0.0, lanes::y_of(Some(MODULATION.lane), 10.0, MODULATION.height)),
        PLAIN,
    );
    let done = asked(&content, &[], &[1, 2], |ed| {
        gesture::release(ed, &grab, At { ticks: 0, pitch: 0 }, 127.0, Snap::Grid)
    });
    let after = content.apply(&done.action.expect("one action")).expect("taken");
    assert_eq!(marks(&after, MODULATION), [(0, 47.0), (1920, 127.0)], "80 apart, as they were");
}

fn asked_grab(content: &MidiItem, points: &[u64], at: (f64, f64), mods: Mods) -> Grab {
    let mut grab = None;
    let _nothing = asked(content, &[], points, |ed| {
        grab = lane_draw::press(ed, MODULATION, &CAMERA, at, mods);
        Done::default()
    });
    grab.expect("something to hold")
}

#[test]
fn ctrl_adds_a_point_to_the_selection_and_drags_a_box_beside_one() {
    let content = content();
    let on = (0.0, lanes::y_of(Some(MODULATION.lane), 10.0, MODULATION.height));
    let grab = asked_grab(&content, &[2], on, CTRL);
    assert!(
        matches!(&grab, Grab::Points { events, .. } if *events == BTreeSet::from([EventId(1), EventId(2)])),
        "{grab:?}"
    );
    let beside = asked_grab(&content, &[], (300.0, 5.0), CTRL);
    let done = asked(&content, &[], &[], |ed| {
        gesture::release(ed, &beside, At { ticks: 0, pitch: 0 }, 0.0, Snap::Free)
    });
    assert_eq!(done.points, Some(BTreeSet::from([EventId(1), EventId(2)])), "both are in it");
    assert_eq!(done.action, None);
}

#[test]
fn alt_draws_freehand_whatever_the_panel_says() {
    let grab = asked_grab(&content(), &[], (300.0, 5.0), ALT);
    assert!(
        matches!(
            grab,
            Grab::LaneStroke {
                draw: LaneDraw::Freehand,
                ..
            }
        ),
        "{grab:?}"
    );
}

#[test]
fn delete_takes_the_points_selected_and_an_arrow_moves_them() {
    let content = content();
    let removed = asked(&content, &[], &[1], |ed| gesture::key(ed, Key::Delete));
    let after = content.apply(&removed.action.expect("an action")).expect("taken");
    assert_eq!(marks(&after, MODULATION), [(1920, 90.0)]);
    let up = asked(&content, &[], &[1], |ed| gesture::key(ed, Key::Transpose(1)));
    let after = content.apply(&up.action.expect("an action")).expect("taken");
    assert!(marks(&after, MODULATION)[0].1 > 10.0, "{:?}", marks(&after, MODULATION));
}

#[test]
fn a_lanes_edge_dragged_is_as_tall_as_its_dragged_within_its_ends() {
    let grab = Grab::LaneSize { lane: 0, height: 72.0 };
    let done = asked(&content(), &[], &[], |ed| {
        gesture::release(ed, &grab, At { ticks: 0, pitch: 0 }, -40.0, Snap::Free)
    });
    let Some(MidiEditorAction::SetMidiLanes { lanes: Some(lanes) }) = done.view else {
        panic!("the lanes: {:?}", done.view)
    };
    assert_eq!(lanes[0].height, 112.0);
}
