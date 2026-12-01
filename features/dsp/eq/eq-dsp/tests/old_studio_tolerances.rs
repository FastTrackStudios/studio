//! What the five ignored design tests (inherited, ignored, from old Studio's
//! `features/dsp/eq` at `b79cf3475^`; the design code is old Studio's, token
//! for token) really meet, measured:
//!
//! - The MZT bell is not flat at Nyquist, and neither is its analog
//!   prototype: a 1 kHz, Q 1, +6 dB bell is +0.0113 dB at 24 kHz in the
//!   s-plane and +0.0370 dB at Nyquist matched-z (about 3.3 times the analog
//!   residual, rising with frequency). The 0.01 dB tolerance asked for less
//!   than the analog filter has.
//! - `design_lowpass` takes Pro-Q's Q (the biquad's is Q/√2): Q 1 is the
//!   Butterworth corner, −3.01 dB; Q 1/√2 is a biquad Q of 0.5, −6.02 dB.
//! - Notch type 6's mode-2 fallback builds on `wp`, the low solved root
//!   (the port's later reading of the decompile), not `wz` as the test had.
//! - A slope-4 band-pass is two sections, its centre at unity.
//! - A flat tilt at 0 dB is three identity sections: exactly flat.

use std::f64::consts::{FRAC_1_SQRT_2, PI};

use eq_dsp::FilterType;
use eq_dsp::design::biquad::mag_db_sos;
use eq_dsp::design::design_filter;
use eq_dsp::design::mzt::{design_lowpass, design_peak};
use eq_dsp::design::per_section::{Prototype, compute_notch_type46_parameters};

const RATE: f64 = 48_000.0;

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
fn design_lowpass_takes_pro_qs_q_so_q_1_is_butterworth() {
    let corner = 2.0 * PI * 1000.0 / RATE;
    let butterworth = mag_db_sos(&[design_lowpass(1000.0, 1.0, RATE)], corner);
    let over_damped = mag_db_sos(&[design_lowpass(1000.0, FRAC_1_SQRT_2, RATE)], corner);
    assert!((butterworth + 3.0103).abs() < 1e-3, "Q 1: {butterworth:.4} dB");
    assert!((over_damped + 6.0206).abs() < 1e-3, "Q 1/√2: {over_damped:.4} dB");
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

#[test]
fn a_flat_tilt_at_0_db_is_three_identity_sections() {
    let sections = design_filter(FilterType::FlatTilt, 1000.0, 1.0, 0.0, RATE, 2);
    assert_eq!(sections.len(), 3);
    assert!(sections.iter().all(|s| *s == [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]), "{sections:?}");
}
