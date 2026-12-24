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
    assert_eq!(position("nope"), None);
}

#[test]
fn the_classic_eight_come_first_in_the_pre_stack_order() {
    // Hosts persist VST3 state by index: these never move.
    let first: Vec<ParameterId> = parameters().into_iter().take(8).map(|p| p.id).collect();
    let classic = [
        id::THRESHOLD,
        id::RATIO,
        id::ATTACK,
        id::RELEASE,
        id::KNEE,
        id::MAKEUP,
        id::MIX,
        id::LINK,
    ];
    assert_eq!(first, classic.map(ParameterId::name));
    assert_eq!(position(id::PROFILE), Some(33));
    assert_eq!(position(&band_id(id::SC_SHAPE, 0)), Some(36));
    assert_eq!(position(&band_id(id::SC_Q, 5)), Some(59));
    assert_eq!(position(id::MODE), Some(60));
    assert_eq!(position(id::HOLD_NOTE), Some(WIDEBAND - 1));
    assert_eq!(position("mb_bypass_6"), Some(166));
    assert_eq!(position(id::AUTO_THRESHOLD), Some(EXTRAS_START));
    assert_eq!(position(id::MIX_OVER), Some(EXTRAS_START + EXTRAS - 1));
    assert_eq!(position(&band_id(id::SC_SLOPE, 5)), Some(PARAMETER_COUNT - 1));
}

#[test]
fn the_profile_is_a_choice_of_every_profile_opening_on_control() {
    let profile = &parameters()[position(id::PROFILE).unwrap()];
    assert_eq!(profile.step_count(), Some(profiles::PROFILES.len() as u32));
    assert_eq!(profile.text(profile.default), "Control");
    assert_eq!(profile.text(2.0), "LA-2A");
}

#[test]
fn styles_cover_all_twelve_pro_c_styles_by_id() {
    assert_eq!(STYLE_LABELS.len(), CompressionStyle::COUNT);
    for (at, &label) in STYLE_LABELS.iter().enumerate() {
        let style = CompressionStyle::from_id(at as i32);
        assert_eq!(style.id(), at as i32);
        assert_eq!(style.label(), label);
        assert_eq!(CompressionStyle::ALL[at], style);
    }
    assert_eq!(CompressionStyle::from_id(99), CompressionStyle::Clean);
    assert_eq!(format_ratio(RATIO_INFINITY_SENTINEL), "∞:1");
    assert_eq!(format_ratio(f64::INFINITY), "∞:1");
    assert_eq!(format_ratio(4.0), "4.0:1");
    let all = parameters();
    let atk_div = &all[position(id::ATTACK_NOTE).unwrap()];
    assert_eq!(atk_div.text(f64::from(ATTACK_DEFAULT_NOTE)), "1/32");
    let rel_div = &all[position(id::RELEASE_NOTE).unwrap()];
    assert_eq!(rel_div.text(f64::from(RELEASE_DEFAULT_NOTE)), "1/8");
    let hold_div = &all[position(id::HOLD_NOTE).unwrap()];
    assert_eq!(hold_div.text(f64::from(HOLD_DEFAULT_NOTE)), "1/16");
}

#[test]
fn stages_and_bands_are_named_as_the_plugin_names_them() {
    assert_eq!(stage_id(0, id::RATIO), "ratio");
    assert_eq!(stage_id(1, id::RATIO), "s2_ratio");
    assert_eq!(band_id(id::SC_FREQ, 0), "scfreq_1");
    assert_eq!(stage_id(7, &band_id(id::SC_Q, 5)), "s8_scq_6");
}

#[test]
fn the_side_chain_bands_start_on_their_spread() {
    let all = parameters();
    for (i, freq) in SC_DEFAULT_FREQS.iter().enumerate() {
        let band = &all[position(&band_id(id::SC_FREQ, i)).unwrap()];
        assert_eq!(band.default, *freq);
    }
}

#[test]
fn a_skewed_knob_travels_as_nice_plugs_does() {
    let ratio = parameters()
        .into_iter()
        .find(|p| p.id == ParameterId::name(id::RATIO))
        .expect("ratio");
    // nice-plug: normalized = proportion ^ factor, factor 2^-1.5.
    let n = ratio.normalize(4.0).get();
    assert!((n - pow(3.0 / 99.0, SKEW_MINUS_1_5)).abs() < 1e-9, "{n}");
    assert!((ratio.plain(Normalized::new(n)) - 4.0).abs() < 1e-9);
    assert!((SKEW_MINUS_1_5 - pow(2.0, -1.5)).abs() < 1e-15);
}

#[test]
fn every_preset_names_a_profile() {
    for preset in presets::all_factory_presets() {
        assert!(
            profiles::profile_index(preset.profile_id).is_some(),
            "{} names {}",
            preset.id,
            preset.profile_id
        );
    }
}

fn pow(base: f64, exponent: f64) -> f64 {
    extern crate std;
    std::primitive::f64::powf(base, exponent)
}
