use alloc::vec::Vec;

use parameters::{Normalized, ParameterId};

use super::*;

#[test]
fn every_parameter_keeps_its_rule_and_has_a_unique_id() {
    let all = parameters();
    let mut ids: Vec<&ParameterId> = all.iter().map(|p| &p.id).collect();
    for p in &all {
        assert_eq!(p.check(), Ok(()), "{:?}", p.id);
    }
    let count = ids.len();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), count, "an id is repeated");
    assert_eq!(count, PARAMETER_COUNT);
    assert_eq!(position(id::PROFILE), Some(0));
    assert_eq!(position(&band_id(id::POST_FREQ, 0)), Some(22));
    assert_eq!(position("nope"), None);
}

/// A slot keeps a value by its parameter's place, so none may move.
#[test]
fn every_parameter_stays_in_its_place() {
    for (at, id) in [
        (0, "profile"),
        (20, "chop"),
        (21, "pshape_1"),
        (45, "dshape_1"),
        (77, "decay_mode"),
        (79, "decay_div"),
        (80, "decay_rate"),
        (81, "don_1"),
        (82, "dnotch_1"),
        (96, "dnotch_8"),
        (97, "pon_1"),
        (98, "pslope_1"),
        (99, "pplace_1"),
        (114, "pplace_6"),
        (115, "freeze"),
        (116, "duck"),
        (117, "gate"),
        (118, "gate_hold"),
        (119, "gate_sync"),
        (120, "gate_div"),
        (121, "wet_gain"),
    ] {
        assert_eq!(position(id), Some(at), "{id}");
    }
    assert_eq!((FIRST_PARAMETER_COUNT, PARAMETER_COUNT), (80, 122));
}

#[test]
fn the_space_is_a_choice_of_every_profile_opening_on_the_concert_hall() {
    let space = &parameters()[0];
    assert_eq!(space.id, ParameterId::name(id::PROFILE));
    assert_eq!(space.step_count(), Some(profiles::PROFILES.len() as u32));
    assert_eq!(space.text(space.default), "Concert Hall");
}

#[test]
fn stages_and_bands_are_named_as_the_plugin_names_them() {
    assert_eq!(stage_id(0, id::DECAY), "decay");
    assert_eq!(stage_id(1, id::DECAY), "s2_decay");
    assert_eq!(band_id(id::POST_FREQ, 0), "pfreq_1");
    assert_eq!(stage_id(7, &band_id(id::DECAY_Q, 7)), "s8_dq_8");
}

#[test]
fn bands_start_spread_in_pitch_from_80_hz_to_10_khz() {
    assert!((band_default_hz(0, 6) - 80.0).abs() < 1e-9);
    assert!((band_default_hz(5, 6) - 10_000.0).abs() < 1e-6);
    assert!((band_default_hz(1, 3) - 894.427_190_999_915_9).abs() < 1e-6);
}

#[test]
fn a_skewed_knob_travels_as_nice_plugs_does() {
    let predelay = parameters()
        .into_iter()
        .find(|p| p.id == ParameterId::name(id::PREDELAY))
        .expect("pre-delay");
    // nice-plug: normalized = proportion ^ factor.
    let n = predelay.normalize(375.0).get();
    assert!((n - libm_free_pow(0.25, 0.25)).abs() < 1e-9, "{n}");
    assert!((predelay.plain(Normalized::new(n)) - 375.0).abs() < 1e-6);
}

fn libm_free_pow(base: f64, exponent: f64) -> f64 {
    extern crate std;
    std::primitive::f64::powf(base, exponent)
}
