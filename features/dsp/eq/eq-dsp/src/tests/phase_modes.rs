//! Analytic s-domain reference tests for phase modes, Nyquist decramping,
//! proportional Q, and output phase inversion.

use std::f64::consts::PI;

use crate::math::zpk::Complex;
use crate::{BandConfig, CutSlope, EqConfig, EqProcessor, Filter, ProcessSpec, ProportionalQ, Steepness};

const SR: f64 = 48_000.0;

/// Exact continuous-time 2nd-order analog Bell prototype H(jω).
/// `design_filter` takes Pro-Q's Q convention where Q = 1.0 corresponds to
/// analog biquad Q = 1/√2 (Butterworth).
fn analog_bell_response(f: f64, f0: f64, gain_db: f64, q_proq: f64) -> Complex {
    let a = 10.0_f64.powf(gain_db / 40.0);
    let q_analog = q_proq * std::f64::consts::FRAC_1_SQRT_2;
    let s = Complex::new(0.0, f / f0);
    let s2 = s * s;
    let num = s2 + s * (a / q_analog) + Complex::ONE;
    let den = s2 + s * (1.0 / (a * q_analog)) + Complex::ONE;
    num / den
}

/// Exact continuous-time 2nd-order Butterworth High-Shelf analog prototype H(jω).
fn analog_high_shelf_response(f: f64, f0: f64, gain_db: f64, q_proq: f64) -> Complex {
    let a = 10.0_f64.powf(gain_db / 40.0);
    let sqrt_a = a.sqrt();
    let q_analog = q_proq * std::f64::consts::FRAC_1_SQRT_2;
    let s = Complex::new(0.0, f / f0);
    let s2 = s * s;
    let num = Complex::new(a, 0.0) * (s2 * a + s * (sqrt_a / q_analog) + Complex::ONE);
    let den = s2 + s * (sqrt_a / q_analog) + Complex::new(a, 0.0);
    num / den
}

/// Exact continuous-time 2nd-order Butterworth Low-Pass analog prototype H(jω).
fn analog_lowpass_response(f: f64, f0: f64, q_proq: f64) -> Complex {
    let q_analog = q_proq * std::f64::consts::FRAC_1_SQRT_2;
    let s = Complex::new(0.0, f / f0);
    let s2 = s * s;
    Complex::ONE / (s2 + s * (1.0 / q_analog) + Complex::ONE)
}

/// Exact continuous-time 2nd-order Butterworth High-Pass analog prototype H(jω).
fn analog_highpass_response(f: f64, f0: f64, q_proq: f64) -> Complex {
    let q_analog = q_proq * std::f64::consts::FRAC_1_SQRT_2;
    let s = Complex::new(0.0, f / f0);
    let s2 = s * s;
    s2 / (s2 + s * (1.0 / q_analog) + Complex::ONE)
}

fn mag_db(h: Complex) -> f64 {
    20.0 * h.mag().max(1e-30).log10()
}

#[test]
fn zero_latency_bell_is_decramped_near_nyquist() {
    // At 12 kHz and 16 kHz (@48 kHz), a naive bilinear Bell collapses to 0 dB at Nyquist
    // and narrows dramatically above fc. An analog-matched decramped Bell tracks the
    // analog s-domain prototype closely all the way up to 20 kHz.
    for &(fc, gain_db, q) in &[(12_000.0, 6.0, 1.0), (16_000.0, -6.0, 1.5)] {
        let filter = Filter::Bell {
            frequency_hz: fc,
            gain_db,
            q,
            steepness: Steepness::Order2,
        }
        .prepare(SR)
        .unwrap();

        let mut max_err_db = 0.0_f64;
        for &probe in &[200.0, 2_000.0, 8_000.0, fc, 18_000.0, 20_000.0] {
            let got = filter.magnitude_db(probe).unwrap();
            let want = mag_db(analog_bell_response(probe, fc, gain_db, q));
            max_err_db = max_err_db.max((got - want).abs());
        }
        assert!(
            max_err_db < 0.75,
            "Zero Latency Bell ({fc} Hz, {gain_db:+} dB, Q={q}) cramped near Nyquist: max error {max_err_db:.3} dB"
        );
    }
}

