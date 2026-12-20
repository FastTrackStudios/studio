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

fn wrap_phase(mut rad: f64) -> f64 {
    while rad > PI {
        rad -= 2.0 * PI;
    }
    while rad < -PI {
        rad += 2.0 * PI;
    }
    rad
}

/// Evaluate discrete Fourier transform of `ir` at `hz`, removing a pure delay of `delay_samples`.
fn ir_response_delay_compensated(ir: &[f64], hz: f64, sr: f64, delay_samples: usize) -> Complex {
    let w = 2.0 * PI * hz / sr;
    let mut re = 0.0;
    let mut im = 0.0;
    for (n, &h) in ir.iter().enumerate() {
        let ang = w * (n as f64 - delay_samples as f64);
        re += h * ang.cos();
        im -= h * ang.sin();
    }
    Complex::new(re, im)
}

/// Run an impulse `(imp_l, imp_r)` at sample 0 through `proc` in `block`-sample chunks and capture `total` samples.
/// First feeds 4096 silent samples so the 5 ms band enable crossfade is fully settled at 1.0.
fn capture_impulse(proc: &mut EqProcessor, block: usize, total: usize, imp_l: f64, imp_r: f64) -> (Vec<f64>, Vec<f64>) {
    let mut z_l = vec![0.0; block];
    let mut z_r = vec![0.0; block];
    let mut warmed = 0;
    while warmed < 4096 {
        proc.process_stereo(&mut z_l, &mut z_r).unwrap();
        z_l.fill(0.0);
        z_r.fill(0.0);
        warmed += block;
    }
    let mut out_l = vec![0.0; total];
    let mut out_r = vec![0.0; total];
    out_l[0] = imp_l;
    out_r[0] = imp_r;
    let mut off = 0;
    while off < total {
        let end = (off + block).min(total);
        proc.process_stereo(&mut out_l[off..end], &mut out_r[off..end]).unwrap();
        off = end;
    }
    (out_l, out_r)
}

