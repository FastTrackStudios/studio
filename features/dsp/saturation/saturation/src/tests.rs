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
    // Legacy indices 0..33 must stay bit-exact for existing sessions.
    assert_eq!(position(id::PROFILE), Some(0));
    assert_eq!(position(id::CHARACTER_B), Some(8));
    assert_eq!(position(&band_id(id::EMPHASIS_SHAPE, 0)), Some(9));
    assert_eq!(
        position(&band_id(id::EMPHASIS_Q, EMPHASIS_BANDS - 1)),
        Some(LEGACY_PARAMETER_COUNT - 1)
    );
    // Multiband begins immediately after legacy stage.
    assert_eq!(position(multiband::id::MB_ENABLED), Some(LEGACY_PARAMETER_COUNT));
    assert_eq!(
        position(&multiband::indexed_id(multiband::id::MOD_DEPTH, MAX_MOD_SLOTS - 1)),
        Some(LEGACY_PARAMETER_COUNT + multiband::MASTER - 1)
    );
    assert_eq!(position("nope"), None);
}

#[test]
fn the_space_is_a_choice_of_every_profile_opening_on_the_triode() {
    let space = &parameters()[0];
    assert_eq!(space.id, ParameterId::name(id::PROFILE));
    assert_eq!(space.step_count(), Some(profiles::PROFILES.len() as u32));
    assert_eq!(space.text(space.default), "Triode");
    assert_eq!(space.text(15.), "Bluebox Alt High");
    assert_eq!(space.text(space.max), "Deluxe Parallel");
}

#[test]
fn stages_and_bands_are_named_as_the_plugin_names_them() {
    assert_eq!(stage_id(0, id::DRIVE), "drive");
    assert_eq!(stage_id(1, id::DRIVE), "s2_drive");
    assert_eq!(band_id(id::EMPHASIS_FREQ, 0), "efreq_1");
    assert_eq!(stage_id(7, &band_id(id::EMPHASIS_Q, 5)), "s8_eq_6");
}

#[test]
fn every_emphasis_band_starts_idle_at_its_own_frequency() {
    let all = parameters();
    for (band, hz) in EMPHASIS_DEFAULT_HZ.iter().enumerate() {
        let at = |base: &str| &all[position(&band_id(base, band)).expect("a band parameter")];
        assert_eq!(at(id::EMPHASIS_FREQ).default, *hz);
        assert_eq!(at(id::EMPHASIS_GAIN).default, 0.0, "band {band} is idle");
        assert_eq!(at(id::EMPHASIS_SHAPE).step_count(), Some(EMPHASIS_SHAPE_LABELS.len() as u32));
    }
}

#[test]
fn a_skewed_knob_travels_as_nice_plugs_does() {
    let freq = parameters()
        .into_iter()
        .find(|p| p.id == ParameterId::name(band_id(id::EMPHASIS_FREQ, 0)))
        .expect("a band");
    // nice-plug: normalized = proportion ^ factor.
    let plain = 20.0 + 0.25 * (20_000.0 - 20.0);
    let n = freq.normalize(plain).get();
    assert!((n - pow(0.25, 0.25)).abs() < 1e-9, "{n}");
    assert!((freq.plain(Normalized::new(n)) - plain).abs() < 1e-6);
}

#[test]
fn a_shaper_is_found_by_its_number_and_anything_past_the_last_is_a_wire() {
    for shaper in [
        SideShaper::Clean,
        SideShaper::OpAmp,
        SideShaper::Tube,
        SideShaper::Transformer,
        SideShaper::Diode,
        SideShaper::Hard,
    ] {
        assert_eq!(SideShaper::from_index(shaper as u32), shaper);
    }
    assert_eq!(SideShaper::from_index(6), SideShaper::Clean);
}

#[test]
fn styles_cover_all_entries_and_12_families_with_unique_ids() {
    assert_eq!(STYLES.len(), STYLE_COUNT);
    assert_eq!(STYLE_COUNT, 39);
    assert_eq!(STYLE_FAMILIES.len(), 12);
    assert_eq!(styles::style_index(DEFAULT_STYLE_ID), Some(DEFAULT_STYLE_INDEX));

    let mut ids: Vec<&str> = STYLES.iter().map(|s| s.id).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), STYLE_COUNT, "duplicate style id");

    for style in STYLES {
        assert!(styles::family_by_id(style.family).is_some(), "unknown family {}", style.family);
        assert!(style.drive_gain_max >= style.drive_gain_min && style.drive_gain_min >= 0.5);
        assert!(style.headroom > 0.0 && style.stages >= 1 && style.stages <= 3);
        assert!(!style.name.is_empty() && !style.description.is_empty());
    }

    // Every family has at least one style.
    for family in STYLE_FAMILIES {
        assert!(STYLES.iter().any(|s| s.family == family.id), "empty family {}", family.id);
    }
}

#[test]
fn mod_targets_round_trip_and_note_values_match_musical_time() {
    for i in 0..ModTarget::COUNT {
        let target = ModTarget::from_index(i);
        assert_eq!(target.to_index(), i);
        assert!(!target.label().is_empty());
    }
    assert_eq!(ModTarget::from_index(ModTarget::COUNT + 5), ModTarget::None);
    assert_eq!(NOTE_VALUE_LABELS.len(), NOTE_VALUE_COUNT);
    assert_eq!(NOTE_VALUE_LABELS[DEFAULT_NOTE_INDEX], "1/4");
    assert_eq!(NOTE_VALUE_LABELS[0], "1/1");
    assert_eq!(NOTE_VALUE_LABELS[NOTE_VALUE_COUNT - 1], "1/64T");
}

#[test]
fn offline_oversampling_resolves_realtime_and_hq_modes() {
    assert_eq!(
        OfflineOversampling::MatchRealtime.resolve(OversamplingFactor::X2, true),
        (OversamplingFactor::X2, false)
    );
    assert_eq!(
        OfflineOversampling::X8Hq.resolve(OversamplingFactor::X2, false),
        (OversamplingFactor::X2, false)
    );
    assert_eq!(
        OfflineOversampling::X8Hq.resolve(OversamplingFactor::X2, true),
        (OversamplingFactor::X8, true)
    );
    assert_eq!(
        OfflineOversampling::X4Hq.resolve(OversamplingFactor::X16, true),
        (OversamplingFactor::X16, true)
    );
    assert_eq!(
        OfflineOversampling::X16Hq.resolve(OversamplingFactor::Off, true),
        (OversamplingFactor::X16, true)
    );
}

fn pow(base: f64, exponent: f64) -> f64 {
    extern crate std;
    std::primitive::f64::powf(base, exponent)
}

#[test]
fn parallel_is_a_separate_circuit_choice() {
    assert_eq!(profiles::profile_index("deluxe"), Some(9));
    assert_eq!(profiles::profile_index("deluxe_parallel"), Some(16));
    assert_eq!(styles::style_index("warm_tape"), Some(6));
    assert_eq!(styles::style_index("punch_tape"), Some(38));
}
