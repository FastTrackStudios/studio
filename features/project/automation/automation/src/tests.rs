extern crate std;
use std::{vec, vec::Vec};

use super::{AutomationAction::*, *};
use curve::Shape;

fn e(n: u64) -> EnvelopeId {
    EnvelopeId(n)
}

fn pt(at: f64, value: f64) -> Point {
    Point::new(at, value)
}

fn shaped(at: f64, value: f64, shape: Shape) -> Point {
    Point { shape, ..pt(at, value) }
}

fn close(a: Option<f64>, b: f64) -> bool {
    a.is_some_and(|a| (a - b).abs() < 1e-6)
}

/// The vocal's volume (1) from unity down to half over 4 s, and an EQ
/// band's gain (2) with no points.
fn automation() -> Automation {
    Automation::from_envelopes([
        Envelope {
            points: vec![pt(0.0, 1.0), pt(4.0, 0.5)],
            ..Envelope::new(e(1), Target::Volume(TrackId(1)))
        },
        Envelope::new(e(2), Target::Parameter { slot: BlockId(7), index: 3 }),
    ])
}

fn apply(action: AutomationAction) -> Result<Automation, AutomationError> {
    automation().apply(&action)
}

fn times(automation: &Automation, id: u64) -> Vec<f64> {
    automation.get(e(id)).unwrap().points.iter().map(|point| point.at).collect()
}

// ── ported: daw-proto `automation/play.rs` ──────────────────────────────

#[test]
fn a_segment_bends_the_way_its_point_says() {
    for (shape, half) in [
        (Shape::Linear, 0.5),
        (Shape::Square, 0.0),
        (Shape::SlowStartEnd, 0.5),
        (Shape::FastStart, 0.875),
        (Shape::FastEnd, 0.125),
    ] {
        let points = [shaped(0.0, 0.0, shape), pt(2.0, 1.0)];
        assert!(close(value_at(&points, 1.0), half), "{shape:?}: {:?}", value_at(&points, 1.0));
    }
    let s = [shaped(0.0, 0.0, Shape::SlowStartEnd), pt(4.0, 1.0)];
    assert!(value_at(&s, 1.0).is_some_and(|v| v < 0.25));
}

#[test]
fn two_points_at_one_time_are_a_jump() {
    let points = [pt(0.0, 0.0), pt(1.0, 0.0), pt(1.0, 1.0), pt(2.0, 1.0)];
    assert!(close(value_at(&points, 0.999), 0.0));
    assert!(close(value_at(&points, 1.0), 1.0));
    assert!(value_at(&[], 1.0).is_none());
}

#[test]
fn a_bezier_bends_by_its_tension() {
    let bent = |tension| {
        let points = [
            Point {
                tension,
                ..shaped(0.0, 0.0, Shape::Bezier)
            },
            pt(1.0, 1.0),
        ];
        value_at(&points, 0.5).unwrap()
    };
    assert!(close(Some(bent(0.0)), 0.5));
    assert!(bent(-1.0) > 0.5 && bent(1.0) < 0.5);
    assert!(close(Some(bent(1.0)), 0.0625), "f^4 at a half");
}

// ── actions ─────────────────────────────────────────────────────────────

#[test]
fn values_hold_before_the_first_and_after_the_last() {
    let volume = automation().get(e(1)).unwrap().clone();
    assert_eq!((volume.value_at(-1.0), volume.value_at(2.0), volume.value_at(9.0)), (Some(1.0), Some(0.75), Some(0.5)));
}

#[test]
fn add_envelope_on_a_free_target() {
    let added = apply(AddEnvelope {
        envelope: Envelope::new(e(3), Target::Pan(TrackId(1))),
    })
    .unwrap();
    assert_eq!(added.on(&Target::Pan(TrackId(1)).address()).unwrap().id, e(3));
}