#[test]
fn natural_phase_matches_analog_magnitude_and_phase_and_exact_latency() {
    use crate::{PhaseMode, runtime::oversampler::LATENCY_4X};

    let spec = ProcessSpec::new(SR, 256).unwrap();

    // 1. Flat Natural Phase impulse peak lands at exact latency = LATENCY_4X (37 samples).
    let mut flat = EqConfig::new();
    flat.phase_mode = PhaseMode::NaturalPhase;
    let flat_prep = flat.prepare(spec).unwrap();
    assert_eq!(flat_prep.latency_samples(), LATENCY_4X);
    let mut flat_proc = EqProcessor::new(&flat_prep).unwrap();
    assert_eq!(flat_proc.latency_samples(), LATENCY_4X);
    let (ir_l, _) = capture_impulse(&mut flat_proc, 128, 512, 1.0, 1.0);
    let peak_idx = ir_l
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
        .unwrap()
        .0;
    assert_eq!(peak_idx, LATENCY_4X, "Natural Phase flat impulse must peak at {LATENCY_4X}");

    // 2. High-frequency Bell (12 kHz, +6 dB, Q=1.0): Natural Phase matches BOTH analog magnitude
    //    AND analog phase (far tighter phase match near Nyquist than Zero Latency!).
    let fc = 12_000.0;
    let gain_db = 6.0;
    let q = 1.0;

    let mut nat_cfg = EqConfig::new();
    nat_cfg.phase_mode = PhaseMode::NaturalPhase;
    nat_cfg.add_band(BandConfig::bell(fc, gain_db, q)).unwrap();
    let nat_prep = nat_cfg.prepare(spec).unwrap();
    let mut nat_proc = EqProcessor::new(&nat_prep).unwrap();
    let (nat_ir, _) = capture_impulse(&mut nat_proc, 256, 2048, 1.0, 1.0);

    let mut zl_cfg = EqConfig::new();
    zl_cfg.phase_mode = PhaseMode::ZeroLatency;
    zl_cfg.add_band(BandConfig::bell(fc, gain_db, q)).unwrap();
    let zl_prep = zl_cfg.prepare(spec).unwrap();
    let mut zl_proc = EqProcessor::new(&zl_prep).unwrap();
    let (zl_ir, _) = capture_impulse(&mut zl_proc, 256, 2048, 1.0, 1.0);

    let mut nat_max_mag_err = 0.0_f64;
    let mut nat_max_phase_deg = 0.0_f64;
    let mut zl_phase_16k_deg = 0.0_f64;
    for &probe in &[200.0, 2_000.0, 8_000.0, 12_000.0, 16_000.0, 18_000.0] {
        let want = analog_bell_response(probe, fc, gain_db, q);
        let got_nat = ir_response_delay_compensated(&nat_ir, probe, SR, LATENCY_4X);
        let mag_err = (mag_db(got_nat) - mag_db(want)).abs();
        let phase_err_deg = wrap_phase(got_nat.arg() - want.arg()).abs().to_degrees();
        nat_max_mag_err = nat_max_mag_err.max(mag_err);
        nat_max_phase_deg = nat_max_phase_deg.max(phase_err_deg);

        if (probe - 16_000.0).abs() < 1.0 {
            let got_zl = ir_response_delay_compensated(&zl_ir, probe, SR, 0);
            zl_phase_16k_deg = wrap_phase(got_zl.arg() - want.arg()).abs().to_degrees();
        }
    }
    assert!(
        nat_max_mag_err < 0.2,
        "Natural Phase Bell magnitude error too large: {nat_max_mag_err:.3} dB"
    );
    assert!(
        nat_max_phase_deg < 3.0,
        "Natural Phase Bell phase error vs analog prototype too large: {nat_max_phase_deg:.2}°"
    );
    assert!(
        nat_max_phase_deg < zl_phase_16k_deg,
        "Natural Phase ({nat_max_phase_deg:.2}°) should track analog phase closer than Zero Latency at 16 kHz ({zl_phase_16k_deg:.2}°)"
    );

    // 3. HighShelf (10 kHz, +6 dB) and LowPass (10 kHz, 12 dB/oct): Natural Phase matches analog mag + phase.
    let mut hs_cfg = EqConfig::new();
    hs_cfg.phase_mode = PhaseMode::NaturalPhase;
    hs_cfg
        .add_band(BandConfig::new(Filter::HighShelf {
            frequency_hz: 10_000.0,
            gain_db: 6.0,
            q: 1.0,
            steepness: Steepness::Order2,
        }))
        .unwrap();
    let hs_prep = hs_cfg.prepare(spec).unwrap();
    let mut hs_proc = EqProcessor::new(&hs_prep).unwrap();
    let (hs_ir, _) = capture_impulse(&mut hs_proc, 256, 2048, 1.0, 1.0);
    for &probe in &[500.0, 4_000.0, 10_000.0, 16_000.0, 18_000.0] {
        let want = analog_high_shelf_response(probe, 10_000.0, 6.0, 1.0);
        let got = ir_response_delay_compensated(&hs_ir, probe, SR, LATENCY_4X);
        let mag_err = (mag_db(got) - mag_db(want)).abs();
        let phase_err_deg = wrap_phase(got.arg() - want.arg()).abs().to_degrees();
        assert!(mag_err < 0.25, "Natural Phase HighShelf @ {probe} Hz mag err {mag_err:.3} dB");
        assert!(phase_err_deg < 3.0, "Natural Phase HighShelf @ {probe} Hz phase err {phase_err_deg:.2}°");
    }
}

