extern crate std;

use alloc::{string::String, vec, vec::Vec};

use proptest::prelude::*;

use super::{SafetyAction::*, *};

fn house(min: f32, max: f32) -> Protected {
    Protected {
        target: Selection::Group(String::from("House")),
        max_level: max,
        min_level: min,
        survives_blackout: true,
    }
}

fn rules() -> SafetyRules {
    SafetyRules::default()
}

#[test]
fn the_default_is_no_ceiling_strobes_on_hold_no_panic() {
    let r = rules();
    assert_eq!(
        r.strobe,
        StrobeRules {
            max_hz: DMX_MAX_FLASH_HZ,
            enabled: true
        }
    );
    assert_eq!(r.venue_ceiling_hz, DMX_MAX_FLASH_HZ);
    assert_eq!(r.on_stop, OnStop::Hold);
    assert!(!r.panic && r.protected.is_empty());
    assert!(r.actions().is_empty());
}

#[test]
fn set_strobe_sets_the_ceiling_and_the_switch() {
    let r = rules()
        .apply(&SetStrobe {
            max_hz: 2.0,
            enabled: false,
        })
        .unwrap();
    assert_eq!(
        r.strobe,
        StrobeRules {
            max_hz: 2.0,
            enabled: false
        }
    );
}

#[test]
fn set_strobe_above_the_venue_ceiling_is_refused() {
    let school = rules().apply(&SetVenueCeiling { hz: BROADCAST_MAX_HZ }).unwrap();
    assert_eq!(
        school.strobe.max_hz, BROADCAST_MAX_HZ,
        "a venue lowering its ceiling brings the show's down"
    );
    assert_eq!(
        school.apply(&SetStrobe {
            max_hz: 5.0,
            enabled: true
        }),
        Err(SafetyError::AboveVenueCeiling { max_hz: 5.0, ceiling: 3.0 })
    );
}

#[test]
fn a_venue_that_raises_its_ceiling_lets_a_show_go_faster() {
    let r = rules().apply(&SetVenueCeiling { hz: 6.0 }).unwrap();
    let r = r
        .apply(&SetStrobe {
            max_hz: 5.0,
            enabled: true,
        })
        .unwrap();
    assert_eq!(r.strobe.max_hz, 5.0);
}

#[test]
fn a_venue_that_lowers_its_ceiling_brings_the_shows_down_with_it() {
    let r = rules().apply(&SetVenueCeiling { hz: 2.0 }).unwrap();
    assert_eq!((r.venue_ceiling_hz, r.strobe.max_hz), (2.0, 2.0));
}

#[test]
fn a_venue_ceiling_above_what_dmx_can_flash_is_refused() {
    assert_eq!(
        rules().apply(&SetVenueCeiling { hz: 30.0 }),
        Err(SafetyError::AboveDmx { hz: 30.0 })
    );
}

#[test]
fn a_rate_that_is_not_finite_or_is_negative_is_refused() {
    for hz in [f32::NAN, f32::INFINITY] {
        assert_eq!(rules().apply(&SetStrobe { max_hz: hz, enabled: true }), Err(SafetyError::NotFinite));
        assert_eq!(rules().apply(&SetVenueCeiling { hz }), Err(SafetyError::NotFinite));
    }
    assert_eq!(
        rules().apply(&SetStrobe {
            max_hz: -1.0,
            enabled: true
        }),
        Err(SafetyError::Negative { value: -1.0 })
    );
    assert_eq!(
        rules().apply(&SetVenueCeiling { hz: -1.0 }),
        Err(SafetyError::Negative { value: -1.0 })
    );
}

#[test]
fn set_protected_replaces_the_list() {
    let r = rules()
        .apply(&SetProtected {
            protected: vec![house(0.2, 0.8)],
        })
        .unwrap();
    assert_eq!(r.protected, vec![house(0.2, 0.8)]);
    let r = r.apply(&SetProtected { protected: Vec::new() }).unwrap();
    assert!(r.protected.is_empty());
}

#[test]
fn a_protected_level_outside_zero_to_one_is_refused() {
    assert_eq!(
        rules().apply(&SetProtected {
            protected: vec![house(0.0, 1.5)]
        }),
        Err(SafetyError::LevelOutOfRange { level: 1.5 })
    );
    assert_eq!(
        rules().apply(&SetProtected {
            protected: vec![house(-0.1, 1.0)]
        }),
        Err(SafetyError::LevelOutOfRange { level: -0.1 })
    );
    assert_eq!(
        rules().apply(&SetProtected {
            protected: vec![house(f32::NAN, 1.0)]
        }),
        Err(SafetyError::NotFinite)
    );
}

#[test]
fn a_protected_minimum_above_its_maximum_is_refused() {
    assert_eq!(
        rules().apply(&SetProtected {
            protected: vec![house(0.9, 0.1)]
        }),
        Err(SafetyError::MinAboveMax { min: 0.9, max: 0.1 })
    );
}

fn turn(from_deg: f32, to_deg: f32) -> Turn {
    Turn { from_deg, to_deg }
}

