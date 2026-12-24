//! Five design tests came from old Studio ignored, because the filters don't
//! do what they asked. In each the filter is right and the test was not;
//! these say what the filters do instead, at the design and, where the EQ
//! plays it, in the filter the EQ plays.
//!
//! - A bell is not flat at Nyquist, and neither is its analog prototype: a
//!   1 kHz, Q 1, +6 dB bell is +0.0113 dB at 24 kHz in the s-plane, +0.0370
//!   dB at Nyquist matched-z and +0.0278 dB in the bell the EQ plays. The
//!   0.01 dB asked for was less than the analog filter has.
//! - A low-pass takes Pro-Q's Q (the biquad's is Q/√2): Q 1 is the
//!   Butterworth corner, −3.01 dB, at every slope; Q 1/√2 is a biquad Q of
//!   0.5, −6.02 dB. The test asked −3 dB of Q 1/√2.
//! - Notch type 6's mode-2 fallback builds on `wp`, the low solved root, not
//!   `wz` as the test had. No filter reaches it: the only sections sent
//!   there are the shelves', types 2 and 5.
//! - A 24 dB/oct band-pass is two sections, its centre at unity. The test
//!   asked one, which falls 6 dB/oct a side: that is the 12 dB/oct one.
//! - A flat tilt at 0 dB is three identity sections, not one: the audio goes
//!   through bit for bit.

use std::f64::consts::{FRAC_1_SQRT_2, PI};

use crate::FilterType;
use crate::design::biquad::mag_db_sos;
use crate::design::design_filter;
use crate::design::mzt::{design_lowpass, design_peak};
use crate::design::per_section::{Prototype, compute_notch_type46_parameters};
use crate::runtime::band::Band;

const RATE: f64 = 48_000.0;

/// The level `sections` give a tone at `hz`, dB.
fn level_db(sections: &[[f64; 6]], hz: f64) -> f64 {
    mag_db_sos(sections, 2.0 * PI * hz / RATE)
}

/// The analog bell's level at `f` (RBJ's peaking prototype), in dB.
fn analog_bell_db(f: f64, centre: f64, q: f64, gain_db: f64) -> f64 {
    let a = 10_f64.powf(gain_db / 40.0);
    let w = f / centre;
    let real = 1.0 - w * w;
    let numerator = real * real + (w * a / q).powi(2);
    let denominator = real * real + (w / (a * q)).powi(2);
    10.0 * (numerator / denominator).log10()
}

#[test]
fn the_mzt_bell_at_nyquist_is_above_its_analog_prototype_not_flat() {
    let analog = analog_bell_db(RATE / 2.0, 1000.0, 1.0, 6.0);
    let digital = mag_db_sos(&[design_peak(1000.0, 1.0, 6.0, RATE)], PI - 1e-6);
    assert!((analog - 0.0113).abs() < 1e-4, "the analog bell at 24 kHz: {analog:.5} dB");
    assert!((digital - 0.0370).abs() < 1e-4, "matched-z at Nyquist: {digital:.5} dB");
    let cut = mag_db_sos(&[design_peak(1000.0, 1.0, -6.0, RATE)], PI - 1e-6);
    assert!((cut + digital).abs() < 1e-9, "a cut mirrors the boost: {cut:.5} dB");
}

#[test]
fn the_bell_the_eq_plays_is_nearer_its_analog_prototype_at_nyquist() {
    let bell = |gain_db| design_filter(FilterType::Peak, 1000.0, 1.0, gain_db, RATE, 2);
    let boost = mag_db_sos(&bell(6.0), PI - 1e-6);
    let cut = mag_db_sos(&bell(-6.0), PI - 1e-6);
    assert!((boost - 0.0278).abs() < 1e-4, "at Nyquist: {boost:.5} dB");
    assert!((cut + boost).abs() < 1e-6, "a cut mirrors the boost: {cut:.5} dB");
    assert!((level_db(&bell(6.0), 1000.0) - 6.0).abs() < 1e-3);
}