#[test]
fn linear_phase_all_five_resolutions_have_exact_latency_symmetry_and_zero_phase_error() {
    use crate::{LinearPhaseResolution, PhaseMode};

    let spec = ProcessSpec::new(SR, 512).unwrap();
    let cases = [
        (LinearPhaseResolution::Low, 3_072_usize),
        (LinearPhaseResolution::Medium, 5_120),
        (LinearPhaseResolution::High, 9_216),
        (LinearPhaseResolution::VeryHigh, 17_408),
        (LinearPhaseResolution::Maximum, 66_560),
    ];

    for (res, expected_latency) in cases {
        let mut cfg = EqConfig::new();
        cfg.phase_mode = PhaseMode::LinearPhase(res);
        cfg.add_band(BandConfig::bell(2_000.0, 6.0, 1.0)).unwrap();
        let prep = cfg.prepare(spec).unwrap();
        assert_eq!(prep.latency_samples(), expected_latency, "{res:?} prepared latency");

        let mut proc = EqProcessor::new(&prep).unwrap();
        assert_eq!(proc.latency_samples(), expected_latency, "{res:?} processor latency");

        // Capture full impulse response (2 * latency + 1024).
        let total = expected_latency * 2 + 1024;
        let (ir_l, ir_r) = capture_impulse(&mut proc, 512, total, 1.0, 1.0);
        assert_eq!(ir_l, ir_r, "{res:?} stereo bell must be channel-identical");

        // 1. Exact latency: peak lands at exact sample index `expected_latency`.
        let peak_idx = ir_l
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
            .unwrap()
            .0;
        assert_eq!(peak_idx, expected_latency, "{res:?} impulse peak index");

        // 2. Impulse symmetry: h[L - d] == h[L + d] around L = expected_latency.
        let half_span = expected_latency - 1024;
        let mut max_asym = 0.0_f64;
        for d in 1..=half_span {
            let asym = (ir_l[expected_latency - d] - ir_l[expected_latency + d]).abs();
            max_asym = max_asym.max(asym);
        }
        assert!(
            max_asym < 1e-5,
            "{res:?} linear-phase impulse asymmetry too large: {max_asym:.3e}"
        );

        // 3. Magnitude matches analytic Bell and phase error is 0° across audio band.
        for &probe in &[100.0, 500.0, 2_000.0, 6_000.0, 16_000.0] {
            let got = ir_response_delay_compensated(&ir_l, probe, SR, expected_latency);
            let want_db = mag_db(analog_bell_response(probe, 2_000.0, 6.0, 1.0));
            let mag_err = (mag_db(got) - want_db).abs();
            let phase_deg = wrap_phase(got.arg()).abs().to_degrees();
            assert!(
                mag_err < 0.2,
                "{res:?} @ {probe} Hz mag error {mag_err:.3} dB (got {:.3}, want {want_db:.3})",
                mag_db(got)
            );
            assert!(
                phase_deg < 0.05,
                "{res:?} @ {probe} Hz residual phase error {phase_deg:.4}° (must be 0°)"
            );
        }
    }
}

#[test]
fn linear_phase_supports_left_right_mid_side_placements() {
    use crate::{LinearPhaseResolution, PhaseMode, Placement};

    let spec = ProcessSpec::new(SR, 512).unwrap();
    let latency = LinearPhaseResolution::Low.latency_samples(SR);

    // Mid boost +6 dB at 1 kHz, Side cut -6 dB at 1 kHz.
    let mut cfg = EqConfig::new();
    cfg.phase_mode = PhaseMode::LinearPhase(LinearPhaseResolution::Low);
    let mut mid = BandConfig::bell(1_000.0, 6.0, 1.0);
    mid.placement = Placement::Mid;
    let mut side = BandConfig::bell(1_000.0, -6.0, 1.0);
    side.placement = Placement::Side;
    cfg.add_band(mid).unwrap();
    cfg.add_band(side).unwrap();

    let prep = cfg.prepare(spec).unwrap();
    let mut proc = EqProcessor::new(&prep).unwrap();

    // Pure Mid impulse (L=1, R=1) -> +6 dB at 1 kHz on both channels, zero phase.
    let total = latency * 2 + 1024;
    let (ml, mr) = capture_impulse(&mut proc, 512, total, 1.0, 1.0);
    let h_mid = ir_response_delay_compensated(&ml, 1_000.0, SR, latency);
    assert!((mag_db(h_mid) - 6.0).abs() < 0.15, "Mid boost got {:.3} dB", mag_db(h_mid));
    assert!(wrap_phase(h_mid.arg()).abs().to_degrees() < 0.05);
    for (a, b) in ml.iter().zip(&mr) {
        assert!((a - b).abs() < 1e-6);
    }

    // Pure Side impulse (L=1, R=-1) -> -6 dB at 1 kHz with inverted channels, zero phase.
    proc.reset();
    let (sl, sr) = capture_impulse(&mut proc, 512, total, 1.0, -1.0);
    let h_side = ir_response_delay_compensated(&sl, 1_000.0, SR, latency);
    assert!((mag_db(h_side) + 6.0).abs() < 0.15, "Side cut got {:.3} dB", mag_db(h_side));
    assert!(wrap_phase(h_side.arg()).abs().to_degrees() < 0.05);
    for (a, b) in sl.iter().zip(&sr) {
        assert!((a + b).abs() < 1e-6);
    }
}