fn at(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3 { x, y, z }
}

/// The movers kept out of the audience, turning at most 200 degrees a second.
fn movers() -> MovementLimit {
    MovementLimit {
        target: Selection::Group(String::from("Movers")),
        pan: Some(turn(-90.0, 90.0)),
        tilt: Some(turn(-100.0, 135.0)),
        max_deg_per_second: Some(200.0),
        keep_out: vec![KeepOut {
            name: String::from("Audience"),
            from: at(-6.0, -12.0, 0.0),
            to: at(6.0, -3.0, 2.2),
            margin_deg: 8.0,
        }],
    }
}

fn moving(limit: MovementLimit) -> Result<SafetyRules, SafetyError> {
    rules().apply(&SetMovement { movement: vec![limit] })
}

#[test]
fn set_movement_replaces_the_limits() {
    let r = moving(movers()).unwrap();
    assert_eq!(r.movement, vec![movers()]);
    assert!(r.apply(&SetMovement { movement: Vec::new() }).unwrap().movement.is_empty());
    let free = MovementLimit {
        pan: None,
        tilt: None,
        max_deg_per_second: None,
        keep_out: Vec::new(),
        ..movers()
    };
    assert_eq!(moving(free.clone()).unwrap().movement, vec![free]);
}

#[test]
fn a_minus_zero_is_a_zero() {
    let r = moving(MovementLimit {
        pan: Some(turn(-0.0, 10.0)),
        ..movers()
    })
    .unwrap();
    assert!(r.movement[0].pan.unwrap().from_deg.is_sign_positive());
}

#[test]
fn a_turn_past_the_heads_reach_or_backwards_is_refused() {
    assert_eq!(
        moving(MovementLimit {
            pan: Some(turn(-300.0, 0.0)),
            ..movers()
        }),
        Err(SafetyError::PastReach { deg: -300.0, reach: 270.0 })
    );
    assert_eq!(
        moving(MovementLimit {
            tilt: Some(turn(0.0, 136.0)),
            ..movers()
        }),
        Err(SafetyError::PastReach { deg: 136.0, reach: 135.0 })
    );
    assert_eq!(
        moving(MovementLimit {
            tilt: Some(turn(40.0, 10.0)),
            ..movers()
        }),
        Err(SafetyError::TurnBackwards { from: 40.0, to: 10.0 })
    );
    assert_eq!(
        moving(MovementLimit {
            pan: Some(turn(f32::NAN, 0.0)),
            ..movers()
        }),
        Err(SafetyError::NotFinite)
    );
}

#[test]
fn a_speed_of_nothing_is_refused_and_a_keep_out_zone_needs_one() {
    assert_eq!(
        moving(MovementLimit {
            max_deg_per_second: Some(0.0),
            ..movers()
        }),
        Err(SafetyError::NoSpeed)
    );
    assert_eq!(
        moving(MovementLimit {
            max_deg_per_second: Some(-1.0),
            ..movers()
        }),
        Err(SafetyError::Negative { value: -1.0 })
    );
    assert_eq!(
        moving(MovementLimit {
            max_deg_per_second: None,
            ..movers()
        }),
        Err(SafetyError::KeepOutNeedsSpeed)
    );
}

#[test]
fn a_keep_out_zone_has_a_place_and_a_margin_a_beam_could_have() {
    let zone = |change: fn(&mut KeepOut)| {
        let mut limit = movers();
        change(&mut limit.keep_out[0]);
        moving(limit)
    };
    assert_eq!(zone(|z| z.to.z = f64::INFINITY), Err(SafetyError::NotFinite));
    assert_eq!(zone(|z| z.margin_deg = -1.0), Err(SafetyError::Negative { value: -1.0 }));
    assert_eq!(zone(|z| z.margin_deg = 60.0), Err(SafetyError::MarginTooWide { margin: 60.0 }));
}

#[test]
fn set_on_stop_sets_it() {
    let r = rules()
        .apply(&SetOnStop {
            on_stop: OnStop::FadeToBlack { seconds: 2.0 },
        })
        .unwrap();
    assert_eq!(r.on_stop, OnStop::FadeToBlack { seconds: 2.0 });
    assert_eq!(r.apply(&SetOnStop { on_stop: OnStop::Black }).unwrap().on_stop, OnStop::Black);
}

/// Off unless it's asked for, and then written as before there was one.
#[test]
fn set_on_stop_keeps_heads_sets_it() {
    assert!(!rules().on_stop_keeps_heads);
    assert!(!serde_json::to_string(&rules()).unwrap().contains("keeps_heads"));
    let r = rules().apply(&SetOnStopKeepsHeads { keep: true }).unwrap();
    assert!(r.on_stop_keeps_heads);
    assert_eq!(serde_json::from_str::<SafetyRules>(&serde_json::to_string(&r).unwrap()).unwrap(), r);
    assert_eq!(r.apply(&SetOnStopKeepsHeads { keep: false }).unwrap(), rules());
}

