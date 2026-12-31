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
        Envelope::new(
            e(2),
            Target::Parameter {
                slot: BlockId(7),
                index: 3,
            },
        ),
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
    // REAPER 7's bezier at a tension of 0.5, half way: 0.15621 (curve::bezier).
    assert!((bent(0.5) - 0.15621).abs() < 2e-5, "REAPER's bezier at a half");
}

// ── actions ─────────────────────────────────────────────────────────────

#[test]
fn values_hold_before_the_first_and_after_the_last() {
    let volume = automation().get(e(1)).unwrap().clone();
    assert_eq!(
        (volume.value_at(-1.0), volume.value_at(2.0), volume.value_at(9.0)),
        (Some(1.0), Some(0.75), Some(0.5))
    );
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
    let retargeted = apply(RemapEnvelope {
        id: e(1),
        to: Target::Pan(TrackId(1)).into(),
    })
    .unwrap();
    assert_eq!(retargeted.on(&Target::Pan(TrackId(1)).address()).unwrap().id, e(1));
    assert!(
        retargeted.on(&Target::Volume(TrackId(1)).address()).is_none(),
        "the old parameter is free"
    );
    assert_eq!(times(&retargeted, 1), [0.0, 4.0], "its points kept");
    assert_eq!(
        apply(RemapEnvelope {
            id: e(1),
            to: Target::Parameter {
                slot: BlockId(7),
                index: 3
            }
            .into()
        }),
        Err(AutomationError::TargetTaken { id: e(2) })
    );
    assert_eq!(
        apply(RemapEnvelope {
            id: e(9),
            to: Target::Pan(TrackId(1)).into()
        }),
        Err(AutomationError::NoSuchEnvelope { id: e(9) })
    );
    // Onto its own target: nothing changes.
    assert_eq!(
        apply(RemapEnvelope {
            id: e(1),
            to: Target::Volume(TrackId(1)).into()
        }),
        Ok(automation())
    );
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
    assert_eq!(
        apply(AddEnvelope { envelope: too_far }),
        Err(AutomationError::ValueOutOfRange { value: 2.0 })
    );
}

#[test]
fn remove_envelope() {
    assert!(apply(RemoveEnvelope { id: e(1) }).unwrap().get(e(1)).is_none());
    assert_eq!(
        apply(RemoveEnvelope { id: e(9) }),
        Err(AutomationError::NoSuchEnvelope { id: e(9) })
    );
}

#[test]
fn mode_shown_armed_and_height() {
    let get = |action| apply(action).unwrap().get(e(1)).unwrap().clone();
    // The old per-envelope form sets the track's mode.
    let latched = apply(SetEnvelopeMode {
        id: e(1),
        mode: Mode::Latch,
    })
    .unwrap();
    assert_eq!(latched.mode_of(ModeOwner::Track(TrackId(1))), Mode::Latch);
    assert!(!latched.get(e(1)).unwrap().bypassed);
    assert!(get(ShowEnvelope { id: e(1), visible: true }).visible);
    assert!(get(SetEnvelopeArmed { id: e(1), armed: true }).armed);
    assert_eq!(
        get(SetLaneHeight {
            id: e(1),
            height: Some(60)
        })
        .height,
        Some(60)
    );
    for action in [
        SetEnvelopeMode { id: e(9), mode: Mode::Off },
        ShowEnvelope { id: e(9), visible: true },
        SetEnvelopeArmed { id: e(9), armed: true },
        SetLaneHeight { id: e(9), height: None },
    ] {
        assert_eq!(
            apply(action.clone()),
            Err(AutomationError::NoSuchEnvelope { id: e(9) }),
            "{action:?}"
        );
    }
}

#[test]
fn add_point_goes_in_time_order_after_any_at_its_time() {
    let added = apply(AddPoint {
        id: e(1),
        point: pt(2.0, 0.2),
    })
    .unwrap();
    assert_eq!(times(&added, 1), [0.0, 2.0, 4.0]);
    let jump = added
        .apply(&AddPoint {
            id: e(1),
            point: pt(2.0, 0.9),
        })
        .unwrap();
    assert_eq!(jump.get(e(1)).unwrap().value_at(2.0), Some(0.9), "the later at one time holds");
}

#[test]
fn add_point_is_refused_out_of_range_not_a_time_or_bent_too_far() {
    assert_eq!(
        apply(AddPoint {
            id: e(1),
            point: pt(1.0, 5.0)
        }),
        Err(AutomationError::ValueOutOfRange { value: 5.0 })
    );
    assert_eq!(
        apply(AddPoint {
            id: e(2),
            point: pt(1.0, -0.1)
        }),
        Err(AutomationError::ValueOutOfRange { value: -0.1 })
    );
    assert!(matches!(
        apply(AddPoint {
            id: e(1),
            point: pt(f64::NAN, 0.5)
        }),
        Err(AutomationError::NotATime { .. })
    ));
    let bent = Point {
        tension: 3.0,
        ..pt(1.0, 0.5)
    };
    assert_eq!(
        apply(AddPoint { id: e(1), point: bent }),
        Err(AutomationError::TensionOutOfRange { tension: 3.0 })
    );
    assert_eq!(
        apply(AddPoint {
            id: e(9),
            point: pt(1.0, 0.5)
        }),
        Err(AutomationError::NoSuchEnvelope { id: e(9) })
    );
}

