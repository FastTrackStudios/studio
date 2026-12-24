//! A bandpass band actually band-passes.
//!
//! It used to be routed through the "gain is a flat output trim" path that
//! Notch uses, which skipped the filter entirely: a bandpass with -6 dB of
//! gain came out as a flat -6 dB across the whole spectrum. Measured against
//! Pro-Q 4 that was 97 dB of mean error — the plugin peaks at its centre and
//! is over 100 dB down two octaves away.

use crate::design::biquad::mag_db_sos;
use crate::design::{FilterType, design_filter};
use crate::runtime::band::Band;

const SR: f64 = 48_000.0;

/// Steady-state gain of a band at `freq`, in dB.
fn gain_db_at(band: &mut Band, freq: f64) -> f64 {
    let inc = std::f64::consts::TAU * freq / SR;
    let n = 48_000;
    let (mut acc_in, mut acc_out) = (0.0f64, 0.0f64);
    for i in 0..n {
        let x = (inc * f64::from(i)).sin();
        let y = band.tick(x, 0);
        if i > n / 2 {
            acc_in += x * x;
            acc_out += y * y;
        }
    }
    10.0 * (acc_out / acc_in).log10()
}

fn bandpass(gain_db: f64) -> Band {
    let mut b = Band::new();
    b.filter_type = FilterType::Bandpass;
    b.freq_hz = 1000.0;
    b.q = 2.5;
    b.gain_db = gain_db;
    b.order = 2;
    b.enabled = true;
    b.update(SR);
    b
}

#[test]
fn a_bandpass_passes_its_band_and_rejects_the_rest() {
    let mut b = bandpass(0.0);
    let centre = gain_db_at(&mut b, 1000.0);
    let mut b = bandpass(0.0);
    let low = gain_db_at(&mut b, 100.0);
    let mut b = bandpass(0.0);
    let high = gain_db_at(&mut b, 10_000.0);

    assert!(centre > -3.0, "the passband should pass ({centre:+.2} dB)");
    assert!(
        low < centre - 20.0 && high < centre - 20.0,
        "a decade either side must be rejected: {low:+.2} / {high:+.2} against \
         {centre:+.2} dB at centre",
    );
}

/// Gain on a bandpass must not replace the filter.
///
/// This is the exact failure: with gain set, the band stopped filtering and
/// became a flat trim.
#[test]
fn gain_does_not_turn_a_bandpass_into_a_flat_trim() {
    let mut b = bandpass(-6.0);
    let centre = gain_db_at(&mut b, 1000.0);
    let mut b = bandpass(-6.0);
    let far = gain_db_at(&mut b, 10_000.0);
    assert!(
        far < centre - 20.0,
        "with gain set the band stopped filtering: {far:+.2} dB out of band \
         against {centre:+.2} dB in it",
    );
}

/// 72 dB/oct is a Butterworth band-pass at every Q, not only at the four it
/// was captured at: unity across the band, and down as the analog filter is
/// outside it. At Q 2 its centre was 20 dB down, at Q 0.3 27 dB up.
#[test]
fn the_72_db_bandpass_is_butterworth_at_every_q() {
    const CENTRE: f64 = 1000.0;
    for q in [0.1, 0.3, 0.5, 0.71, 1.0, 1.4, 2.0, 2.8, 4.0, 5.7, 8.0, 10.0, 20.0, 40.0] {
        let sections = design_filter(FilterType::Bandpass, CENTRE, q, 0.0, SR, 12);
        for octaves in [-2.0, -1.0, -0.5, -0.2, 0.0, 0.2, 0.5, 1.0, 2.0] {
            let hz = CENTRE * f64::exp2(octaves);
            // Six poles a side, with Pro-Q's Q (√2 times the biquad's).
            let detune = q / std::f64::consts::SQRT_2 * (hz / CENTRE - CENTRE / hz);
            let analog = -10.0 * (1.0 + detune.powi(12)).log10();
            let digital = mag_db_sos(&sections, std::f64::consts::TAU * hz / SR);
            assert!(
                (digital - analog).abs() < 0.5,
                "Q {q} at {hz:.0} Hz: {digital:.2} dB, {analog:.2} analog"
            );
        }
    }
}

/// Turning Q moves the skirts, never the level of the band.
#[test]
fn turning_a_bandpass_q_keeps_its_centre_level() {
    for order in [2, 4, 6, 8, 12, 16] {
        for step in 0..=60 {
            let q = 0.1 * 400_f64.powf(f64::from(step) / 60.0);
            let sections = design_filter(FilterType::Bandpass, 1000.0, q, 0.0, SR, order);
            let centre = mag_db_sos(&sections, std::f64::consts::TAU * 1000.0 / SR);
            assert!(centre.abs() < 0.05, "order {order}, Q {q:.3}: {centre:.2} dB at the centre");
        }
    }
}