#[test]
fn a_fade_that_is_negative_or_not_finite_is_refused() {
    assert_eq!(
        rules().apply(&SetOnStop {
            on_stop: OnStop::FadeToBlack { seconds: -1.0 }
        }),
        Err(SafetyError::Negative { value: -1.0 })
    );
    assert_eq!(
        rules().apply(&SetOnStop {
            on_stop: OnStop::FadeToBlack { seconds: f32::NAN }
        }),
        Err(SafetyError::NotFinite)
    );
}

#[test]
fn panic_holds_until_clear_panic() {
    let r = rules().apply(&Panic).unwrap();
    assert!(r.panic);
    let r = r
        .apply(&SetStrobe {
            max_hz: 1.0,
            enabled: true,
        })
        .unwrap();
    assert!(r.panic, "nothing but clear_panic undoes a panic");
    assert!(!r.apply(&ClearPanic).unwrap().panic);
}

#[test]
fn actions_rebuild_the_rules() {
    let r = [
        SetVenueCeiling { hz: 10.0 },
        SetStrobe {
            max_hz: 8.0,
            enabled: false,
        },
        SetProtected {
            protected: vec![house(0.3, 0.6)],
        },
        SetMovement { movement: vec![movers()] },
        SetOnStop { on_stop: OnStop::Black },
        SetOnStopKeepsHeads { keep: true },
        Panic,
    ]
    .iter()
    .fold(rules(), |r, a| r.apply(a).unwrap());
    let rebuilt = r.actions().iter().fold(rules(), |b, a| b.apply(a).unwrap());
    assert_eq!(rebuilt, r);
    let back = r.actions_to(&rules()).iter().fold(r.clone(), |b, a| b.apply(a).unwrap());
    assert_eq!(back, rules());
    assert!(r.actions_to(&r).is_empty());
}

#[test]
fn the_rules_read_back_from_json() {
    let r = rules()
        .apply(&SetProtected {
            protected: vec![house(0.3, 0.6)],
        })
        .unwrap();
    assert!(
        !serde_json::to_string(&r).unwrap().contains("movement"),
        "no limits: written as before there were any"
    );
    let r = r.apply(&SetMovement { movement: vec![movers()] }).unwrap();
    let text = serde_json::to_string(&r).unwrap();
    assert_eq!(serde_json::from_str::<SafetyRules>(&text).unwrap(), r);
    assert_eq!(serde_json::from_str::<SafetyRules>("{}").unwrap(), rules());
    let action = serde_json::to_string(&SetStrobe {
        max_hz: 2.0,
        enabled: true,
    })
    .unwrap();
    assert_eq!(action, r#"{"action":"set_strobe","max_hz":2.0,"enabled":true}"#);
}

fn action() -> impl Strategy<Value = SafetyAction> {
    let hz = prop_oneof![-5.0f32..40.0, Just(f32::NAN), Just(f32::INFINITY)];
    prop_oneof![
        (hz.clone(), any::<bool>()).prop_map(|(max_hz, enabled)| SetStrobe { max_hz, enabled }),
        hz.prop_map(|hz| SetVenueCeiling { hz }),
        Just(Panic),
        Just(ClearPanic),
        any::<bool>().prop_map(|keep| SetOnStopKeepsHeads { keep }),
        (-0.5f32..1.5, -0.5f32..1.5).prop_map(|(min, max)| SetProtected {
            protected: vec![house(min, max)]
        }),
        (-300.0f32..300.0, prop::option::of(-10.0f32..400.0), -5.0f32..60.0).prop_map(|(to, speed, margin)| {
            let mut limit = MovementLimit {
                pan: Some(turn(-90.0, to)),
                max_deg_per_second: speed,
                ..movers()
            };
            limit.keep_out[0].margin_deg = margin;
            SetMovement { movement: vec![limit] }
        }),
    ]
}

proptest! {
    #[test]
    fn apply_never_yields_a_ceiling_above_the_venues(actions in prop::collection::vec(action(), 0..24)) {
        let mut r = rules();
        for a in &actions {
            if let Ok(next) = r.apply(a) {
                r = next;
            }
            prop_assert!(r.strobe.max_hz <= r.venue_ceiling_hz, "{r:?} after {a:?}");
            prop_assert!(r.venue_ceiling_hz <= DMX_MAX_FLASH_HZ);
            prop_assert!(r.movement.iter().all(|m| m.keep_out.is_empty() || m.max_deg_per_second.is_some_and(|v| v > 0.0)));
            prop_assert!(r.protected.iter().all(|p| (0.0..=p.max_level).contains(&p.min_level) && p.max_level <= 1.0));
        }
    }
}

fn reachable() -> impl Strategy<Value = SafetyRules> {
    prop::collection::vec(action(), 0..12).prop_map(|actions| actions.iter().fold(rules(), |r, a| r.apply(a).unwrap_or(r)))
}

proptest! {
    #[test]
    fn actions_to_reaches_any_rules_from_any_rules(from in reachable(), to in reachable()) {
        let reached = from.actions_to(&to).iter().try_fold(from.clone(), |r, a| r.apply(a));
        prop_assert_eq!(reached, Ok(to));
    }
}