#[test]
fn an_envelope_is_retargeted_with_its_points_or_refused() {
    let retargeted = apply(SetEnvelopeTarget { id: e(1), target: Target::Pan(TrackId(1)).into() }).unwrap();
    assert_eq!(retargeted.on(&Target::Pan(TrackId(1)).address()).unwrap().id, e(1));
    assert!(retargeted.on(&Target::Volume(TrackId(1)).address()).is_none(), "the old parameter is free");
    assert_eq!(times(&retargeted, 1), [0.0, 4.0], "its points kept");
    assert_eq!(
        apply(SetEnvelopeTarget { id: e(1), target: Target::Parameter { slot: BlockId(7), index: 3 }.into() }),
        Err(AutomationError::TargetTaken { id: e(2) })
    );
    assert_eq!(apply(SetEnvelopeTarget { id: e(9), target: Target::Pan(TrackId(1)).into() }), Err(AutomationError::NoSuchEnvelope { id: e(9) }));
    // Onto its own target: nothing changes.
    assert_eq!(apply(SetEnvelopeTarget { id: e(1), target: Target::Volume(TrackId(1)).into() }), Ok(automation()));
}

#[test]
fn add_envelope_is_refused_on_a_taken_target_or_id_or_with_bad_points() {
    assert_eq!(
        apply(AddEnvelope {
            envelope: Envelope::new(e(3), Target::Volume(TrackId(1))),
        }),
        Err(AutomationError::TargetTaken { id: e(1) })
    );
    assert_eq!(
        apply(AddEnvelope {
            envelope: Envelope::new(e(1), Target::Pan(TrackId(1))),
        }),
        Err(AutomationError::EnvelopeExists { id: e(1) })
    );
    let backwards = Envelope {
        points: vec![pt(2.0, 0.0), pt(1.0, 0.0)],
        ..Envelope::new(e(3), Target::Pan(TrackId(1)))
    };
    assert_eq!(apply(AddEnvelope { envelope: backwards }), Err(AutomationError::OutOfOrder));
    let too_far = Envelope {
        points: vec![pt(0.0, 2.0)],
        ..Envelope::new(e(3), Target::Pan(TrackId(1)))
    };
    assert_eq!(apply(AddEnvelope { envelope: too_far }), Err(AutomationError::ValueOutOfRange { value: 2.0 }));
}

#[test]
fn remove_envelope() {
    assert!(apply(RemoveEnvelope { id: e(1) }).unwrap().get(e(1)).is_none());
    assert_eq!(apply(RemoveEnvelope { id: e(9) }), Err(AutomationError::NoSuchEnvelope { id: e(9) }));
}

#[test]
fn mode_shown_armed_and_height() {
    let get = |action| apply(action).unwrap().get(e(1)).unwrap().clone();
    assert_eq!(get(SetEnvelopeMode { id: e(1), mode: Mode::Latch }).mode, Mode::Latch);
    assert!(get(ShowEnvelope { id: e(1), visible: true }).visible);
    assert!(get(SetEnvelopeArmed { id: e(1), armed: true }).armed);
    assert_eq!(get(SetLaneHeight { id: e(1), height: Some(60) }).height, Some(60));
    for action in [
        SetEnvelopeMode { id: e(9), mode: Mode::Off },
        ShowEnvelope { id: e(9), visible: true },
        SetEnvelopeArmed { id: e(9), armed: true },
        SetLaneHeight { id: e(9), height: None },
    ] {
        assert_eq!(apply(action.clone()), Err(AutomationError::NoSuchEnvelope { id: e(9) }), "{action:?}");
    }
}

#[test]
fn add_point_goes_in_time_order_after_any_at_its_time() {
    let added = apply(AddPoint { id: e(1), point: pt(2.0, 0.2) }).unwrap();
    assert_eq!(times(&added, 1), [0.0, 2.0, 4.0]);
    let jump = added.apply(&AddPoint { id: e(1), point: pt(2.0, 0.9) }).unwrap();
    assert_eq!(jump.get(e(1)).unwrap().value_at(2.0), Some(0.9), "the later at one time holds");
}

#[test]
fn add_point_is_refused_out_of_range_not_a_time_or_bent_too_far() {
    assert_eq!(apply(AddPoint { id: e(1), point: pt(1.0, 5.0) }), Err(AutomationError::ValueOutOfRange { value: 5.0 }));
    assert_eq!(apply(AddPoint { id: e(2), point: pt(1.0, -0.1) }), Err(AutomationError::ValueOutOfRange { value: -0.1 }));
    assert!(matches!(apply(AddPoint { id: e(1), point: pt(f64::NAN, 0.5) }), Err(AutomationError::NotATime { .. })));
    let bent = Point {
        tension: 3.0,
        ..pt(1.0, 0.5)
    };
    assert_eq!(apply(AddPoint { id: e(1), point: bent }), Err(AutomationError::TensionOutOfRange { tension: 3.0 }));
    assert_eq!(apply(AddPoint { id: e(9), point: pt(1.0, 0.5) }), Err(AutomationError::NoSuchEnvelope { id: e(9) }));
}