#[test]
fn zero_latency_high_shelf_and_cuts_decramp_near_nyquist() {
    // High shelf at 10 kHz (+6 dB) should stay close to +6 dB at 20 kHz rather than cramping.
    let hs = Filter::HighShelf {
        frequency_hz: 10_000.0,
        gain_db: 6.0,
        q: 1.0,
        steepness: Steepness::Order2,
    }
    .prepare(SR)
    .unwrap();
    for &probe in &[500.0, 5_000.0, 10_000.0, 16_000.0, 20_000.0] {
        let got = hs.magnitude_db(probe).unwrap();
        let want = mag_db(analog_high_shelf_response(probe, 10_000.0, 6.0, 1.0));
        assert!(
            (got - want).abs() < 1.0,
            "HighShelf @ {probe} Hz: got {got:.3} dB, analog {want:.3} dB"
        );
    }

    // Low pass at 12 kHz (12 dB/oct): decramped MZT avoids the infinite bilinear drop at Nyquist
    // and tracks the analog Butterworth skirt up through 20 kHz.
    let lp = Filter::LowPass {
        frequency_hz: 12_000.0,
        q: 1.0,
        slope: CutSlope::DbPerOctave(12.0),
    }
    .prepare(SR)
    .unwrap();
    for &probe in &[1_000.0, 6_000.0, 12_000.0, 16_000.0, 20_000.0] {
        let got = lp.magnitude_db(probe).unwrap();
        let want = mag_db(analog_lowpass_response(probe, 12_000.0, 1.0));
        assert!(
            (got - want).abs() < 1.0,
            "LowPass @ {probe} Hz: got {got:.3} dB, analog {want:.3} dB"
        );
    }

    // High pass at 12 kHz (12 dB/oct): tracks analog Butterworth prototype.
    let hp = Filter::HighPass {
        frequency_hz: 12_000.0,
        q: 1.0,
        slope: CutSlope::DbPerOctave(12.0),
    }
    .prepare(SR)
    .unwrap();
    for &probe in &[1_000.0, 6_000.0, 12_000.0, 16_000.0, 20_000.0] {
        let got = hp.magnitude_db(probe).unwrap();
        let want = mag_db(analog_highpass_response(probe, 12_000.0, 1.0));
        assert!(
            (got - want).abs() < 1.0,
            "HighPass @ {probe} Hz: got {got:.3} dB, analog {want:.3} dB"
        );
    }
}

#[test]
fn proportional_q_narrows_bell_with_gain_and_leaves_shelves_unchanged() {
    let spec = ProcessSpec::new(SR, 512).unwrap();

    // Measure skirt attenuation 1 octave away (2 kHz) for a 1 kHz +12 dB bell:
    // higher effective Q means less boost 1 octave away.
    let skirt_boost = |mode: ProportionalQ, gain_db: f64| -> f64 {
        let mut cfg = EqConfig::new();
        cfg.proportional_q = mode;
        cfg.add_band(BandConfig::bell(1_000.0, gain_db, 1.0)).unwrap();
        let prepared = cfg.prepare(spec).unwrap();
        mag_db(prepared.base_response(2_000.0).unwrap().ll)
    };

    let off_12 = skirt_boost(ProportionalQ::Off, 12.0);
    let gain_q_12 = skirt_boost(ProportionalQ::GainQ, 12.0);
    let classic_12 = skirt_boost(ProportionalQ::Classic, 12.0);
    assert!(
        gain_q_12 < off_12 - 1.0,
        "GainQ should narrow a +12 dB bell: off={off_12:.2} dB, gain_q={gain_q_12:.2} dB"
    );
    assert!(
        classic_12 < off_12 - 1.0,
        "Classic proportional Q should narrow a +12 dB bell: off={off_12:.2} dB, classic={classic_12:.2} dB"
    );

    // Classic proportional Q is wider than Off at gentle +2 dB boost.
    let off_2 = skirt_boost(ProportionalQ::Off, 2.0);
    let classic_2 = skirt_boost(ProportionalQ::Classic, 2.0);
    assert!(
        classic_2 > off_2 + 0.05,
        "Classic proportional Q should be wider at +2 dB: off={off_2:.3} dB, classic={classic_2:.3} dB"
    );

    // Non-Bell shapes (HighShelf) are unaffected by ProportionalQ.
    let shelf_mag = |mode: ProportionalQ| -> f64 {
        let mut cfg = EqConfig::new();
        cfg.proportional_q = mode;
        cfg.add_band(BandConfig::new(Filter::HighShelf {
            frequency_hz: 2_000.0,
            gain_db: 12.0,
            q: 0.707,
            steepness: Steepness::Order2,
        }))
        .unwrap();
        let prepared = cfg.prepare(spec).unwrap();
        mag_db(prepared.base_response(1_500.0).unwrap().ll)
    };
    assert!((shelf_mag(ProportionalQ::Off) - shelf_mag(ProportionalQ::Classic)).abs() < 1e-12);
}

#[test]
fn phase_invert_flips_output_polarity_exactly() {
    let spec = ProcessSpec::new(SR, 256).unwrap();
    let mut cfg = EqConfig::new();
    cfg.output.phase_invert = true;
    let prepared = cfg.prepare(spec).unwrap();
    let mut proc = EqProcessor::new(&prepared).unwrap();

    let mut left: Vec<f64> = (0..256).map(|i| (2.0 * PI * 440.0 * i as f64 / SR).sin()).collect();
    let mut right: Vec<f64> = (0..256).map(|i| (2.0 * PI * 880.0 * i as f64 / SR).cos()).collect();
    let expected_l: Vec<f64> = left.iter().map(|x| -*x).collect();
    let expected_r: Vec<f64> = right.iter().map(|x| -*x).collect();

    proc.process_stereo(&mut left, &mut right).unwrap();
    assert_eq!(left, expected_l);
    assert_eq!(right, expected_r);
}