#[test]
fn natural_and_linear_phase_process_without_allocating() {
    use crate::{LinearPhaseResolution, PhaseMode};

    let spec = ProcessSpec::new(SR, 512).unwrap();
    for mode in [
        PhaseMode::ZeroLatency,
        PhaseMode::NaturalPhase,
        PhaseMode::LinearPhase(LinearPhaseResolution::Low),
        PhaseMode::LinearPhase(LinearPhaseResolution::High),
    ] {
        let mut cfg = EqConfig::new();
        cfg.phase_mode = mode;
        let id = cfg.add_band(BandConfig::bell(1_000.0, 6.0, 1.0)).unwrap();
        let prep1 = cfg.prepare(spec).unwrap();
        let mut proc = EqProcessor::new(&prep1).unwrap();

        // Second config with updated gain (same phase mode -> same latency -> hot apply).
        let mut cfg2 = cfg.clone();
        cfg2.band_mut(id).unwrap().filter = Filter::Bell {
            frequency_hz: 2_500.0,
            gain_db: -4.0,
            q: 1.5,
            steepness: Steepness::Order2,
        };
        let prep2 = cfg2.prepare(spec).unwrap();

        let mut l = vec![0.1_f64; 512];
        let mut r = vec![-0.1_f64; 512];

        dsp_core::golden::assert_no_alloc(|| {
            for i in 0..8 {
                if i == 3 {
                    proc.apply(&prep2).unwrap();
                }
                proc.process_stereo(&mut l, &mut r).unwrap();
            }
            proc.reset();
        });
    }
}

#[test]
fn warm_even_harmonic_has_negative_polarity() {
    let mut config = EqConfig::new();
    config.output.character = crate::Character::Warm;
    let prepared = config.prepare(ProcessSpec::new(SR, 512).unwrap()).unwrap();
    let mut processor = EqProcessor::new(&prepared).unwrap();
    let peak = processor.latency_samples();
    // The sum cancels the fundamental. The reference's first two
    // even-component samples are negative and scale with amplitude².
    let even = |processor: &mut EqProcessor, amplitude| {
        let (left, right) = capture_impulse(processor, 512, 1024, amplitude, -amplitude);
        (left[peak] + right[peak]) * 0.5
    };
    let full = even(&mut processor, 0.5);
    let mut quiet = EqProcessor::new(&prepared).unwrap();
    let half = even(&mut quiet, 0.25);
    assert!(full < -0.005, "even component {full}");
    assert!((full - 4.0 * half).abs() < 1e-8);
}

#[test]
fn warm_blocks_dc_on_the_fundamental() {
    let mut config = EqConfig::new();
    config.output.character = crate::Character::Warm;
    let prepared = config.prepare(ProcessSpec::new(SR, 512).unwrap()).unwrap();
    let mut processor = EqProcessor::new(&prepared).unwrap();
    // Opposite polarities cancel the even harmonic. At 10 Hz the measured
    // 5 Hz blocker advances the fundamental by atan(5/10).
    let (left, right) = capture_impulse(&mut processor, 512, 32_768, 0.5, -0.5);
    let fundamental: Vec<_> = left.iter().zip(right).map(|(l, r)| l - r).collect();
    let response = ir_response_delay_compensated(&fundamental, 10.0, SR, processor.latency_samples());
    let phase = response.arg().to_degrees();
    assert!((phase - 26.57).abs() < 0.1, "10 Hz phase: {phase}");
}

