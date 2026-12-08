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
        SetOnStop { on_stop: OnStop::Black },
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
        (-0.5f32..1.5, -0.5f32..1.5).prop_map(|(min, max)| SetProtected {
            protected: vec![house(min, max)]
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