#[test]
fn remove_and_set_a_point() {
    assert_eq!(times(&apply(RemovePoint { id: e(1), index: 0 }).unwrap(), 1), [4.0]);
    assert_eq!(
        apply(RemovePoint { id: e(1), index: 2 }),
        Err(AutomationError::NoSuchPoint { index: 2 })
    );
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
        apply(WritePoints { id: e(9), points: vec![] }),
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
    assert!(
        times(
            &apply(ClearPoints {
                id: e(1),
                from: None,
                to: None
            })
            .unwrap(),
            1
        )
        .is_empty()
    );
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
    assert_eq!(
        action,
        AddPoint {
            id: e(4),
            point: pt(12.5, 0.5)
        }
    );
    let target: Target = serde_json::from_str(r#"{"parameter": {"slot": 7, "index": 3}}"#).unwrap();
    assert_eq!(
        target,
        Target::Parameter {
            slot: BlockId(7),
            index: 3
        }
    );
    for shape in [
        Shape::Linear,
        Shape::Square,
        Shape::SlowStartEnd,
        Shape::FastStart,
        Shape::FastEnd,
        Shape::Bezier,
    ] {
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
            Target::TakeVolume {
                item: i,
                lane: comping::LaneId(5),
            },
            Target::MasterVolume,
            Target::MasterPan,
            Target::Parameter {
                slot: BlockId(7),
                index: 3,
            },
            Target::Other {
                track: t,
                name: "TRIMENV".into(),
            },
            Target::Other {
                track: t,
                name: "volume".into(),
            },
        ]
    }

    #[test]
    fn every_target_is_an_address_and_back() {
        for target in every_kind() {
            assert_eq!(Target::from_address(&target.address()), Some(target.clone()), "{target:?}");
        }
        assert_eq!(Target::Volume(TrackId(1)).address(), Address::new(Holder::Track(1), "volume"));
        assert_eq!(
            Target::Parameter {
                slot: BlockId(7),
                index: 3
            }
            .address(),
            Address::new(Holder::Slot(7), 3)
        );
        let take = Target::TakeVolume {
            item: ItemId(10),
            lane: comping::LaneId(5),
        };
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
    assert_eq!(
        parameter.target,
        Target::Parameter {
            slot: BlockId(7),
            index: 3
        }
        .address()
    );
    let saved = serde_json::to_value(&old).unwrap();
    assert_eq!(saved["target"], serde_json::json!({"holder": {"track": 2}, "parameter": "volume"}));
    assert_eq!(serde_json::from_value::<Envelope>(saved).unwrap(), old);
    let retarget: AutomationAction = serde_json::from_str(r#"{"action": "set_envelope_target", "id": 1, "target": {"pan": 2}}"#).unwrap();
    assert_eq!(
        retarget,
        RemapEnvelope {
            id: e(1),
            to: Target::Pan(TrackId(2)).address()
        }
    );
    assert_eq!(
        (range(&old.target), neutral(&old.target), track_of(&old.target)),
        (Target::Volume(TrackId(2)).range(), 1.0, Some(TrackId(2)))
    );
}

// ── one address for everything automatable (automation 01, #1085) ───────

mod addresses {
    use super::*;
    use parameters::{Address, Holder, Parameter, ParameterId, Taper, Unit, names, strip};

    fn add(address: Address) -> Result<Automation, AutomationError> {
        apply(AddEnvelope {
            envelope: Envelope {
                points: vec![pt(0.0, 0.25), pt(1.0, 0.75)],
                ..Envelope::new(e(9), address)
            },
        })
    }

    #[test]
    fn a_named_parameter_can_be_automated() {
        // A built-in's parameter by name, a block inside a signal chain by
        // its path, a chain's macro knob, a hosted plug-in's stable id.
        for parameter in [
            ParameterId::name("threshold"),
            ParameterId::name("Main|amp.1|gain"),
            names::macro_knob(3),
            ParameterId::Number(0x4a11),
        ] {
            let address = Address::new(Holder::Slot(7), parameter.clone());
            let added = add(address.clone()).unwrap_or_else(|why| panic!("{parameter:?}: {why}"));
            assert_eq!(added.on(&address).unwrap().id, e(9));
        }
    }

    #[test]
    fn a_lighting_control_and_the_project_take_envelopes_of_normalized_values() {
        for holder in [Holder::Lighting, Holder::Video, Holder::Project] {
            let address = Address::new(holder, "busk/1/effect");
            assert_eq!(range(&address), (0.0, 1.0));
            assert!(add(address).is_ok(), "{holder:?}");
        }
        assert_eq!(
            add(Address::new(Holder::Lighting, "busk/1/level")).and_then(|a| a.apply(&AddPoint {
                id: e(9),
                point: pt(2.0, 1.5)
            })),
            Err(AutomationError::ValueOutOfRange { value: 1.5 })
        );
    }

    #[test]
    fn a_strip_takes_only_its_own_parameters() {
        for address in [
            Address::new(Holder::Track(1), "cutoff"),
            Address::new(Holder::Track(1), 3),
            Address::new(Holder::Take { item: 1, lane: 1 }, strip::PAN),
            Address::new(Holder::Track(1), strip::PITCH),
        ] {
            assert_eq!(add(address.clone()), Err(AutomationError::NotAutomatable), "{address:?}");
        }
        // A REAPER envelope kept by its chunk's name is taken, unbounded.
        let kept = Address::new(Holder::Track(1), "other/PLAYRATEENV");
        assert!(add(kept.clone()).is_ok());
        assert_eq!(range(&kept), (f64::MIN, f64::MAX));
        // Remapping onto a form no strip has is refused the same way.
        assert_eq!(
            apply(RemapEnvelope {
                id: e(1),
                to: Address::new(Holder::Send(1), strip::WIDTH)
            }),
            Err(AutomationError::NotAutomatable)
        );
    }

    #[test]
    fn ranges_and_rests_come_from_the_strips_descriptions() {
        assert_eq!(range(&Address::new(Holder::Track(1), strip::VOLUME)), (0.0, MAX_GAIN));
        assert_eq!(range(&Address::new(Holder::Master, strip::PAN)), (-1.0, 1.0));
        assert_eq!(range(&Address::new(Holder::Item(1), strip::PITCH)), (-48.0, 48.0));
        assert_eq!(range(&Address::new(Holder::Track(1), strip::TRIM_VOLUME)), (0.0, MAX_GAIN));
        assert_eq!(neutral(&Address::new(Holder::Send(1), strip::VOLUME)), 1.0);
        assert_eq!(neutral(&Address::new(Holder::Track(1), strip::WIDTH)), 1.0);
        assert_eq!(neutral(&Address::new(Holder::Track(1), strip::MUTE)), 0.0);
    }

    #[test]
    fn typed_text_in_the_parameters_unit_becomes_a_point_value() {
        let volume = Address::new(Holder::Track(1), strip::VOLUME);
        let described = strip::describe(Holder::Track(1), strip::VOLUME).unwrap();
        assert!(close(point_value(&volume, &described, "-6 dB").ok(), 0.501_187_233_627_272_2));

        let cutoff = Address::new(Holder::Slot(7), "cutoff");
        let hertz = Parameter::new("cutoff", "Cutoff", Unit::Hertz, 20.0, 20_000.0, 1000.0).with_taper(Taper::Logarithmic);
        // 2.5 kHz along a logarithmic 20 Hz to 20 kHz: ln(125)/ln(1000).
        assert!(close(point_value(&cutoff, &hertz, "2.5 kHz").ok(), 0.698_970_004_336_018_8));

        let mix = Address::new(Holder::Slot(7), "mix");
        let percent = Parameter::new("mix", "Mix", Unit::Percent, 0.0, 1.0, 1.0);
        assert!(close(point_value(&mix, &percent, "30 %").ok(), 0.3));

        assert_eq!(point_value(&mix, &percent, "loud"), Err(AutomationError::Unreadable));
        let fixed = Parameter {
            automatable: false,
            ..percent
        };
        assert_eq!(point_value(&mix, &fixed, "30 %"), Err(AutomationError::NotAutomatable));
    }

    #[test]
    fn remap_reads_its_old_name_and_writes_its_new_one() {
        let to = Address::new(Holder::Slot(7), "cutoff");
        let action = RemapEnvelope { id: e(2), to: to.clone() };
        let json = serde_json::to_string(&action).unwrap();
        assert_eq!(
            json,
            r#"{"action":"remap_envelope","id":2,"to":{"holder":{"slot":7},"parameter":"cutoff"}}"#
        );
        assert_eq!(serde_json::from_str::<AutomationAction>(&json).unwrap(), action);
        let moved = apply(action).unwrap();
        assert_eq!(moved.on(&to).unwrap().id, e(2), "its points kept, now on the named parameter");
    }
}

// ── the envelope completed (automation 02, #1086) ────────────────────────

mod completed {
    use super::*;
    use parameters::{Address, Holder};
    use tempo_map::TempoMap;

    fn ids(automation: &Automation, id: u64) -> Vec<u64> {
        automation.get(e(id)).unwrap().point_ids.iter().map(|point| point.0).collect()
    }

    #[test]
    fn points_are_numbered_from_one_when_added_and_each_new_point_gets_the_next_id() {
        let start = automation();
        assert_eq!(ids(&start, 1), [1, 2]);
        let added = start
            .apply(&AddPoint {
                id: e(1),
                point: pt(2.0, 0.8),
            })
            .unwrap();
        assert_eq!(ids(&added, 1), [1, 3, 2], "in time order, the new one third");
        let deleted = added
            .apply(&DeletePoint {
                id: e(1),
                point: PointId(3),
            })
            .unwrap();
        let again = deleted
            .apply(&AddPoint {
                id: e(1),
                point: pt(3.0, 0.6),
            })
            .unwrap();
        assert_eq!(
            ids(&again, 1),
            [1, 3, 2],
            "a deleted point's id may be used again only once it's gone"
        );
    }

    #[test]
    fn a_point_keeps_its_id_through_a_move_past_its_neighbour() {
        let moved = automation()
            .apply(&MovePoint {
                id: e(1),
                point: PointId(1),
                to: pt(6.0, 0.2),
            })
            .unwrap();
        let envelope = moved.get(e(1)).unwrap();
        assert_eq!(times(&moved, 1), [4.0, 6.0]);
        assert_eq!(ids(&moved, 1), [2, 1]);
        assert_eq!(
            envelope.identified().map(|(id, point)| (id.0, point.value)).collect::<Vec<_>>(),
            [(2, 0.5), (1, 0.2)]
        );
        // The index form keeps the id too.
        let by_index = automation()
            .apply(&SetPoint {
                id: e(1),
                index: 0,
                point: pt(6.0, 0.2),
            })
            .unwrap();
        assert_eq!(ids(&by_index, 1), [2, 1]);
    }

    #[test]
    fn a_point_placed_under_an_id_keeps_it_and_a_taken_id_is_refused() {
        let placed = automation()
            .apply(&PlacePoint {
                id: e(1),
                point_id: PointId(7),
                point: pt(2.0, 0.7),
            })
            .unwrap();
        assert_eq!(ids(&placed, 1), [1, 7, 2]);
        assert_eq!(placed.get(e(1)).unwrap().next_point_id(), PointId(8));
        assert_eq!(
            apply(PlacePoint {
                id: e(1),
                point_id: PointId(2),
                point: pt(2.0, 0.7)
            }),
            Err(AutomationError::PointIdTaken { point: PointId(2) })
        );
    }

    #[test]
    fn a_point_named_by_an_id_it_doesnt_have_is_refused() {
        for action in [
            MovePoint {
                id: e(1),
                point: PointId(9),
                to: pt(1.0, 0.5),
            },
            DeletePoint {
                id: e(1),
                point: PointId(9),
            },
        ] {
            assert_eq!(apply(action), Err(AutomationError::NoSuchPointId { point: PointId(9) }));
        }
        assert_eq!(
            apply(MovePoint {
                id: e(1),
                point: PointId(1),
                to: pt(1.0, 9.0)
            }),
            Err(AutomationError::ValueOutOfRange { value: 9.0 })
        );
        let mismatched = Envelope {
            points: vec![pt(0.0, 0.1), pt(1.0, 0.2)],
            point_ids: vec![PointId(4), PointId(4)],
            ..Envelope::new(e(5), Target::Pan(TrackId(4)))
        };
        assert_eq!(apply(AddEnvelope { envelope: mismatched }), Err(AutomationError::PointIdsDontMatch));
    }

    #[test]
    fn writing_points_gives_each_new_point_an_id_and_keeps_the_rest() {
        let written = apply(WritePoints {
            id: e(1),
            points: vec![pt(1.0, 0.9), pt(2.0, 0.8)],
        })
        .unwrap();
        assert_eq!(times(&written, 1), [0.0, 1.0, 2.0, 4.0]);
        assert_eq!(ids(&written, 1), [1, 3, 4, 2]);
    }

    #[test]
    fn a_beats_envelope_follows_a_tempo_change_and_a_seconds_envelope_does_not() {
        let slow = TempoMap::constant(60.0, tempo_map::TimeSignature::COMMON);
        let fast = TempoMap::constant(120.0, tempo_map::TimeSignature::COMMON);
        let at_beat_four = Envelope {
            points: vec![pt(4.0, 0.5)],
            time: EnvelopeTime::Beats,
            ..Envelope::new(e(1), Target::Volume(TrackId(1)))
        };
        let at_four_seconds = Envelope {
            time: EnvelopeTime::Seconds,
            ..at_beat_four.clone()
        };
        assert_eq!(at_beat_four.points_in_seconds(&slow)[0].at, 4.0);
        assert_eq!(at_beat_four.points_in_seconds(&fast)[0].at, 2.0, "beat 4 at 120 bpm is 2 s");
        assert_eq!(at_four_seconds.points_in_seconds(&slow)[0].at, 4.0);
        assert_eq!(at_four_seconds.points_in_seconds(&fast)[0].at, 4.0);
        // Converting keeps the curve where it was, both ways.
        let to_beats = automation()
            .apply(&SetEnvelopeTime {
                id: e(1),
                time: EnvelopeTime::Beats,
                tempo: fast.clone(),
            })
            .unwrap();
        assert_eq!(times(&to_beats, 1), [0.0, 8.0]);
        let back = to_beats
            .apply(&SetEnvelopeTime {
                id: e(1),
                time: EnvelopeTime::Seconds,
                tempo: fast,
            })
            .unwrap();
        assert_eq!(times(&back, 1), [0.0, 4.0]);
        assert_eq!(EnvelopeTime::following(::timebase::Timebase::Time), EnvelopeTime::Seconds);
        assert_eq!(EnvelopeTime::following(::timebase::Timebase::BeatsPosition), EnvelopeTime::Beats);
    }

    #[test]
    fn a_track_mode_reads_for_every_envelope_and_arm_picks_which_are_written() {
        let start = automation();
        assert_eq!(start.mode_of(ModeOwner::Track(TrackId(1))), Mode::TrimRead, "trim-read until set");
        let latched = start
            .apply(&SetTrackMode {
                owner: ModeOwner::Track(TrackId(1)),
                mode: Mode::Latch,
            })
            .unwrap();
        assert_eq!(latched.mode_of(ModeOwner::Track(TrackId(1))), Mode::Latch);
        assert_eq!(latched.mode_of(ModeOwner::Track(TrackId(2))), Mode::TrimRead);
        assert_eq!(latched.mode_of(ModeOwner::Master), Mode::TrimRead);
        let armed = latched.apply(&SetEnvelopeArmed { id: e(1), armed: true }).unwrap();
        assert!(armed.get(e(1)).unwrap().armed && !armed.get(e(2)).unwrap().armed);
        // Back to the default leaves nothing saved.
        let reset = latched
            .apply(&SetTrackMode {
                owner: ModeOwner::Track(TrackId(1)),
                mode: Mode::TrimRead,
            })
            .unwrap();
        assert_eq!(reset.modes(), &TrackModes::default());
        // An effect's envelope has no track by itself: the old form is refused for it.
        assert_eq!(
            apply(SetEnvelopeMode {
                id: e(2),
                mode: Mode::Read
            }),
            Err(AutomationError::NoTrackMode)
        );
        assert!(
            apply(SetEnvelopeMode { id: e(2), mode: Mode::Off })
                .unwrap()
                .get(e(2))
                .unwrap()
                .bypassed
        );
    }

    #[test]
    fn a_bypassed_envelope_keeps_its_points() {
        let bypassed = apply(SetEnvelopeBypassed { id: e(1), bypassed: true }).unwrap();
        let envelope = bypassed.get(e(1)).unwrap();
        assert!(envelope.bypassed);
        assert_eq!(envelope.points, automation().get(e(1)).unwrap().points);
        assert!(
            !bypassed
                .apply(&SetEnvelopeBypassed { id: e(1), bypassed: false })
                .unwrap()
                .get(e(1))
                .unwrap()
                .bypassed
        );
    }

    #[test]
    fn placement_shape_colour_and_order_are_the_envelopes() {
        let get = |action| apply(action).unwrap().get(e(1)).unwrap().clone();
        assert_eq!(
            get(SetEnvelopePlacement {
                id: e(1),
                placement: Placement::OverMedia
            })
            .placement,
            Placement::OverMedia
        );
        assert_eq!(
            get(SetDefaultShape {
                id: e(1),
                shape: Shape::Square
            })
            .default_shape,
            Shape::Square
        );
        assert_eq!(
            get(SetEnvelopeScaling {
                id: e(1),
                scaling: curve::Scaling::Fader
            })
            .scaling,
            curve::Scaling::Fader
        );
        assert_eq!(
            get(SetEnvelopeColour {
                id: e(1),
                colour: Some(0xff8800)
            })
            .colour,
            Some(0xff8800)
        );
        assert_eq!(get(SetEnvelopeOrder { id: e(1), order: 3 }).order, 3);
        assert_eq!(
            apply(SetEnvelopeOrder { id: e(9), order: 0 }),
            Err(AutomationError::NoSuchEnvelope { id: e(9) })
        );
        for action in [
            SetEnvelopeBypassed { id: e(9), bypassed: true },
            SetEnvelopePlacement {
                id: e(9),
                placement: Placement::Lane,
            },
            SetDefaultShape {
                id: e(9),
                shape: Shape::Linear,
            },
            SetEnvelopeScaling {
                id: e(9),
                scaling: curve::Scaling::Fader,
            },
            SetEnvelopeColour { id: e(9), colour: None },
        ] {
            assert_eq!(
                apply(action.clone()),
                Err(AutomationError::NoSuchEnvelope { id: e(9) }),
                "{action:?}"
            );
        }
    }

    #[test]
    fn an_old_save_with_per_envelope_modes_loads() {
        // Saved before point ids and track modes: three of track 1's
        // envelopes, two in read and one in latch, and one saved off.
        let saved = r#"[
            {"id": 1, "target": {"volume": 1}, "points": [{"at": 1, "value": 1}, {"at": 0, "value": 0.5}], "mode": "read"},
            {"id": 2, "target": {"pan": 1}, "mode": "latch"},
            {"id": 3, "target": {"width": 1}, "mode": "read"},
            {"id": 4, "target": {"mute": 1}, "mode": "off"},
            {"id": 5, "target": {"parameter": {"slot": 7, "index": 3}}, "mode": "off"}
        ]"#;
        let automation: Automation = serde_json::from_str(saved).unwrap();
        assert_eq!(automation.mode_of(ModeOwner::Track(TrackId(1))), Mode::Read, "the most frequent");
        assert!(automation.get(e(4)).unwrap().bypassed && automation.get(e(5)).unwrap().bypassed);
        assert!(!automation.get(e(1)).unwrap().bypassed);
        let first = automation.get(e(1)).unwrap();
        assert_eq!(first.points.iter().map(|point| point.at).collect::<Vec<_>>(), [0.0, 1.0]);
        assert_eq!(ids(&automation, 1), [1, 2], "numbered in time order");
        // Written back, it is the new form, with no per-envelope mode.
        let json = serde_json::to_string(&automation).unwrap();
        assert!(
            json.starts_with(r#"{"envelopes":["#) && json.contains(r#""modes":[{"owner":{"track":1},"mode":"read"}]"#),
            "{json}"
        );
        assert!(!json.contains(r#""mode":"off""#));
        assert_eq!(serde_json::from_str::<Automation>(&json).unwrap(), automation);
    }

    #[test]
    fn modes_of_removed_tracks_go_with_them() {
        let latched = automation()
            .apply(&SetTrackMode {
                owner: ModeOwner::Track(TrackId(3)),
                mode: Mode::Write,
            })
            .unwrap();
        let without = latched.retain_targets(|address| address.holder != Holder::Track(3));
        assert_eq!(without.mode_of(ModeOwner::Track(TrackId(3))), Mode::TrimRead);
        let _ = Address::new(Holder::Master, "volume");
    }
}

#[test]
fn an_envelope_added_with_an_old_mode_sets_its_tracks_mode_or_is_bypassed() {
    let read: AutomationAction =
        serde_json::from_str(r#"{"action": "add_envelope", "envelope": {"id": 3, "target": {"pan": 1}, "mode": "read"}}"#).unwrap();
    let added = automation().apply(&read).unwrap();
    assert_eq!(added.mode_of(ModeOwner::Track(TrackId(1))), Mode::Read);
    assert_eq!(added.get(e(3)).unwrap().saved_mode, None, "never kept on the envelope");
    let off: AutomationAction =
        serde_json::from_str(r#"{"action": "add_envelope", "envelope": {"id": 3, "target": {"pan": 1}, "mode": "off"}}"#).unwrap();
    let bypassed = automation().apply(&off).unwrap();
    assert!(bypassed.get(e(3)).unwrap().bypassed);
    assert_eq!(bypassed.mode_of(ModeOwner::Track(TrackId(1))), Mode::TrimRead);
}

// ── editing as actions (automation 03, #1087) ────────────────────────────

mod editing {
    use super::*;
    use crate::edits::{Convert, Pivot, PointSet, Span, to_space};
    use parameters::{Address, Holder, strip};

    /// Track 1's pan (3): five points, and its volume (1) as in `automation`.
    fn panned() -> Automation {
        automation()
            .apply(&AddEnvelope {
                envelope: Envelope {
                    points: vec![pt(0.0, 0.0), pt(1.0, 0.5), pt(2.0, -0.5), pt(3.0, 0.25), pt(4.0, 0.0)],
                    ..Envelope::new(e(3), Target::Pan(TrackId(1)))
                },
            })
            .unwrap()
    }

    fn set(envelope: u64, ids: &[u64]) -> PointSet {
        PointSet {
            envelope: e(envelope),
            ids: ids.iter().map(|id| PointId(*id)).collect(),
        }
    }

    fn ids(automation: &Automation, id: u64) -> Vec<u64> {
        automation.get(e(id)).unwrap().point_ids.iter().map(|point| point.0).collect()
    }

    fn values(automation: &Automation, id: u64) -> Vec<f64> {
        automation.get(e(id)).unwrap().points.iter().map(|point| point.value).collect()
    }

    fn near(a: &[f64], b: &[f64]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9)
    }

    #[test]
    fn move_points_moves_time_and_value_and_passes_neighbours() {
        let moved = panned()
            .apply(&MovePoints {
                set: set(3, &[2]),
                by_time: 1.5,
                by_value: 0.25,
            })
            .unwrap();
        assert_eq!(times(&moved, 3), [0.0, 2.0, 2.5, 3.0, 4.0]);
        assert_eq!(ids(&moved, 3), [1, 3, 2, 4, 5], "point 2 passed point 3 and kept its id");
        assert_eq!(moved.get(e(3)).unwrap().points[2].value, 0.75);
    }

    #[test]
    fn a_volume_moves_in_decibels() {
        // Volume 1: 1.0 (0 dB) and 0.5 (−6.02 dB); +6 dB on both.
        let louder = automation()
            .apply(&MovePoints {
                set: set(1, &[1, 2]),
                by_time: 0.0,
                by_value: 6.0,
            })
            .unwrap();
        let db: Vec<f64> = values(&louder, 1)
            .iter()
            .map(|v| to_space(&Target::Volume(TrackId(1)).address(), *v))
            .collect();
        assert!((db[0] - 6.0).abs() < 1e-6 && (db[1] - (6.0 - 6.020_599_913)).abs() < 1e-6, "{db:?}");
        // Past the most a strip takes: held at it.
        let loudest = automation()
            .apply(&OffsetPoints {
                set: set(1, &[1]),
                by: 40.0,
            })
            .unwrap();
        assert_eq!(values(&loudest, 1)[0], MAX_GAIN);
    }

    #[test]
    fn stretch_maps_times_from_one_span_onto_another() {
        let stretched = panned()
            .apply(&StretchPoints {
                set: set(3, &[2, 3, 4]),
                span: Span { from: 1.0, to: 3.0 },
                to: Span { from: 1.0, to: 5.0 },
            })
            .unwrap();
        assert_eq!(times(&stretched, 3), [0.0, 1.0, 3.0, 4.0, 5.0]);
        assert_eq!(
            panned().apply(&StretchPoints {
                set: set(3, &[2]),
                span: Span { from: 3.0, to: 1.0 },
                to: Span { from: 0.0, to: 1.0 }
            }),
            Err(AutomationError::BackwardsRange { from: 3.0, to: 1.0 })
        );
    }

    #[test]
    fn scale_by_two_then_half_is_the_identity() {
        for pivot in [
            Pivot::Min,
            Pivot::Max,
            Pivot::Centre,
            Pivot::Value(0.1),
            Pivot::FirstPoint,
            Pivot::LastPoint,
        ] {
            let scaled = panned()
                .apply(&ScalePoints {
                    set: set(3, &[2, 3, 4]),
                    factor: 0.5,
                    pivot,
                })
                .unwrap();
            let back = scaled
                .apply(&ScalePoints {
                    set: set(3, &[2, 3, 4]),
                    factor: 2.0,
                    pivot,
                })
                .unwrap();
            assert!(near(&values(&back, 3), &values(&panned(), 3)), "{pivot:?}: {:?}", values(&back, 3));
        }
        let halved = panned()
            .apply(&ScalePoints {
                set: set(3, &[2, 3]),
                factor: 0.5,
                pivot: Pivot::Value(0.0),
            })
            .unwrap();
        assert!(near(&values(&halved, 3), &[0.0, 0.25, -0.25, 0.25, 0.0]));
    }

    #[test]
    fn offset_compress_and_tilt() {
        let offset = panned()
            .apply(&OffsetPoints {
                set: set(3, &[1, 5]),
                by: 0.5,
            })
            .unwrap();
        assert!(near(&values(&offset, 3), &[0.5, 0.5, -0.5, 0.25, 0.5]));
        let compressed = panned()
            .apply(&CompressPoints {
                set: set(3, &[2, 3]),
                ratio: 2.0,
                pivot: Pivot::Centre,
            })
            .unwrap();
        assert!(near(&values(&compressed, 3), &[0.0, 0.25, -0.25, 0.25, 0.0]));
        assert_eq!(
            panned().apply(&CompressPoints {
                set: set(3, &[2]),
                ratio: 0.0,
                pivot: Pivot::Min
            }),
            Err(AutomationError::BadRatio { ratio: 0.0 })
        );
        // 0 at the first selected (t=1), +0.4 at the last (t=3), +0.2 halfway.
        let tilted = panned()
            .apply(&TiltPoints {
                set: set(3, &[2, 3, 4]),
                left_by: 0.0,
                right_by: 0.4,
            })
            .unwrap();
        assert!(near(&values(&tilted, 3), &[0.0, 0.5, -0.3, 0.65, 0.0]));
    }

    #[test]
    fn shapes_and_a_ramp() {
        let shaped = panned()
            .apply(&SetShapes {
                set: set(3, &[1, 2]),
                shape: Shape::Bezier,
                tension: Some(0.5),
            })
            .unwrap();
        let envelope = shaped.get(e(3)).unwrap();
        assert_eq!((envelope.points[0].shape, envelope.points[1].tension), (Shape::Bezier, 0.5));
        assert_eq!(
            panned().apply(&SetShapes {
                set: set(3, &[1]),
                shape: Shape::Bezier,
                tension: Some(2.0)
            }),
            Err(AutomationError::TensionOutOfRange { tension: 2.0 })
        );
        let ramped = panned()
            .apply(&RampBetween {
                id: e(3),
                from: PointId(1),
                to: PointId(4),
                shape: Shape::SlowStartEnd,
            })
            .unwrap();
        assert_eq!(ids(&ramped, 3), [1, 4, 5]);
        assert_eq!(ramped.get(e(3)).unwrap().points[0].shape, Shape::SlowStartEnd);
    }

    #[test]
    fn a_selection_that_is_empty_or_names_a_missing_point_is_refused() {
        assert_eq!(
            panned().apply(&OffsetPoints { set: set(3, &[]), by: 0.1 }),
            Err(AutomationError::EmptySelection)
        );
        assert_eq!(
            panned().apply(&OffsetPoints {
                set: set(3, &[9]),
                by: 0.1
            }),
            Err(AutomationError::NoSuchPointId { point: PointId(9) })
        );
        assert_eq!(
            panned().apply(&OffsetPoints {
                set: set(8, &[1]),
                by: 0.1
            }),
            Err(AutomationError::NoSuchEnvelope { id: e(8) })
        );
    }

    #[test]
    fn thin_drops_what_lies_on_the_line() {
        let straight = automation()
            .apply(&AddEnvelope {
                envelope: Envelope {
                    points: vec![pt(0.0, -1.0), pt(1.0, -0.5), pt(2.0, 0.0), pt(3.0, 0.5), pt(4.0, 0.2)],
                    ..Envelope::new(e(3), Target::Pan(TrackId(1)))
                },
            })
            .unwrap();
        let thinned = straight
            .apply(&ThinPoints {
                id: e(3),
                ids: None,
                span: None,
                tolerance: 0.01,
            })
            .unwrap();
        assert_eq!(ids(&thinned, 3), [1, 4, 5]);
        let in_span = straight
            .apply(&ThinPoints {
                id: e(3),
                ids: None,
                span: Some(Span { from: 0.0, to: 1.5 }),
                tolerance: 0.01,
            })
            .unwrap();
        assert_eq!(ids(&in_span, 3), [1, 2, 3, 4, 5], "two points alone have nothing to drop");
    }

    /// A value the curve has at `at` before and after an edit, at times
    /// outside `span`, is the same.
    fn unchanged_outside(before: &Envelope, after: &Envelope, span: Span) {
        let mut at = -1.0;
        while at < 7.0 {
            if at < span.from || at > span.to {
                let (a, b) = (before.value_at(at).unwrap(), after.value_at(at).unwrap());
                assert!((a - b).abs() < 1e-9, "at {at}: {a} became {b}");
            }
            at += 0.0625;
        }
    }

    #[test]
    fn an_edit_inside_a_span_never_changes_the_value_outside_it() {
        let before = panned();
        let span = Span { from: 1.5, to: 3.5 };
        let cut = before
            .apply(&CutSpan {
                id: e(3),
                span,
                close: false,
            })
            .unwrap();
        unchanged_outside(before.get(e(3)).unwrap(), cut.get(e(3)).unwrap(), span);
        let pasted = before
            .apply(&PasteSpan {
                id: e(3),
                points: vec![pt(0.0, 1.0), pt(2.0, -1.0)],
                at: 1.5,
                replace: true,
            })
            .unwrap();
        unchanged_outside(before.get(e(3)).unwrap(), pasted.get(e(3)).unwrap(), span);
        let shifted = before
            .apply(&ShiftSpan {
                id: e(3),
                from: 1.5,
                by: 2.0,
            })
            .unwrap();
        unchanged_outside(before.get(e(3)).unwrap(), shifted.get(e(3)).unwrap(), Span { from: 1.5, to: 100.0 });
    }

    #[test]
    fn shift_moves_what_follows_and_a_cut_can_close_the_gap() {
        let shifted = panned()
            .apply(&ShiftSpan {
                id: e(3),
                from: 2.0,
                by: 1.0,
            })
            .unwrap();
        assert_eq!(times(&shifted, 3), [0.0, 1.0, 2.0, 3.0, 4.0, 5.0]);
        let pulled = panned()
            .apply(&ShiftSpan {
                id: e(3),
                from: 2.0,
                by: -1.5,
            })
            .unwrap();
        assert_eq!(times(&pulled, 3), [0.0, 1.0, 2.0, 2.5], "the point at 3 lands before 2 and goes");
        let closed = panned()
            .apply(&CutSpan {
                id: e(3),
                span: Span { from: 1.0, to: 3.0 },
                close: true,
            })
            .unwrap();
        assert_eq!(times(&closed, 3), [0.0, 1.0, 1.0, 2.0]);
        assert_eq!(
            closed.get(e(3)).unwrap().value_at(1.5),
            Some(0.125),
            "the curve after the cut, pulled back"
        );
        assert_eq!(
            panned().apply(&CutSpan {
                id: e(3),
                span: Span { from: 2.0, to: 1.0 },
                close: false
            }),
            Err(AutomationError::BackwardsRange { from: 2.0, to: 1.0 })
        );
    }

    /// Ten seconds taken out of a level that comes down over twenty and
    /// stays: it comes down to the cut, then is what it was after it. As a
    /// reader puts the points too, those at the seam by their ids.
    #[test]
    fn a_seam_jumps_from_what_was_before_the_cut_to_what_was_after() {
        let mut envelope = Envelope::new(e(1), Target::Volume(TrackId(1)));
        envelope.points = vec![Point::new(0.0, 1.0), Point::new(20.0, 0.5), Point::new(40.0, 0.5)];
        let before = Automation::default().apply(&AddEnvelope { envelope }).unwrap();
        let closed = before
            .apply(&CutSpan {
                id: e(1),
                span: Span { from: 10.0, to: 20.0 },
                close: true,
            })
            .unwrap();
        let mut read = closed.get(e(1)).unwrap().clone();
        let mut own: Vec<(PointId, Point)> = read.identified().map(|(id, point)| (id, *point)).collect();
        own.sort_by(|a, b| a.1.at.total_cmp(&b.1.at).then(a.0.cmp(&b.0)));
        read.points = own.into_iter().map(|(_, point)| point).collect();
        for envelope in [closed.get(e(1)).unwrap(), &read] {
            let at = [5.0, 9.999_999, 10.0, 20.0].map(|at| (envelope.value_at(at).unwrap() * 1e4).round() / 1e4);
            assert_eq!(at, [0.875, 0.75, 0.5, 0.5]);
        }
    }

    /// 0.4 less 0.3 is a hair before 0.1: what was after the cut still comes
    /// after what was before it.
    #[test]
    fn a_seam_is_the_right_way_round_whatever_the_rounding() {
        let mut envelope = Envelope::new(e(1), Target::Volume(TrackId(1)));
        envelope.points = vec![Point::new(0.0, 1.0), Point::new(0.5, 0.0)];
        let before = Automation::default().apply(&AddEnvelope { envelope }).unwrap();
        for (from, to) in (1..20).flat_map(|from| (from + 1..40).map(move |to| (from, to))) {
            let span = Span {
                from: f64::from(from) * 0.01,
                to: f64::from(to) * 0.01,
            };
            let cut = CutSpan {
                id: e(1),
                span,
                close: true,
            };
            let closed = before.apply(&cut).unwrap();
            let closed = closed.get(e(1)).unwrap();
            assert!(
                closed.points.windows(2).all(|pair| pair[0].at <= pair[1].at),
                "{span:?}: {:?}",
                closed.points
            );
            let after = closed.value_at(span.from).unwrap();
            assert!((after - (1.0 - span.to * 2.0)).abs() < 1e-6, "{span:?}: {after}");
        }
    }

    /// Ten seconds put in half way down a fade: held there, then the fade
    /// goes on from where it was; a point where they're put in goes with
    /// the music there.
    #[test]
    fn time_put_in_holds_the_value_and_what_follows_goes_on_from_it() {
        let shifted = |points: &[Point]| {
            let mut envelope = Envelope::new(e(1), Target::Volume(TrackId(1)));
            envelope.points = points.to_vec();
            let before = Automation::default().apply(&AddEnvelope { envelope }).unwrap();
            let by = ShiftSpan {
                id: e(1),
                from: 10.0,
                by: 10.0,
            };
            before.apply(&by).unwrap().get(e(1)).unwrap().clone()
        };
        let values = |envelope: &Envelope, at: [f64; 4]| at.map(|at| envelope.value_at(at).unwrap());
        let fade = shifted(&[Point::new(0.0, 1.0), Point::new(20.0, 0.0)]);
        assert_eq!(values(&fade, [10.0, 15.0, 20.0, 25.0]), [0.5, 0.5, 0.5, 0.25]);
        let jump = shifted(&[Point::new(0.0, 1.0), Point::new(10.0, 1.0), Point::new(10.0, 0.25)]);
        assert_eq!(values(&jump, [10.0, 19.0, 20.0, 30.0]), [1.0, 1.0, 0.25, 0.25]);
    }

    /// A bend cut through is the same bend on either side.
    #[test]
    fn a_curve_cut_through_keeps_its_bend_outside_the_cut() {
        let mut envelope = Envelope::new(e(1), Target::Volume(TrackId(1)));
        let bent = Point {
            tension: 0.8,
            shape: Shape::Bezier,
            ..Point::new(0.0, 1.0)
        };
        envelope.points = vec![bent, Point::new(16.0, 0.0)];
        let before = Automation::default().apply(&AddEnvelope { envelope }).unwrap();
        let cut = before
            .apply(&CutSpan {
                id: e(1),
                span: Span { from: 6.0, to: 9.0 },
                close: false,
            })
            .unwrap();
        let (was, is) = (before.get(e(1)).unwrap(), cut.get(e(1)).unwrap());
        for at in [1.0, 3.0, 5.5, 6.0, 9.0, 12.0, 15.0] {
            let (was, is) = (was.value_at(at).unwrap(), is.value_at(at).unwrap());
            assert!((was - is).abs() < 0.005, "at {at}: {was}, then {is}");
        }
    }

    #[test]
    fn a_volume_envelope_copied_to_a_send_keeps_its_decibels() {
        let send = Address::new(Holder::Send(4), strip::VOLUME);
        let copied = automation()
            .apply(&CopySpan {
                from: e(1),
                span: Span { from: 0.0, to: 4.0 },
                to: send.clone(),
                at: 10.0,
                convert: Convert::Plain,
                new_id: e(7),
            })
            .unwrap();
        let made = copied.on(&send).expect("made on the send");
        assert_eq!(made.id, e(7));
        assert_eq!(
            made.points.iter().map(|point| (point.at, point.value)).collect::<Vec<_>>(),
            [(10.0, 1.0), (14.0, 0.5)]
        );
        assert_eq!(made.point_ids, [PointId(1), PointId(2)]);
    }

    #[test]
    fn a_copy_between_unlike_units_goes_through_normalised_or_is_refused() {
        let pan = Address::new(Holder::Track(2), strip::PAN);
        assert_eq!(
            automation().apply(&CopySpan {
                from: e(1),
                span: Span { from: 0.0, to: 4.0 },
                to: pan.clone(),
                at: 0.0,
                convert: Convert::Plain,
                new_id: e(7)
            }),
            Err(AutomationError::CannotConvert)
        );
        // Volume 1.0 of 0..4 is a quarter of the way; on a pan that's −0.5.
        let normalised = automation()
            .apply(&CopySpan {
                from: e(1),
                span: Span { from: 0.0, to: 4.0 },
                to: pan.clone(),
                at: 0.0,
                convert: Convert::Normalised,
                new_id: e(7),
            })
            .unwrap();
        assert!(near(
            &normalised.on(&pan).unwrap().points.iter().map(|p| p.value).collect::<Vec<_>>(),
            &[-0.5, -0.75]
        ));
        // Onto an effect's parameter (normalized already): a quarter, an eighth.
        let effect = Target::Parameter {
            slot: BlockId(7),
            index: 3,
        }
        .address();
        let onto = automation()
            .apply(&CopySpan {
                from: e(1),
                span: Span { from: 0.0, to: 4.0 },
                to: effect.clone(),
                at: 0.0,
                convert: Convert::Normalised,
                new_id: e(7),
            })
            .unwrap();
        assert_eq!(onto.on(&effect).unwrap().id, e(2), "the parameter's own envelope takes it");
        assert!(near(&values(&onto, 2), &[0.25, 0.125]));
        assert_eq!(
            automation().apply(&CopySpan {
                from: e(1),
                span: Span { from: 0.0, to: 4.0 },
                to: pan,
                at: 0.0,
                convert: Convert::Normalised,
                new_id: e(1)
            }),
            Err(AutomationError::EnvelopeExists { id: e(1) })
        );
    }

    #[test]
    fn paste_lays_points_in_with_new_ids_and_clear_envelope_empties_it() {
        let pasted = panned()
            .apply(&PasteSpan {
                id: e(3),
                points: vec![pt(0.0, 1.0), pt(0.5, -1.0)],
                at: 10.0,
                replace: false,
            })
            .unwrap();
        assert_eq!(times(&pasted, 3), [0.0, 1.0, 2.0, 3.0, 4.0, 10.0, 10.5]);
        assert_eq!(ids(&pasted, 3)[5..], [6, 7]);
        assert_eq!(
            panned().apply(&PasteSpan {
                id: e(3),
                points: vec![pt(1.0, 0.0), pt(0.5, 0.0)],
                at: 0.0,
                replace: false
            }),
            Err(AutomationError::OutOfOrder)
        );
        let cleared = panned().apply(&ClearEnvelope { id: e(3) }).unwrap();
        assert!(cleared.get(e(3)).unwrap().points.is_empty() && cleared.get(e(3)).unwrap().point_ids.is_empty());
        assert_eq!(
            panned().apply(&ClearEnvelope { id: e(9) }),
            Err(AutomationError::NoSuchEnvelope { id: e(9) })
        );
    }
}

// ── automation by intent: who wrote a point (automation 16, #1128) ───────

mod authored {
    use super::*;

    /// Volume 1 with the user's own points at 1 and 3, inside 0 to 4.
    fn ridden() -> Automation {
        automation()
            .apply(&WritePoints {
                id: e(1),
                points: vec![pt(1.0, 0.9), pt(3.0, 0.7)],
            })
            .unwrap()
    }

    fn leveled(points: &[(f64, f64)], keep: bool) -> AutomationAction {
        WriteAuthored {
            id: e(1),
            author: Author::Leveler,
            points: points.iter().map(|&(at, v)| pt(at, v)).collect(),
            keep_user_edits: keep,
        }
    }

    #[test]
    fn a_write_by_intent_replaces_its_span_and_tags_its_points() {
        let written = ridden().apply(&leveled(&[(0.5, 0.6), (2.0, 0.6), (3.5, 0.6)], false)).unwrap();
        let envelope = written.get(e(1)).unwrap();
        assert_eq!(times(&written, 1), [0.0, 0.5, 2.0, 3.5, 4.0], "the user's 1 and 3 went");
        let authors: Vec<Author> = envelope.identified().map(|(id, _)| envelope.author_of(id)).collect();
        assert_eq!(
            authors,
            [Author::User, Author::Leveler, Author::Leveler, Author::Leveler, Author::User]
        );
    }

    #[test]
    fn keep_user_edits_leaves_a_users_point_inside_a_plug_ins_write() {
        let written = ridden()
            .apply(&WriteAuthored {
                id: e(1),
                author: Author::Plugin(7),
                points: vec![pt(0.5, 0.2), pt(2.0, 0.2), pt(3.9, 0.2)],
                keep_user_edits: true,
            })
            .unwrap();
        // The user's 1 and 3 stay, shaping 0..3 and 1..4: the plug-in's 2.0 and
        // 0.5 and 3.9 fall inside those stretches and are left out.
        assert_eq!(times(&written, 1), [0.0, 1.0, 3.0, 4.0]);
        assert!(written.get(e(1)).unwrap().authors.is_empty());
    }

    fn drawn(points: &[(f64, f64, Author)]) -> Envelope {
        let mut envelope = Envelope::new(e(1), Target::Volume(TrackId(1)));
        for (n, (at, value, author)) in points.iter().enumerate() {
            let id = PointId(n as u64 + 1);
            envelope.insert(id, pt(*at, *value));
            if *author != Author::User {
                envelope.authors.insert(id, author.clone());
            }
        }
        envelope
    }

    // The next two came with the CLAP extension's own copy of the rule.
    #[test]
    fn a_write_over_a_span_replaces_it_and_keeps_what_is_outside() {
        let plugin = Author::Plugin(7);
        let lane = drawn(&[(0.0, 0.5, plugin.clone()), (1.0, 0.6, plugin.clone()), (5.0, 0.7, plugin.clone())]);
        let out = plan_authored_over(&lane, &plugin, 0.5..4.0, &[pt(2.0, 0.1), pt(4.5, 0.9)], true).unwrap();
        let times: Vec<f64> = out.points.iter().map(|point| point.at).collect();
        assert_eq!(times, [0.0, 2.0, 5.0], "4.5 is outside the span");
        assert_eq!(out.author_of(out.point_ids[1]), plugin);
        let emptied = plan_authored_over(&lane, &plugin, 1.0..5.0, &[], true).unwrap();
        assert_eq!(emptied.points.len(), 2, "a span is written with nothing, up to its end");
    }

    #[test]
    fn keeping_user_edits_keeps_the_stretch_they_shape() {
        let plugin = Author::Plugin(7);
        let lane = drawn(&[
            (0.0, 0.5, plugin.clone()),
            (1.0, 0.5, plugin.clone()),
            (2.0, 0.9, Author::User),
            (3.0, 0.5, plugin.clone()),
            (4.0, 0.5, plugin.clone()),
        ]);
        let new: Vec<Point> = (0..=8).map(|i| pt(f64::from(i) * 0.5, 0.2)).collect();
        let whole = f64::NEG_INFINITY..f64::INFINITY;
        let out = plan_authored_over(&lane, &plugin, whole.clone(), &new, true).unwrap();
        let times: Vec<f64> = out.points.iter().map(|point| point.at).collect();
        assert_eq!(times, [0.0, 0.5, 1.0, 2.0, 3.0, 3.5, 4.0]);
        assert_eq!((out.points[3].value, out.author_of(out.point_ids[3])), (0.9, Author::User));
        let out = plan_authored_over(&lane, &plugin, whole, &new, false).unwrap();
        assert!(
            out.point_ids.iter().all(|id| out.author_of(*id) == plugin),
            "without the flag, the redraw goes"
        );
    }

    #[test]
    fn a_re_level_replaces_only_the_levelers_points() {
        let once = automation().apply(&leveled(&[(5.0, 0.5), (6.0, 0.5)], true)).unwrap();
        let user = once
            .apply(&AddPoint {
                id: e(1),
                point: pt(8.0, 0.25),
            })
            .unwrap();
        let cleared = user
            .apply(&ClearAuthored {
                id: e(1),
                author: Author::Leveler,
            })
            .unwrap();
        assert_eq!(times(&cleared, 1), [0.0, 4.0, 8.0], "the leveler's gone, the user's 8 s kept");
        let again = cleared.apply(&leveled(&[(5.0, 0.4), (6.0, 0.4)], true)).unwrap();
        assert_eq!(times(&again, 1), [0.0, 4.0, 5.0, 6.0, 8.0]);
    }

    #[test]
    fn a_deleted_point_forgets_its_author() {
        let tagged = automation().apply(&leveled(&[(5.0, 0.5), (6.0, 0.5)], false)).unwrap();
        let id = tagged.get(e(1)).unwrap().point_ids[2];
        let deleted = tagged.apply(&DeletePoint { id: e(1), point: id }).unwrap();
        assert!(!deleted.get(e(1)).unwrap().authors.contains_key(&id));
        assert_eq!(
            automation().apply(&leveled(&[(2.0, 0.1), (1.0, 0.1)], false)),
            Err(AutomationError::OutOfOrder)
        );
    }
}

// ── points that move with items (automation 11, #1122) ───────────────────

mod following {
    use super::*;
    use crate::edits::Span;
    use crate::follow::{ItemMove, follow};

    /// Track 1's volume: a ride from 2 to 4 s under an item there (1.0 →
    /// 0.25 → 1.0), flat at 1 elsewhere; track 2's volume flat at 0.5.
    fn two_tracks() -> Automation {
        Automation::from_envelopes([
            Envelope {
                points: vec![pt(0.0, 1.0), pt(2.0, 1.0), pt(3.0, 0.25), pt(4.0, 1.0), pt(10.0, 1.0)],
                ..Envelope::new(e(1), Target::Volume(TrackId(1)))
            },
            Envelope {
                points: vec![pt(0.0, 0.5)],
                ..Envelope::new(e(2), Target::Volume(TrackId(2)))
            },
        ])
    }

    fn applied(automation: &Automation, actions: &[AutomationAction]) -> Automation {
        actions.iter().fold(automation.clone(), |next, action| {
            next.apply(action).unwrap_or_else(|why| panic!("{action:?}: {why}"))
        })
    }

    fn at(automation: &Automation, id: u64, seconds: f64) -> f64 {
        automation.get(e(id)).unwrap().value_at(seconds).unwrap()
    }

    #[test]
    fn moving_an_item_carries_the_points_under_it_and_leaves_the_rest_exact() {
        let start = two_tracks();
        let moved = ItemMove {
            from_track: 1,
            span: Span { from: 2.0, to: 4.0 },
            to_track: 1,
            by: 4.0,
            copy: false,
        };
        let after = applied(&start, &follow(&start, &moved).actions);
        // The ride is now 6 to 8 s, the same curve shifted.
        for t in [6.0, 6.5, 7.0, 7.5, 8.0] {
            assert!((at(&after, 1, t) - at(&start, 1, t - 4.0)).abs() < 1e-9, "at {t}");
        }
        // Where it was, the curve is what it was at the span's edges (1.0 flat).
        assert!((at(&after, 1, 3.0) - 1.0).abs() < 1e-9);
        // Outside both spans, untouched.
        for t in [0.0, 1.0, 9.0, 10.0] {
            assert!((at(&after, 1, t) - at(&start, 1, t)).abs() < 1e-9, "at {t}");
        }
    }

    #[test]
    fn a_copy_inside_a_ramp_carries_the_curve_between_clip_edges() {
        let start = two_tracks();
        let copied = ItemMove {
            from_track: 1,
            to_track: 1,
            span: Span { from: 2.25, to: 2.75 },
            by: 4.,
            copy: true,
        };
        let after = applied(&start, &follow(&start, &copied).actions);
        for at_source in [2.26, 2.5, 2.74] {
            assert!((at(&after, 1, at_source + 4.) - at(&start, 1, at_source)).abs() < 1e-9);
        }
    }

    #[test]
    fn a_copy_leaves_the_source_points() {
        let start = two_tracks();
        let copied = ItemMove {
            from_track: 1,
            span: Span { from: 2.0, to: 4.0 },
            to_track: 1,
            by: 5.0,
            copy: true,
        };
        let after = applied(&start, &follow(&start, &copied).actions);
        assert!((at(&after, 1, 3.0) - 0.25).abs() < 1e-9, "the source ride stays");
        assert!((at(&after, 1, 8.0) - 0.25).abs() < 1e-9, "and is laid again");
    }

    #[test]
    fn a_move_to_another_track_carries_strip_points_to_the_same_parameter() {
        let start = two_tracks();
        let moved = ItemMove {
            from_track: 1,
            span: Span { from: 2.0, to: 4.0 },
            to_track: 2,
            by: 0.0,
            copy: false,
        };
        let followed = follow(&start, &moved);
        let after = applied(&start, &followed.actions);
        assert!((at(&after, 2, 3.0) - 0.25).abs() < 1e-9, "the ride on track 2's volume");
        assert!((at(&after, 1, 3.0) - 1.0).abs() < 1e-9, "gone from track 1's");
        // A track with no such envelope: the points stay and are listed.
        let nowhere = ItemMove { to_track: 9, ..moved };
        assert_eq!(follow(&start, &nowhere).left_behind, [e(1)]);
        assert!(follow(&start, &nowhere).actions.is_empty());
    }

    #[test]
    fn a_short_move_over_its_own_span_keeps_the_ride_whole() {
        let start = two_tracks();
        // Half a second later: the source and destination spans overlap.
        let moved = ItemMove {
            from_track: 1,
            span: Span { from: 2.0, to: 4.0 },
            to_track: 1,
            by: 0.5,
            copy: false,
        };
        let after = applied(&start, &follow(&start, &moved).actions);
        for t in [2.5, 3.0, 3.5, 4.0, 4.5] {
            assert!(
                (at(&after, 1, t) - at(&start, 1, t - 0.5)).abs() < 1e-9,
                "at {t}: {} against {}",
                at(&after, 1, t),
                at(&start, 1, t - 0.5)
            );
        }
    }

    #[test]
    fn ripple_delete_closes_the_gap_in_every_envelope_and_insert_opens_one() {
        use crate::follow::{Ripple, ripple};
        let start = two_tracks();
        let deleted = applied(&start, &ripple(&start, None, Ripple::Delete(Span { from: 2.0, to: 4.0 })));
        assert!((at(&deleted, 1, 2.0) - 1.0).abs() < 1e-9 && (at(&deleted, 1, 8.0) - 1.0).abs() < 1e-9);
        assert_eq!(
            deleted.get(e(1)).unwrap().points.last().map(|p| p.at),
            Some(8.0),
            "10 s pulled back to 8 s"
        );
        let inserted = applied(&start, &ripple(&start, Some(&[1]), Ripple::Insert { at: 2.0, length: 1.0 }));
        assert!((at(&inserted, 1, 4.0) - 0.25).abs() < 1e-9, "the ride a second later");
        assert_eq!(inserted.get(e(2)), start.get(e(2)), "track 2 not named: untouched");
    }
}

// ── the envelope manager (automation 10, #1120) ──────────────────────────

mod managing {
    use super::*;
    use crate::manager::{Filter, manager};
    use parameters::{Address, Catalogue, Holder, Parameter, ParameterId, Resolution, Unit, Unresolved, strip};

    /// A catalogue of a strip's fixed list and one effect (block 7) with
    /// two parameters: what `parameters-fake` does, written small here.
    struct Small;
    impl Catalogue for Small {
        fn list(&self, holder: Holder) -> Vec<Parameter> {
            match holder {
                Holder::Slot(7) => vec![
                    Parameter::new(3, "Cutoff", Unit::Hertz, 20.0, 20_000.0, 1000.0),
                    Parameter::new(4, "Q", Unit::Number { decimals: 2 }, 0.1, 10.0, 0.7),
                ],
                other => strip::list(other),
            }
        }
        fn describe(&self, address: Address) -> Result<Parameter, Unresolved> {
            self.list(address.holder)
                .into_iter()
                .find(|p| p.id == address.parameter)
                .ok_or(Unresolved::NoParameter)
        }
    }

    #[test]
    fn the_manager_lists_every_parameter_of_every_block_in_order_and_keeps_the_unresolved() {
        // The fixture's effect envelope is on block 7's parameter 3 (Cutoff);
        // add one on a parameter block 7 doesn't have.
        let gone = Envelope {
            points: vec![pt(0.0, 0.5)],
            ..Envelope::new(e(5), Address::new(Holder::Slot(7), ParameterId::Number(99)))
        };
        let automation = automation().apply(&AddEnvelope { envelope: gone }).unwrap();
        let rows = manager(
            &automation,
            &AutomationItems::default(),
            &Small,
            &[Holder::Track(1), Holder::Slot(7)],
        );
        let names: Vec<_> = rows
            .iter()
            .map(|row| match &row.parameter {
                Resolution::Resolved(parameter) => parameter.name.clone(),
                Resolution::Unresolved { .. } => "?".into(),
            })
            .collect();
        assert_eq!(
            names,
            [
                "Volume",
                "Volume (pre-FX)",
                "Trim volume",
                "Pan",
                "Pan (pre-FX)",
                "Width",
                "Width (pre-FX)",
                "Mute",
                "Cutoff",
                "Q",
                "?"
            ]
        );
        assert_eq!(
            (rows[0].envelope, rows[0].points),
            (Some(e(1)), 2),
            "the vocal's volume is automated"
        );
        assert_eq!(rows[8].envelope, Some(e(2)), "the EQ's cutoff");
        assert_eq!(rows[10].envelope, Some(e(5)), "the unresolved one kept");
    }

    #[test]
    fn show_all_with_points_shows_exactly_those() {
        let shown = automation()
            .apply(&ShowEnvelopes {
                filter: Filter::WithPoints,
                visible: true,
            })
            .unwrap();
        assert!(shown.get(e(1)).unwrap().visible, "it has points");
        assert!(!shown.get(e(2)).unwrap().visible, "it has none");
        let armed = automation()
            .apply(&ArmEnvelopes {
                filter: Filter::Ids(vec![e(2)]),
                armed: true,
            })
            .unwrap();
        assert!(armed.get(e(2)).unwrap().armed && !armed.get(e(1)).unwrap().armed);
        let bypassed = automation()
            .apply(&BypassEnvelopes {
                filter: Filter::All,
                bypassed: true,
            })
            .unwrap();
        assert!(bypassed.envelopes().iter().all(|envelope| envelope.bypassed));
        let cleaned = automation().apply(&RemoveEmptyEnvelopes { holder: None }).unwrap();
        assert_eq!(cleaned.envelopes().len(), 1, "the empty effect envelope removed");
    }

    #[test]
    fn automate_creates_shows_and_arms_in_one_step() {
        let pan = Target::Pan(TrackId(1)).address();
        let made = automation()
            .apply(&Automate {
                address: pan.clone(),
                new_id: e(9),
            })
            .unwrap();
        let envelope = made.on(&pan).unwrap();
        assert_eq!((envelope.id, envelope.visible, envelope.armed), (e(9), true, true));
        // Already automated: shown and armed, no second envelope.
        let again = automation()
            .apply(&Automate {
                address: Target::Volume(TrackId(1)).address(),
                new_id: e(9),
            })
            .unwrap();
        assert!(again.get(e(9)).is_none() && again.get(e(1)).unwrap().visible);
        assert_eq!(
            automation().apply(&Automate {
                address: Address::new(Holder::Track(1), "cutoff"),
                new_id: e(9)
            }),
            Err(AutomationError::NotAutomatable)
        );
    }

    #[test]
    fn unautomate_with_points_is_refused_without_force() {
        let volume = Target::Volume(TrackId(1)).address();
        assert_eq!(
            automation().apply(&Unautomate {
                address: volume.clone(),
                force: false
            }),
            Err(AutomationError::HasPoints { points: 2 })
        );
        assert!(
            automation()
                .apply(&Unautomate {
                    address: volume,
                    force: true
                })
                .unwrap()
                .get(e(1))
                .is_none()
        );
        assert_eq!(
            automation().apply(&Unautomate {
                address: Target::Pan(TrackId(1)).address(),
                force: false
            }),
            Err(AutomationError::NotAutomated)
        );
    }
}

/// A curve made on the way to something else, its points with no ids.
#[test]
fn a_span_is_taken_of_a_curve_whose_points_have_no_ids() {
    let ride = Envelope {
        points: vec![Point::new(0.0, 0.0), Point::new(4.0, 1.0)],
        ..Envelope::new(EnvelopeId(1), Target::Volume(TrackId(1)))
    };
    let taken = edits::take_span(&ride, edits::Span { from: 1.0, to: 3.0 });
    let taken: Vec<(f64, f64)> = taken.iter().map(|point| (point.at, point.value)).collect();
    assert_eq!(taken, [(0.0, 0.25), (2.0, 0.75)]);
}

#[test]
fn a_fader_scaled_envelope_is_read_and_pinned_as_it_plays() {
    let taper = |gain: f64| curve::Scaling::Fader.to_curve(gain);
    let mut volume = automation().get(e(1)).unwrap().clone();
    volume.scaling = curve::Scaling::Fader;
    // From 1 at 0 s to 0.5 at 4 s: half way along the fader, not the gain.
    let half = curve::Scaling::Fader.gain((taper(1.0) + taper(0.5)) / 2.0);
    assert!(close(volume.value_at(2.0), half));
    assert!((half - 0.75).abs() > 0.001, "another curve than the gain's");
    assert_eq!(
        (volume.value_at(0.0), volume.value_at(4.0)),
        (Some(1.0), Some(0.5)),
        "its points as they are"
    );
    let pinned = edits::pin_edges(&volume, Span { from: 1.0, to: 3.0 });
    assert_eq!(pinned.points.len(), 4);
    for at in [0.5, 1.0, 1.7, 3.0, 3.6] {
        assert!(close(pinned.value_at(at), volume.value_at(at).unwrap()), "moved at {at}");
    }
}
