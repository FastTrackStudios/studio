use automation::{
    AutomationAction, AutomationItem, AutomationItemAction, AutomationItemId, AutomationItems, Envelope, EnvelopeId, MAX_GAIN, PointId,
    Pool, PoolId, Target,
};
use curve::{Point, Shape};
use track::TrackId;

use crate::gesture::{self, View};
use crate::{Scale, columns};

/// `envelope` as the document keeps it: its points numbered.
fn kept(envelope: Envelope) -> Envelope {
    automation::Automation::from_envelopes([envelope]).envelopes()[0].clone()
}

fn volume() -> Envelope {
    kept(Envelope {
        points: vec![Point::new(0.0, 1.0), Point::new(4.0, 0.5)],
        ..Envelope::new(EnvelopeId(1), Target::Volume(TrackId(1)))
    })
}

fn pan() -> Envelope {
    kept(Envelope {
        points: vec![Point::new(0.0, -1.0), Point::new(1.0, 1.0)],
        ..Envelope::new(EnvelopeId(2), Target::Pan(TrackId(1)))
    })
}

/// The top of a gain lane: 4 as a gain, +12.04 dB.
fn top_db() -> f64 {
    20.0 * MAX_GAIN.log10()
}

const VIEW: View = View {
    per_pixel: 0.01,
    height: 100.0,
    grid: Some(0.5),
};

#[test]
fn a_gain_lane_is_even_in_decibels_and_reads_back() {
    let scale = Scale::of(&Target::Volume(TrackId(1)).address());
    // -60 dB to +12.04 dB: 0 dB is 60 dB up it, -6 dB 54.
    let span = 60.0 + top_db();
    assert!((scale.height(1.0) - 60.0 / span).abs() < 1e-9);
    assert!((scale.height(0.501_187_233_627_272_2) - 54.0 / span).abs() < 1e-6);
    assert_eq!(scale.height(MAX_GAIN), 1.0);
    assert_eq!(scale.value(0.0), 0.0, "the bottom is silence");
    for value in [0.25, 0.5, 1.0, 2.0] {
        assert!((scale.value(scale.height(value)) - value).abs() < 1e-9, "{value}");
    }
    let pan = Scale::of(&Target::Pan(TrackId(1)).address());
    assert_eq!((pan.height(-1.0), pan.height(0.0), pan.height(1.0)), (0.0, 0.5, 1.0));
}

#[test]
fn a_column_holds_the_curves_lowest_and_highest_so_a_jump_is_never_lost() {
    let jump = kept(Envelope {
        points: vec![
            Point {
                shape: Shape::Square,
                ..Point::new(0.0, -1.0)
            },
            Point::new(0.005, 1.0),
            Point::new(0.006, -1.0),
        ],
        ..Envelope::new(EnvelopeId(2), Target::Pan(TrackId(1)))
    });
    // Zoomed far out: the whole jump inside one 1 s column.
    let drawn = columns(&jump, &AutomationItems::default(), 0.0, 1.0, 2);
    assert_eq!(drawn[0], Some((0.0, 1.0)), "the spike is drawn");
    assert_eq!(drawn[1], Some((0.0, 0.0)));
    // Flat stretches are a line.
    assert_eq!(columns(&pan(), &AutomationItems::default(), 5.0, 0.1, 1)[0], Some((1.0, 1.0)));
}

#[test]
fn a_column_plays_the_items_in() {
    let envelope = pan();
    let auto = automation::Automation::from_envelopes([envelope.clone()]);
    let items = AutomationItems::default()
        .apply(
            &auto,
            &AutomationItemAction::AddPool {
                pool: Pool {
                    id: PoolId(1),
                    length: 1.0,
                    points: vec![Point::new(0.0, 0.0)],
                },
            },
        )
        .unwrap()
        .apply(
            &auto,
            &AutomationItemAction::AddAutomationItem {
                item: AutomationItem::new(AutomationItemId(1), envelope.id, PoolId(1), 2.0, 1.0),
            },
        )
        .unwrap();
    let drawn = columns(&envelope, &items, 2.2, 0.1, 1);
    assert_eq!(
        drawn[0],
        Some((0.5, 0.5)),
        "the item's 0 (the middle), not the envelope's 1 (the top)"
    );
}

