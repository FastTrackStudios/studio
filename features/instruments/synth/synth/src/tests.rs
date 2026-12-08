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
fn each_parameter_sits_at_its_number() {
    let numbered = [
        (id::AMP_ATTACK, number::AMP_ATTACK),
        (id::AMP_DECAY, number::AMP_DECAY),
        (id::AMP_SUSTAIN, number::AMP_SUSTAIN),
        (id::AMP_RELEASE, number::AMP_RELEASE),
        (id::FILTER_ATTACK, number::FILTER_ATTACK),
        (id::FILTER_DECAY, number::FILTER_DECAY),
        (id::FILTER_SUSTAIN, number::FILTER_SUSTAIN),
        (id::FILTER_RELEASE, number::FILTER_RELEASE),
        (id::CUTOFF, number::CUTOFF),
        (id::RESONANCE, number::RESONANCE),
        (id::ENVELOPE_AMOUNT, number::ENVELOPE_AMOUNT),
        (id::BEND_RANGE, number::BEND_RANGE),
        (id::VIBRATO_RATE, number::VIBRATO_RATE),
        (id::VIBRATO_DEPTH, number::VIBRATO_DEPTH),
        (id::WAVE, number::WAVE),
    ];
    assert_eq!(numbered.len(), PARAMETER_COUNT);
    for (id, number) in numbered {
        assert_eq!(position(id), Some(number as usize), "{id}");
    }
}

#[test]
fn the_cutoff_travels_the_filters_exponential_scale() {
    // The native filter: normalized v is 20 · 1000^v Hz.
    let cutoff = &parameters()[number::CUTOFF as usize];
    assert!((cutoff.plain(Normalized::new(0.5)) - 20.0 * 1000.0_f64.sqrt()).abs() < 1e-6);
    assert!((cutoff.normalize(2_000.0).get() - 2.0 / 3.0).abs() < 1e-9);
    assert!((cutoff.default_position().get() - 1.0).abs() < 1e-12);
}

#[test]
fn every_other_parameter_is_linear_from_its_low_end() {
    // The oscillator maps a normalized v onto min + v · (max − min).
    for p in parameters().iter().filter(|p| p.id != ParameterId::name(id::CUTOFF)) {
        let half = p.plain(Normalized::new(0.5));
        assert!(
            (half - (p.min + p.max) / 2.0).abs() < 1e-9 || p.step_count().is_some(),
            "{:?}",
            p.id
        );
    }
}

#[test]
fn the_wave_is_a_choice_of_every_wave_starting_on_the_sine() {
    let wave = &parameters()[number::WAVE as usize];
    assert_eq!(wave.step_count(), Some(Wave::ALL.len() as u32));
    assert_eq!(wave.text(wave.default), "Sine");
    assert_eq!(wave.text(3.0), "Triangle");
    assert_eq!(Wave::at(1), Wave::Saw);
    assert_eq!(Wave::at(99), Wave::Triangle);
}