#[test]
fn remove_and_set_a_point() {
    assert_eq!(times(&apply(RemovePoint { id: e(1), index: 0 }).unwrap(), 1), [4.0]);
    assert_eq!(apply(RemovePoint { id: e(1), index: 2 }), Err(AutomationError::NoSuchPoint { index: 2 }));
    let moved = apply(SetPoint {
        id: e(1),
        index: 0,
        point: pt(6.0, 0.0),
    })
    .unwrap();
    assert_eq!(times(&moved, 1), [4.0, 6.0]);
    assert_eq!(
        apply(SetPoint {
            id: e(1),
            index: 5,
            point: pt(1.0, 0.0)
        }),
        Err(AutomationError::NoSuchPoint { index: 5 })
    );
    assert_eq!(
        apply(SetPoint {
            id: e(1),
            index: 0,
            point: pt(1.0, -1.0)
        }),
        Err(AutomationError::ValueOutOfRange { value: -1.0 })
    );
}

#[test]
fn write_replaces_what_was_between_its_first_and_last() {
    let written = apply(WritePoints {
        id: e(1),
        points: vec![pt(-1.0, 0.25), pt(1.0, 0.25)],
    })
    .unwrap();
    assert_eq!(times(&written, 1), [-1.0, 1.0, 4.0]);
    assert_eq!(
        apply(WritePoints {
            id: e(1),
            points: vec![pt(2.0, 0.0), pt(1.0, 0.0)]
        }),
        Err(AutomationError::OutOfOrder)
    );
    assert_eq!(
        apply(WritePoints {
            id: e(9),
            points: vec![]
        }),
        Err(AutomationError::NoSuchEnvelope { id: e(9) })
    );
}

#[test]
fn clear_deletes_a_stretch_or_everything() {
    assert_eq!(
        times(
            &apply(ClearPoints {
                id: e(1),
                from: Some(3.0),
                to: Some(5.0)
            })
            .unwrap(),
            1
        ),
        [0.0]
    );
    assert!(times(&apply(ClearPoints { id: e(1), from: None, to: None }).unwrap(), 1).is_empty());
    assert_eq!(
        apply(ClearPoints {
            id: e(1),
            from: Some(5.0),
            to: Some(3.0)
        }),
        Err(AutomationError::BackwardsRange { from: 5.0, to: 3.0 })
    );
    assert_eq!(
        apply(ClearPoints {
            id: e(9),
            from: None,
            to: None
        }),
        Err(AutomationError::NoSuchEnvelope { id: e(9) })
    );
}

#[test]
fn from_envelopes_sorts_tidies_and_keeps_one_per_target() {
    let tidy = Automation::from_envelopes([
        Envelope {
            points: vec![pt(3.0, 9.0), pt(f64::NAN, 0.0), pt(1.0, -1.0)],
            ..Envelope::new(e(1), Target::Mute(TrackId(1)))
        },
        Envelope::new(e(2), Target::Mute(TrackId(1))),
        Envelope::new(e(1), Target::Pan(TrackId(1))),
    ]);
    assert_eq!(tidy.envelopes().len(), 1);
    assert_eq!(tidy.get(e(1)).unwrap().points, [pt(1.0, 0.0), pt(3.0, 1.0)]);
    let without = automation().retain_targets(|target| track_of(target) != Some(TrackId(1)));
    assert_eq!(without.envelopes().len(), 1);
}