#[test]
fn a_click_adds_a_point_on_the_grid_and_fine_doesnt_snap() {
    let added = gesture::add(&pan(), &VIEW, 1.3, 0.75, None, false);
    assert_eq!(
        added,
        AutomationAction::AddPoint {
            id: EnvelopeId(2),
            point: Point::new(1.5, 0.5)
        }
    );
    let fine = gesture::add(&pan(), &VIEW, 1.3, 0.75, None, true);
    assert_eq!(
        fine,
        AutomationAction::AddPoint {
            id: EnvelopeId(2),
            point: Point::new(1.3, 0.5)
        }
    );
    // A mute lane snaps its value to its two steps.
    let mute = Envelope::new(EnvelopeId(3), Target::Mute(TrackId(1)));
    let AutomationAction::AddPoint { point, .. } = gesture::add(&mute, &VIEW, 0.0, 0.7, Some(2), false) else {
        panic!()
    };
    assert_eq!(point.value, 1.0);
}

#[test]
fn a_point_is_found_within_reach_dragged_by_its_id_and_deleted() {
    let envelope = volume();
    let near = gesture::point_at(&envelope, &VIEW, 0.03, 60.0 / (60.0 + top_db()) + 0.02);
    assert_eq!(near, Some(PointId(1)), "3 px and 2 px off");
    assert_eq!(gesture::point_at(&envelope, &VIEW, 0.2, 0.1), None);
    let moved = gesture::drag(&envelope, &VIEW, PointId(2), 3.1, 54.0 / (60.0 + top_db()), None, false);
    let Some(AutomationAction::MovePoint { point, to, .. }) = moved else {
        panic!("{moved:?}")
    };
    assert_eq!((point, to.at), (PointId(2), 3.0));
    assert!((to.value - 0.501_187).abs() < 1e-5, "-6 dB at its height");
    assert_eq!(
        gesture::drag(
            &envelope,
            &VIEW,
            PointId(2),
            4.0,
            Scale::of(&envelope.target).height(0.5),
            None,
            false
        ),
        None,
        "not moved"
    );
    assert_eq!(
        gesture::delete(&envelope, PointId(1)),
        Some(AutomationAction::DeletePoint {
            id: EnvelopeId(1),
            point: PointId(1)
        })
    );
    assert_eq!(gesture::delete(&envelope, PointId(9)), None);
}

#[test]
fn a_marquee_selects_and_a_selection_drags_as_one_move() {
    let envelope = pan();
    assert_eq!(gesture::marquee(&envelope, (0.5, 0.9), (1.5, 1.0)), [PointId(2)]);
    assert_eq!(gesture::marquee(&envelope, (-1.0, 0.0), (2.0, 1.0)), [PointId(1), PointId(2)]);
    let dragged = gesture::drag_selection(&envelope, &[PointId(1)], 0.5, 0.25).unwrap();
    let AutomationAction::MovePoints { by_time, by_value, .. } = dragged else {
        panic!()
    };
    assert_eq!(by_time, 0.5);
    assert!((by_value - 0.5).abs() < 1e-9, "a quarter of the pan lane is half the balance");
}

#[test]
fn the_pencil_writes_its_span_thinned() {
    let envelope = pan();
    // A straight stroke drawn as 50 samples: thinned to its ends.
    let path: Vec<(f64, f64)> = (0..50)
        .map(|n| (2.0 + f64::from(n) * 0.02, 0.25 + 0.5 * f64::from(n) / 49.0))
        .collect();
    let Some(AutomationAction::WritePoints { points, .. }) = gesture::pencil(&envelope, &path, 0.001) else {
        panic!()
    };
    assert_eq!(points.len(), 2);
    assert!((points[0].value + 0.5).abs() < 1e-9 && (points[1].value - 0.5).abs() < 1e-9);
    assert_eq!(gesture::pencil(&envelope, &[], 0.1), None);
}
