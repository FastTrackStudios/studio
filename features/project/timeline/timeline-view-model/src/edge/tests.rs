//! The edge's push and the view's steps, with plain values.

use timeline::{TimelineAction, View};

use super::*;

const LANES: Lanes = Lanes {
    width: 1000.0,
    height: 400.0,
    furthest_top: 600.0,
};
const REACH: Reach = Reach { start: 100.0, end: 1100.0 };

fn view(scroll: f64, top: f64) -> View {
    View {
        zoom: 100.0,
        scroll,
        top,
        ..View::default()
    }
}

#[test]
fn a_pointer_clear_of_the_margins_pushes_nothing() {
    assert_eq!(push(600.0, REACH), 0.0);
    assert_eq!(push(REACH.end - MARGIN_PX, REACH), 0.0);
}

#[test]
fn a_pointer_pushes_harder_the_further_past_the_edge() {
    let near = push(REACH.end - 4.0, REACH);
    let far = push(REACH.end + 200.0, REACH);
    assert!(near >= 1.0 && far > near, "{near} then {far}");
    assert_eq!(push(REACH.end + 10_000.0, REACH), MOST_PX);
    assert!(push(REACH.start + 2.0, REACH) <= -1.0, "toward the start pushes back");
}

#[test]
fn a_reach_too_narrow_for_its_margins_never_pushes() {
    assert_eq!(push(0.0, Reach { start: 0.0, end: 40.0 }), 0.0);
}

#[test]
fn by_default_a_push_pans_and_never_zooms() {
    let steps = follow(&view(10.0, 100.0), Push { across: 20.0, down: 10.0 }, DragZoom::default(), LANES);
    assert_eq!(
        steps,
        vec![
            Follow::View(TimelineAction::ScrollTo { at: 10.2 }),
            Follow::View(TimelineAction::ScrollTracks { top: 110.0 })
        ]
    );
}

#[test]
fn a_pan_stops_at_the_start_and_at_the_last_row() {
    assert!(
        follow(
            &view(0.0, 0.0),
            Push {
                across: -20.0,
                down: -20.0
            },
            DragZoom::default(),
            LANES
        )
        .is_empty()
    );
    assert!(
        follow(
            &view(5.0, LANES.furthest_top),
            Push { across: 0.0, down: 20.0 },
            DragZoom::default(),
            LANES
        )
        .is_empty()
    );
    let back = follow(&view(0.1, 0.0), Push { across: -20.0, down: 0.0 }, DragZoom::default(), LANES);
    assert_eq!(
        back,
        vec![Follow::View(TimelineAction::ScrollTo { at: 0.0 })],
        "never before the song's start"
    );
}

#[test]
fn with_time_zooming_on_a_push_past_the_end_zooms_out_about_the_left_edge() {
    let steps = follow(
        &view(10.0, 0.0),
        Push { across: 40.0, down: 0.0 },
        DragZoom { time: true, rows: false },
        LANES,
    );
    let [Follow::View(TimelineAction::ZoomAround { factor, at })] = steps.as_slice() else {
        panic!("{steps:?}")
    };
    assert!(*factor < 1.0, "out, never in: {factor}");
    assert_eq!(*at, 10.0);
}

#[test]
fn with_rows_zooming_on_a_push_down_shrinks_the_rows_from_the_top() {
    let steps = follow(
        &view(0.0, 0.0),
        Push { across: 0.0, down: 40.0 },
        DragZoom { time: false, rows: true },
        LANES,
    );
    let [Follow::Rows { factor, held: Held::Top }] = steps.as_slice() else {
        panic!("{steps:?}")
    };
    assert!(*factor < 1.0);
}