#[test]
fn design_lowpass_takes_pro_qs_q_so_q_1_is_butterworth() {
    let corner = 2.0 * PI * 1000.0 / RATE;
    let butterworth = mag_db_sos(&[design_lowpass(1000.0, 1.0, RATE)], corner);
    let over_damped = mag_db_sos(&[design_lowpass(1000.0, FRAC_1_SQRT_2, RATE)], corner);
    assert!((butterworth + 3.0103).abs() < 1e-3, "Q 1: {butterworth:.4} dB");
    assert!((over_damped + 6.0206).abs() < 1e-3, "Q 1/√2: {over_damped:.4} dB");
}

#[test]
fn the_low_pass_the_eq_plays_is_3_db_down_at_its_corner_at_q_1_at_every_slope() {
    for corner in [100.0, 1000.0, 10_000.0] {
        for order in [2, 4, 8, 12, 16] {
            let level = |q| level_db(&design_filter(FilterType::Lowpass, corner, q, 0.0, RATE, order), corner);
            let (butterworth, over_damped) = (level(1.0), level(FRAC_1_SQRT_2));
            assert!(
                (butterworth + 3.0103).abs() < 1e-3,
                "{corner} Hz, order {order}, Q 1: {butterworth:.4} dB"
            );
            assert!(
                (over_damped + 6.0206).abs() < 1e-3,
                "{corner} Hz, order {order}, Q 1/√2: {over_damped:.4} dB"
            );
        }
    }
}

#[test]
fn notch_type_6s_fallback_builds_on_the_low_root() {
    let mut proto = Prototype {
        section_type: 6,
        mode: 2,
        wp: 0.123,
        wz: 0.4,
        alpha_scratch_8c: 0.6,
        alpha_scratch_94: 0.1,
        ..Prototype::default()
    };
    compute_notch_type46_parameters(&mut proto);
    // fv8 = clamp(0.6² / 4 + 0.1, 0.1, 0.8) = 0.19, in f32 as the binary has it.
    let fv8 = (0.6_f32 * 0.6).mul_add(0.25, 0.1).clamp(0.1, 0.8);
    assert_eq!(proto.wp.to_bits(), 0.123_f64.to_bits());
    assert_eq!(proto.wz.to_bits(), ((1.0 - f64::from(fv8)) * 0.123).to_bits());
    assert_eq!(proto.wt.to_bits(), ((1.0 - f64::from(fv8 * 0.05)) * 0.123).to_bits());
}

#[test]
fn a_slope_4_band_pass_is_two_sections_at_unity_in_the_centre() {
    let sections = design_filter(FilterType::Bandpass, 1000.0, 2.0, 0.0, RATE, 4);
    let centre = mag_db_sos(&sections, 2.0 * PI * 1000.0 / RATE);
    assert_eq!(sections.len(), 2);
    assert!(centre.abs() < 0.01, "the centre: {centre} dB");
}

/// Why it takes two: a section falls 6 dB an octave on each side.
#[test]
fn a_band_pass_falls_half_its_slope_on_each_side() {
    for (order, sections, side_db) in [(2, 1, 6.0), (4, 2, 12.0), (6, 3, 18.0)] {
        let band = design_filter(FilterType::Bandpass, 1000.0, 2.0, 0.0, RATE, order);
        let fall = level_db(&band, 62.5) - level_db(&band, 31.25);
        assert_eq!(band.len(), sections, "order {order}");
        assert!((fall - side_db).abs() < 0.2, "order {order}: {fall:.3} dB an octave");
    }
}

#[test]
fn a_flat_tilt_at_0_db_is_three_identity_sections() {
    let sections = design_filter(FilterType::FlatTilt, 1000.0, 1.0, 0.0, RATE, 2);
    assert_eq!(sections.len(), 3);
    assert!(sections.iter().all(|s| *s == [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]), "{sections:?}");
}

#[test]
fn a_flat_tilt_at_0_db_passes_audio_bit_for_bit() {
    let mut band = Band::new();
    band.filter_type = FilterType::FlatTilt;
    band.freq_hz = 1000.0;
    band.q = 1.0;
    band.gain_db = 0.0;
    band.order = 2;
    band.enabled = true;
    band.update(RATE);
    for i in 1..4800 {
        let input = (f64::from(i) * 0.37).sin() * 0.8;
        for channel in 0..2 {
            assert_eq!(band.tick(input, channel).to_bits(), input.to_bits(), "sample {i}");
        }
    }
}