#[test]
fn json_round_trips() {
    let json = serde_json::to_string(&automation()).unwrap();
    assert_eq!(serde_json::from_str::<Automation>(&json).unwrap(), automation());
    let action: AutomationAction =
        serde_json::from_str(r#"{"action": "add_point", "id": 4, "point": {"at": 12.5, "value": 0.5}}"#).unwrap();
    assert_eq!(action, AddPoint { id: e(4), point: pt(12.5, 0.5) });
    let target: Target = serde_json::from_str(r#"{"parameter": {"slot": 7, "index": 3}}"#).unwrap();
    assert_eq!(target, Target::Parameter { slot: BlockId(7), index: 3 });
    for shape in [Shape::Linear, Shape::Square, Shape::SlowStartEnd, Shape::FastStart, Shape::FastEnd, Shape::Bezier] {
        assert_eq!(Shape::from_reaper(shape.to_reaper()), shape);
    }
}

mod address {
    use parameters::{Address, Holder};

    use super::*;

    fn every_kind() -> Vec<Target> {
        let (t, s, i) = (TrackId(1), routing::SendId(2), ItemId(3));
        vec![
            Target::Volume(t),
            Target::VolumePreFx(t),
            Target::Pan(t),
            Target::PanPreFx(t),
            Target::Width(t),
            Target::WidthPreFx(t),
            Target::Mute(t),
            Target::SendVolume(s),
            Target::SendPan(s),
            Target::SendMute(s),
            Target::ItemVolume(i),
            Target::ItemPan(i),
            Target::ItemMute(i),
            Target::ItemPitch(i),
            Target::TakeVolume { item: i, lane: comping::LaneId(5) },
            Target::MasterVolume,
            Target::MasterPan,
            Target::Parameter { slot: BlockId(7), index: 3 },
            Target::Other { track: t, name: "TRIMENV".into() },
            Target::Other { track: t, name: "volume".into() },
        ]
    }

    #[test]
    fn every_target_is_an_address_and_back() {
        for target in every_kind() {
            assert_eq!(Target::from_address(&target.address()), Some(target.clone()), "{target:?}");
        }
        assert_eq!(Target::Volume(TrackId(1)).address(), Address::new(Holder::Track(1), "volume"));
        assert_eq!(Target::Parameter { slot: BlockId(7), index: 3 }.address(), Address::new(Holder::Slot(7), 3));
        let take = Target::TakeVolume { item: ItemId(10), lane: comping::LaneId(5) };
        assert_eq!(take.address(), Address::new(Holder::Take { item: 10, lane: 5 }, "volume"));
        assert_eq!((take.range(), take.neutral(), take.track()), ((0.0, MAX_GAIN), 1.0, None));
    }

    #[test]
    fn an_address_no_envelope_moves_is_none() {
        assert_eq!(Target::from_address(&Address::new(Holder::Track(1), 3)), None);
        assert_eq!(Target::from_address(&Address::new(Holder::Track(1), "Main|7|3")), None);
        assert_eq!(Target::from_address(&Address::new(Holder::Master, "width")), None);
        assert_eq!(Target::from_address(&Address::new(Holder::Slot(7), "gain")), None);
    }
}

#[test]
fn an_envelope_saved_with_a_target_loads_and_is_saved_with_its_address() {
    let old: Envelope = serde_json::from_str(r#"{"id": 1, "target": {"volume": 2}, "points": [{"at": 0, "value": 0.5}]}"#).unwrap();
    assert_eq!(old.target, Target::Volume(TrackId(2)).address());
    let parameter: Envelope = serde_json::from_str(r#"{"id": 2, "target": {"parameter": {"slot": 7, "index": 3}}}"#).unwrap();
    assert_eq!(parameter.target, Target::Parameter { slot: BlockId(7), index: 3 }.address());
    let saved = serde_json::to_value(&old).unwrap();
    assert_eq!(saved["target"], serde_json::json!({"holder": {"track": 2}, "parameter": "volume"}));
    assert_eq!(serde_json::from_value::<Envelope>(saved).unwrap(), old);
    let retarget: AutomationAction = serde_json::from_str(r#"{"action": "set_envelope_target", "id": 1, "target": {"pan": 2}}"#).unwrap();
    assert_eq!(retarget, SetEnvelopeTarget { id: e(1), target: Target::Pan(TrackId(2)).address() });
    assert_eq!((range(&old.target), neutral(&old.target), track_of(&old.target)), (Target::Volume(TrackId(2)).range(), 1.0, Some(TrackId(2))));
}