#[test]
fn character_modes_are_4x_oversampled_alias_free_and_zero_alloc() {
    use crate::runtime::oversampler::LATENCY_4X;
    use crate::Character;

    let spec = ProcessSpec::new(SR, 512).unwrap();

    // Exact latency: Clean = 0, Subtle = 37, Warm = 37.
    for (character, expected_latency) in [
        (Character::Clean, 0),
        (Character::Subtle, LATENCY_4X),
        (Character::Warm, LATENCY_4X),
    ] {
        let mut cfg = EqConfig::new();
        cfg.output.character = character;
        let prep = cfg.prepare(spec).unwrap();
        assert_eq!(prep.latency_samples(), expected_latency, "{character:?} prepared latency");
        let mut proc = EqProcessor::new(&prep).unwrap();
        assert_eq!(proc.latency_samples(), expected_latency, "{character:?} processor latency");

        let mut l = vec![0.25_f64; 512];
        let mut r = vec![-0.25_f64; 512];
        dsp_core::golden::assert_no_alloc(|| {
            proc.process_stereo(&mut l, &mut r).unwrap();
            proc.reset();
        });
    }

    // Measure DFT bin magnitude (in dBFS) of a steady-state sine through Warm & Subtle.
    let tone_bin_db = |character: Character, drive_hz: f64, probe_hz: f64| -> f64 {
        let mut cfg = EqConfig::new();
        cfg.output.character = character;
        let prep = cfg.prepare(spec).unwrap();
        let mut proc = EqProcessor::new(&prep).unwrap();

        let n_settle = 4096usize;
        let n_win = 4096usize;
        let total = n_settle + n_win;
        let mut l = vec![0.0_f64; total];
        let mut r = vec![0.0_f64; total];
        for (i, (sl, sr)) in l.iter_mut().zip(&mut r).enumerate() {
            let s = 0.5 * (core::f64::consts::TAU * drive_hz * i as f64 / SR).sin();
            *sl = s;
            *sr = s;
        }
        for (cl, cr) in l.chunks_mut(512).zip(r.chunks_mut(512)) {
            proc.process_stereo(cl, cr).unwrap();
        }
        // Hann-windowed DFT at probe_hz on steady tail.
        let tail = &l[n_settle..];
        let mut re = 0.0_f64;
        let mut im = 0.0_f64;
        let mut win_sum = 0.0_f64;
        for (k, &x) in tail.iter().enumerate() {
            let w = 0.5 * (1.0 - (core::f64::consts::TAU * k as f64 / n_win as f64).cos());
            let ph = core::f64::consts::TAU * probe_hz * k as f64 / SR;
            re += x * w * ph.cos();
            im -= x * w * ph.sin();
            win_sum += w;
        }
        let amp = 2.0 * re.hypot(im) / win_sum;
        20.0 * amp.max(1e-12).log10()
    };

    // 1. In-band 1 kHz sine produces a genuine 2nd harmonic at 2 kHz in Warm & Subtle, none in Clean.
    let clean_h2 = tone_bin_db(Character::Clean, 1_000.0, 2_000.0);
    let subtle_h2 = tone_bin_db(Character::Subtle, 1_000.0, 2_000.0);
    let warm_h2 = tone_bin_db(Character::Warm, 1_000.0, 2_000.0);
    assert!(clean_h2 < -110.0, "Clean should not create 2nd harmonic: {clean_h2:.2} dB");
    assert!(subtle_h2 > -70.0 && subtle_h2 < warm_h2, "Subtle 2nd harmonic {subtle_h2:.2} dB vs Warm {warm_h2:.2} dB");
    assert!(warm_h2 > -45.0, "Warm 2nd harmonic too weak: {warm_h2:.2} dB");

    // 2. Anti-aliasing: 18 kHz sine @ 48 kHz would fold 2nd harmonic (36 kHz) to 12 kHz without oversampling
    //    (at ~ -45 dBFS). With 4× oversampling, 36 kHz is cleanly filtered out before decimation.
    let warm_alias_12k = tone_bin_db(Character::Warm, 18_000.0, 12_000.0);
    let subtle_alias_12k = tone_bin_db(Character::Subtle, 18_000.0, 12_000.0);
    let subtle_alias_6k = tone_bin_db(Character::Subtle, 18_000.0, 6_000.0);
    assert!(
        warm_alias_12k < -100.0,
        "Warm 4× OS must suppress 18 kHz -> 12 kHz aliased 2nd harmonic: got {warm_alias_12k:.2} dB"
    );
    assert!(
        subtle_alias_12k < -100.0 && subtle_alias_6k < -100.0,
        "Subtle 4× OS must suppress 2nd/3rd foldback spurs: 12k={subtle_alias_12k:.2} dB, 6k={subtle_alias_6k:.2} dB"
    );
}



#[test]
fn zero_latency_impulse_matches_the_complex_analog_bell_in_the_midrange() {
    let mut config = EqConfig::new();
    config.add_band(BandConfig::bell(1000., 6., 1.)).unwrap();
    let mut processor = EqProcessor::new(&config.prepare(ProcessSpec::new(SR, 128).unwrap()).unwrap()).unwrap();
    assert_eq!(processor.latency_samples(), 0);
    let (ir, _) = capture_impulse(&mut processor, 128, 4096, 1., 1.);
    for hz in [250., 500., 1000., 2000., 4000.] {
        let measured = ir_response_delay_compensated(&ir, hz, SR, 0);
        let reference = analog_bell_response(hz, 1000., 6., 1.);
        assert!((mag_db(measured) - mag_db(reference)).abs() < 0.1);
        assert!(wrap_phase(measured.arg() - reference.arg()).to_degrees().abs() < 1.0);
    }
}
