//! Comprehensive DSP verification suite for the multiband Saturn-class engine:
//! - Aliasing measurement via high-drive sine sweep (1×..16× & Offline HQ)
//! - Measured transfer curves and harmonics for all styles
//! - Flat crossover summation (1..6 bands, MinPhase & LinearPhase, 6..48 dB/oct)
//! - Exact impulse latency across all modes and arbitrary block sizes
//! - Dynamics (upward/downward), Tone, Feedback+Freq, Auto-Gain, Global Mix
//! - Modulation (XLFO musical note sync, EG, EF, MIDI, 50-slot matrix)
//! - Zero heap allocations in `process_stereo`, `process_stereo_f32`, and `apply`
//! - CPU cost per band benchmark

#![cfg(feature = "std")]

use core::f64::consts::TAU;
use std::time::Instant;

use dsp_core::modulation::TransportInfo;
use realfft::RealFftPlanner;
use saturation::{
    BandModParam, CrossoverMode, CrossoverSlope, MAX_BANDS, MidiSourceKind, ModSourceKind, ModTarget, OfflineOversampling,
    OversamplingFactor, STYLES, XlfoWave, styles::style_index,
};

use super::bluebox_no_alloc::allocation_count;
use crate::multiband::{
    BandConfig, MidiModEvent, ModSlotConfig, ModSourceConfig, MultibandConfig, MultibandProcessor, ProcessSpec, evaluate_style_transfer,
};

const SR: f64 = 48_000.0;

/// Compute magnitude spectrum (linear amplitude per bin, normalized) with a
/// 4-term Blackman-Harris window (-92 dB sidelobes).
fn bh_spectrum(samples: &[f64]) -> Vec<f64> {
    let n = samples.len();
    let mut planner = RealFftPlanner::<f64>::new();
    let fft = planner.plan_fft_forward(n);
    let mut buf = vec![0.0_f64; n];
    let mut win_sum = 0.0;
    let denom = (n - 1) as f64;
    for (i, &x) in samples.iter().enumerate() {
        let p = TAU * (i as f64) / denom;
        let w = 0.35875 - 0.48829 * p.cos() + 0.14128 * (2.0 * p).cos() - 0.01168 * (3.0 * p).cos();
        buf[i] = x * w;
        win_sum += w;
    }
    let mut spec = fft.make_output_vec();
    fft.process(&mut buf, &mut spec).expect("fft");
    let scale = 2.0 / win_sum;
    spec.iter().map(|c| c.norm() * scale).collect()
}

/// Measure aliased (non-harmonic folded) energy in dB relative to the
/// fundamental for a coherent bin-aligned sine at `freq_hz`.
fn measure_aliasing_db(style_idx: usize, freq_hz: f64, drive: f64, os: OversamplingFactor, offline_hq: bool) -> f64 {
    let fft_len = 8192_usize;
    let settle = 3 * fft_len;
    let total = settle + fft_len;

    // Snap frequency to exact FFT bin so fundamental + harmonics have zero leakage.
    let bin = (freq_hz * (fft_len as f64) / SR).round() as usize;
    let exact_hz = (bin as f64) * SR / (fft_len as f64);

    let mut cfg = MultibandConfig::new();
    cfg.band_count = 1;
    cfg.oversampling = os;
    cfg.offline_oversampling = if offline_hq {
        OfflineOversampling::X16Hq
    } else {
        OfflineOversampling::MatchRealtime
    };
    cfg.bands[0].style_index = style_idx;
    cfg.bands[0].drive = drive;
    cfg.bands[0].mix = 1.0;

    let spec = ProcessSpec::new(SR, 512).unwrap().with_offline(offline_hq);
    let prepared = cfg.prepare(spec).unwrap();
    let mut proc = MultibandProcessor::new(&prepared).unwrap();

    let mut left: Vec<f64> = (0..total).map(|n| 0.85 * (TAU * exact_hz * (n as f64) / SR).sin()).collect();
    let mut right = left.clone();
    proc.process_stereo(&mut left, &mut right).unwrap();

    let mags = bh_spectrum(&left[settle..settle + fft_len]);
    // Compare equal windowed powers, including the fundamental's main lobe.
    let fund_mag = mags[bin - 4..=bin + 4].iter().map(|x| x * x).sum::<f64>().sqrt().max(1e-12);

    // Sum energy of all bins in the audible passband (20 Hz..20 kHz) that are
    // NOT DC (0..8) and NOT true harmonics (k * bin < fft_len / 2). At 48 kHz,
    // 20..24 kHz is the halfband anti-aliasing transition band by design.
    let audible_limit_bin = ((20_000.0 * (fft_len as f64) / SR).floor() as usize).min(mags.len());
    let mut alias_power = 0.0_f64;
    for (b, &m) in mags.iter().enumerate().take(audible_limit_bin) {
        if b < 8 {
            continue;
        }
        // Check if within ±4 bins (Blackman-Harris mainlobe) of any true harmonic k * bin < nyquist.
        let mut is_true_harmonic = false;
        let mut k = 1_usize;
        while k * bin < mags.len() {
            if b.abs_diff(k * bin) <= 4 {
                is_true_harmonic = true;
                break;
            }
            k += 1;
        }
        if !is_true_harmonic {
            alias_power += m * m;
        }
    }
    let alias_rms = alias_power.sqrt().max(1e-12);
    20.0 * (alias_rms / fund_mag).log10()
}

#[test]
fn aliasing_sine_sweep_at_high_drive_is_heavily_suppressed_by_oversampling() {
    let warm_tube = style_index("warm_tube").unwrap();
    let hard_clip = style_index("hard_clip").unwrap();
    let heavy_amp = style_index("heavy_amp").unwrap();

    // Sweep probe frequencies across the upper band (3.5 kHz to 13.5 kHz) where aliasing folds hardest.
    let sweep_freqs = [3_500.0, 5_500.0, 8_000.0, 10_500.0, 13_500.0];
    let modes = [
        ("1x", OversamplingFactor::Off, false),
        ("2x", OversamplingFactor::X2, false),
        ("4x", OversamplingFactor::X4, false),
        ("8x", OversamplingFactor::X8, false),
        ("16x", OversamplingFactor::X16, false),
        ("16x HQ", OversamplingFactor::X16, true),
        ("32x HQ", OversamplingFactor::X32, true),
    ];

    for (name, style) in [("Warm Tube", warm_tube), ("Heavy Amp", heavy_amp), ("Hard Clip", hard_clip)] {
        let mut avg_by_mode = Vec::new();
        for &(label, os, hq) in &modes {
            let mut worst = f64::NEG_INFINITY;
            let mut sum = 0.0;
            for &f in &sweep_freqs {
                let db = measure_aliasing_db(style, f, 0.85, os, hq);
                worst = worst.max(db);
                sum += db;
            }
            let mean = sum / (sweep_freqs.len() as f64);
            eprintln!("[aliasing] {name:10} {label:6}: mean={mean:7.2} dB, worst={worst:7.2} dB");
            avg_by_mode.push((label, mean, worst));
        }

        let off_mean = avg_by_mode[0].1;
        let x4_mean = avg_by_mode[2].1;
        let x8_mean = avg_by_mode[3].1;
        let x16_mean = avg_by_mode[4].1;
        let hq_mean = avg_by_mode[5].1;
        assert!(avg_by_mode[6].1 < -60.0);

        assert!(
            x4_mean < off_mean - 14.0,
            "{name}: 4x ({x4_mean:.1}) must beat 1x ({off_mean:.1}) by >14 dB"
        );
        assert!(x8_mean < x4_mean - 4.0, "{name}: 8x ({x8_mean:.1}) must beat 4x ({x4_mean:.1})");
        assert!(x16_mean < -55.0, "{name}: 16x aliasing too high: {x16_mean:.1} dB");
        assert!(
            hq_mean <= x16_mean + 0.5,
            "{name}: 16x HQ ({hq_mean:.1}) must be at least as clean as 16x ({x16_mean:.1})"
        );
    }
}

#[test]
fn every_style_has_measured_transfer_curve_and_distinct_harmonics() {
    let fft_len = 4096_usize;
    let settle = 2048_usize;
    let total = settle + fft_len;
    let bin = 85_usize; // ~996 Hz at 48 kHz
    let exact_hz = (bin as f64) * SR / (fft_len as f64);

    let mut signatures: Vec<(&str, [f64; 5])> = Vec::with_capacity(STYLES.len());

    for (idx, style) in STYLES.iter().enumerate() {
        // 1. Measure static transfer curve across [-1.0, +1.0].
        let mut curve = [0.0_f32; 41];
        for (i, slot) in curve.iter_mut().enumerate() {
            let x = -1.0 + 2.0 * (i as f32) / 40.0;
            let y = evaluate_style_transfer(style, 0.75, x);
            assert!(y.is_finite(), "style {} produced non-finite transfer at {x}", style.id);
            *slot = y;
        }
        let max_abs = curve.iter().map(|v| v.abs()).fold(0.0_f32, f32::max);
        assert!(max_abs > 0.05, "style {} transfer curve is silent", style.id);

        // 2. Measure live harmonic spectrum through MultibandProcessor at 4x oversampling.
        let mut cfg = MultibandConfig::new();
        cfg.band_count = 1;
        cfg.oversampling = OversamplingFactor::X4;
        cfg.bands[0].style_index = idx;
        cfg.bands[0].drive = 0.75;
        cfg.bands[0].mix = 1.0;

        let prepared = cfg.prepare(ProcessSpec::new(SR, 512).unwrap()).unwrap();
        let mut proc = MultibandProcessor::new(&prepared).unwrap();

        let mut left: Vec<f64> = (0..total).map(|n| 0.55 * (TAU * exact_hz * (n as f64) / SR).sin()).collect();
        let mut right = left.clone();
        proc.process_stereo(&mut left, &mut right).unwrap();

        assert!(left.iter().all(|v| v.is_finite() && v.abs() < 8.0), "style {} blew up", style.id);

        let mags = bh_spectrum(&left[settle..settle + fft_len]);
        let h1 = mags[bin].max(1e-9);
        let h2 = mags[bin * 2] / h1;
        let h3 = mags[bin * 3] / h1;
        let h4 = mags[bin * 4] / h1;
        let h5 = mags[bin * 5] / h1;
        let thd_pct = 100.0 * (h2 * h2 + h3 * h3 + h4 * h4 + h5 * h5).sqrt();

        eprintln!(
            "[style {:2}] {:20} ({:11}): THD={:6.2}%  H2={:6.1}dB  H3={:6.1}dB  H4={:6.1}dB  H5={:6.1}dB",
            idx,
            style.name,
            style.family,
            thd_pct,
            20.0 * h2.max(1e-6).log10(),
            20.0 * h3.max(1e-6).log10(),
            20.0 * h4.max(1e-6).log10(),
            20.0 * h5.max(1e-6).log10(),
        );

        assert!(thd_pct > 0.25, "style {} produced negligible harmonics ({thd_pct:.3}%)", style.id);

        // Family-specific acoustic invariants:
        match style.id {
            "warm_tube" => assert!(h2 > 0.015, "warm_tube should have audible H2 even harmonic: {h2}"),
            "soft_clip" | "hard_clip" => {
                assert!(h3 > h2 * 4.0, "{} should be odd-dominant: H2={h2}, H3={h3}", style.id);
            }
            "foldback" | "hard_fold" => {
                // Non-monotonic transfer curve: slope reverses sign on positive half.
                let diffs: Vec<f32> = curve[20..].windows(2).map(|w| w[1] - w[0]).collect();
                assert!(
                    diffs.iter().any(|&d| d > 0.01) && diffs.iter().any(|&d| d < -0.01),
                    "{} should fold back non-monotonically",
                    style.id
                );
            }
            "full_rectify" => {
                assert!(h2 > 0.25, "full_rectify must produce strong 2nd-harmonic octave: H2={h2}");
            }
            "half_rectify" => {
                assert!(h2 > 0.15, "half_rectify must produce strong even harmonics: H2={h2}");
            }
            _ => {}
        }

        signatures.push((style.id, [h2, h3, h4, h5, f64::from(curve[35])]));
    }

    // Verify Smudge genuinely disperses an impulse over time compared to neutral.
    let smudge_idx = style_index("smudge").unwrap();
    let mut cfg = MultibandConfig::new();
    cfg.oversampling = OversamplingFactor::Off;
    cfg.bands[0].style_index = smudge_idx;
    cfg.bands[0].drive = 0.85;
    let prepared = cfg.prepare(ProcessSpec::new(SR, 512).unwrap()).unwrap();
    let mut proc = MultibandProcessor::new(&prepared).unwrap();
    let mut l = vec![0.0_f64; 128];
    l[0] = 0.8;
    let mut r = l.clone();
    proc.process_stereo(&mut l, &mut r).unwrap();
    let tail_energy: f64 = l[8..64].iter().map(|v| v * v).sum();
    assert!(
        tail_energy > 0.01,
        "smudge should smear impulse energy into a dispersive tail: {tail_energy}"
    );

    // Ensure no two styles share an identical signature.
    for i in 0..signatures.len() {
        for j in (i + 1)..signatures.len() {
            let diff: f64 = signatures[i].1.iter().zip(&signatures[j].1).map(|(a, b)| (a - b).abs()).sum();
            assert!(
                diff > 1e-4,
                "styles {} and {} have indistinguishable signatures",
                signatures[i].0,
                signatures[j].0
            );
        }
    }
}

#[test]
fn crossover_sums_flat_when_every_band_is_clean() {
    let slopes = [
        CrossoverSlope::Db6,
        CrossoverSlope::Db12,
        CrossoverSlope::Db24,
        CrossoverSlope::Db36,
        CrossoverSlope::Db48,
    ];
    let modes = [CrossoverMode::MinimumPhase, CrossoverMode::LinearPhase];

    let fft_len = 8192_usize;
    let mut planner = RealFftPlanner::<f64>::new();
    let fft = planner.plan_fft_forward(fft_len);

    for mode in modes {
        for slope in slopes {
            for band_count in 1..=MAX_BANDS {
                let mut cfg = MultibandConfig::new();
                cfg.band_count = band_count;
                cfg.crossover_mode = mode;
                cfg.crossover_slope = slope;
                cfg.oversampling = OversamplingFactor::Off;
                cfg.bands = [BandConfig::clean(); MAX_BANDS];

                let prepared = cfg.prepare(ProcessSpec::new(SR, 512).unwrap()).unwrap();
                let mut proc = MultibandProcessor::new(&prepared).unwrap();

                let mut left = vec![0.0_f64; fft_len];
                left[0] = 1.0;
                let mut right = left.clone();
                proc.process_stereo(&mut left, &mut right).unwrap();

                // Verify stereo coherence.
                for (l, r) in left.iter().zip(&right) {
                    assert!((l - r).abs() < 1e-12);
                }

                // FFT of impulse response -> magnitude across 20 Hz..20 kHz.
                let mut spec = fft.make_output_vec();
                fft.process(&mut left, &mut spec).unwrap();

                let bin_lo = ((20.0 * (fft_len as f64) / SR).ceil() as usize).max(1);
                let bin_hi = ((20_000.0 * (fft_len as f64) / SR).floor() as usize).min(spec.len() - 1);
                let mut max_err_db = 0.0_f64;
                for c in &spec[bin_lo..=bin_hi] {
                    let db = 20.0 * c.norm().max(1e-12).log10();
                    max_err_db = max_err_db.max(db.abs());
                }

                let tol = match mode {
                    CrossoverMode::MinimumPhase => 0.05,
                    CrossoverMode::LinearPhase => 0.001,
                };
                assert!(
                    max_err_db < tol,
                    "mode={mode:?} slope={slope:?} bands={band_count}: max sum error {max_err_db:.6} dB >= {tol} dB"
                );
            }
        }
    }
}

#[test]
fn crossover_isolates_bands_and_honors_solo_mute_and_movable_cutoffs() {
    for mode in [CrossoverMode::MinimumPhase, CrossoverMode::LinearPhase] {
        let mut cfg = MultibandConfig::new();
        cfg.band_count = 3;
        cfg.crossover_mode = mode;
        cfg.crossover_slope = CrossoverSlope::Db24;
        cfg.crossovers_hz[0] = 250.0;
        cfg.crossovers_hz[1] = 3_000.0;
        cfg.oversampling = OversamplingFactor::Off;
        cfg.bands = [BandConfig::clean(); MAX_BANDS];
        // Solo band 0 (lows < 250 Hz).
        cfg.bands[0].solo = true;

        let prepared = cfg.prepare(ProcessSpec::new(SR, 512).unwrap()).unwrap();
        let mut proc = MultibandProcessor::new(&prepared).unwrap();

        let n = 8192_usize;
        let run_sine = |proc: &mut MultibandProcessor, hz: f64| -> f64 {
            proc.reset();
            let mut l: Vec<f64> = (0..n).map(|i| (TAU * hz * (i as f64) / SR).sin()).collect();
            let mut r = l.clone();
            proc.process_stereo(&mut l, &mut r).unwrap();
            let tail = &l[n / 2..];
            (tail.iter().map(|v| v * v).sum::<f64>() / tail.len() as f64).sqrt()
        };

        let rms_80 = run_sine(&mut proc, 80.0);
        let rms_8k = run_sine(&mut proc, 8_000.0);
        assert!(rms_80 > 0.65, "{mode:?}: low band should pass 80 Hz ({rms_80})");
        assert!(rms_8k < 0.02, "{mode:?}: low band should reject 8 kHz ({rms_8k})");

        // Now mute band 0 and unsolo: band 2 (highs > 3 kHz) passes 8 kHz, rejects 80 Hz.
        cfg.bands[0].solo = false;
        cfg.bands[0].mute = true;
        cfg.bands[1].mute = true;
        let prepared2 = cfg.prepare(ProcessSpec::new(SR, 512).unwrap()).unwrap();
        proc.apply(&prepared2);

        let rms_80_hi = run_sine(&mut proc, 80.0);
        let rms_8k_hi = run_sine(&mut proc, 8_000.0);
        assert!(rms_8k_hi > 0.65, "{mode:?}: high band should pass 8 kHz ({rms_8k_hi})");
        assert!(rms_80_hi < 0.02, "{mode:?}: high band should reject 80 Hz ({rms_80_hi})");
    }
}

#[test]
fn latency_is_exact_across_all_modes_and_block_sizes() {
    let modes = [CrossoverMode::MinimumPhase, CrossoverMode::LinearPhase];
    let band_counts = [1, 4];
    let factors = [
        OversamplingFactor::Off,
        OversamplingFactor::X2,
        OversamplingFactor::X4,
        OversamplingFactor::X8,
        OversamplingFactor::X16,
        OversamplingFactor::X32,
    ];

    for mode in modes {
        for band_count in band_counts {
            for factor in factors {
                for offline_hq in [false, true] {
                    let mut cfg = MultibandConfig::new();
                    cfg.band_count = band_count;
                    cfg.crossover_mode = mode;
                    cfg.crossover_slope = CrossoverSlope::Db24;
                    cfg.oversampling = factor;
                    cfg.offline_oversampling = if offline_hq {
                        OfflineOversampling::X16Hq
                    } else {
                        OfflineOversampling::MatchRealtime
                    };
                    cfg.bands = [BandConfig::clean(); MAX_BANDS];
                    cfg.global_mix = 1.0;

                    let spec = ProcessSpec::new(SR, 512).unwrap().with_offline(offline_hq);
                    let prepared = cfg.prepare(spec).unwrap();
                    let mut proc = MultibandProcessor::new(&prepared).unwrap();
                    let reported = proc.latency();
                    assert_eq!(reported, prepared.latency());

                    let len = reported + 1024;
                    let mut l = vec![0.0_f64; len];
                    l[0] = 1.0;
                    let mut r = l.clone();
                    proc.process_stereo(&mut l, &mut r).unwrap();

                    // In MinimumPhase with >1 band, allpass phase shifts disperse the
                    // unit impulse slightly (group delay at low freqs); test impulse peak
                    // when global_mix = 0.0 (dry path) AND for 1-band / LinearPhase full wet!
                    if mode == CrossoverMode::LinearPhase || band_count == 1 {
                        let peak_idx = l
                            .iter()
                            .enumerate()
                            .fold(
                                (0_usize, 0.0_f64),
                                |(bi, bv), (i, &v)| {
                                    if v.abs() > bv { (i, v.abs()) } else { (bi, bv) }
                                },
                            )
                            .0;
                        assert_eq!(
                            peak_idx, reported,
                            "mode={mode:?} bands={band_count} factor={factor:?} hq={offline_hq}: peak={peak_idx} reported={reported}"
                        );
                    }
                }
            }
        }
    }

    // Verify arbitrary block sizes (1, 7, 64, 255, 256, 513) produce bit-identical output in LinearPhase + 4x!
    let mut cfg = MultibandConfig::new();
    cfg.band_count = 4;
    cfg.crossover_mode = CrossoverMode::LinearPhase;
    cfg.oversampling = OversamplingFactor::X4;
    cfg.bands[0].drive = 0.6;
    cfg.bands[1].drive = 0.4;
    let prepared = cfg.prepare(ProcessSpec::new(SR, 1024).unwrap()).unwrap();

    let n = 4096_usize;
    let src_l: Vec<f64> = (0..n)
        .map(|i| 0.4 * (i as f64 * 0.07).sin() + 0.2 * (i as f64 * 0.31).cos())
        .collect();
    let src_r: Vec<f64> = (0..n).map(|i| 0.35 * (i as f64 * 0.11).sin()).collect();

    let mut ref_proc = MultibandProcessor::new(&prepared).unwrap();
    let mut ref_l = src_l.clone();
    let mut ref_r = src_r.clone();
    ref_proc.process_stereo(&mut ref_l, &mut ref_r).unwrap();

    for chunk in [1_usize, 7, 64, 255, 256, 513] {
        let mut p = MultibandProcessor::new(&prepared).unwrap();
        let mut l = src_l.clone();
        let mut r = src_r.clone();
        let mut pos = 0;
        while pos < n {
            let end = (pos + chunk).min(n);
            p.process_stereo(&mut l[pos..end], &mut r[pos..end]).unwrap();
            pos = end;
        }
        let max_diff = ref_l.iter().zip(&l).map(|(a, b)| (a - b).abs()).fold(0.0_f64, f64::max);
        assert!(max_diff < 1e-12, "block size {chunk} differed from reference by {max_diff}");
    }
}

#[test]
fn dynamics_tone_feedback_auto_gain_and_global_mix_work_as_designed() {
    // 1. Dynamics: upward (+1.0) increases saturation on loud signal relative to downward (-1.0).
    let run_drive_meter = |dynamics: f64, amp: f64| -> f32 {
        let mut cfg = MultibandConfig::new();
        cfg.oversampling = OversamplingFactor::X2;
        cfg.bands[0].drive = 0.45;
        cfg.bands[0].dynamics = dynamics;
        let prep = cfg.prepare(ProcessSpec::new(SR, 512).unwrap()).unwrap();
        let mut p = MultibandProcessor::new(&prep).unwrap();
        let mut l: Vec<f64> = (0..4096).map(|i| amp * (TAU * 440.0 * (i as f64) / SR).sin()).collect();
        let mut r = l.clone();
        p.process_stereo(&mut l, &mut r).unwrap();
        p.meters().bands[0].effective_drive
    };
    let up_loud = run_drive_meter(1.0, 0.7);
    let up_quiet = run_drive_meter(1.0, 0.03);
    let down_loud = run_drive_meter(-1.0, 0.7);
    let down_quiet = run_drive_meter(-1.0, 0.03);
    assert!(up_loud > up_quiet + 0.25, "upward dynamics failed: loud={up_loud} quiet={up_quiet}");
    assert!(
        down_loud < down_quiet - 0.25,
        "downward dynamics failed: loud={down_loud} quiet={down_quiet}"
    );

    // 2. Tone: +1.0 tilts brighter than -1.0.
    let run_tone = |tone: f64, hz: f64| -> f64 {
        let mut cfg = MultibandConfig::new();
        cfg.oversampling = OversamplingFactor::Off;
        cfg.bands[0].drive = 0.1;
        cfg.bands[0].tone = tone;
        let prep = cfg.prepare(ProcessSpec::new(SR, 512).unwrap()).unwrap();
        let mut p = MultibandProcessor::new(&prep).unwrap();
        let mut l: Vec<f64> = (0..4096).map(|i| 0.2 * (TAU * hz * (i as f64) / SR).sin()).collect();
        let mut r = l.clone();
        p.process_stereo(&mut l, &mut r).unwrap();
        let tail = &l[2048..];
        (tail.iter().map(|v| v * v).sum::<f64>() / tail.len() as f64).sqrt()
    };
    assert!(run_tone(1.0, 6_000.0) > run_tone(-1.0, 6_000.0) * 1.8, "tone should boost highs");
    assert!(
        run_tone(-1.0, 120.0) > run_tone(1.0, 120.0) * 1.8,
        "negative tone should boost lows"
    );

    // 3. Feedback + Frequency: builds resonance around fb_freq and remains bounded at feedback=1.0.
    let run_fb = |fb_freq: f64| -> Vec<f64> {
        let mut cfg = MultibandConfig::new();
        cfg.oversampling = OversamplingFactor::X2;
        cfg.bands[0].drive = 0.5;
        cfg.bands[0].feedback = 0.95;
        cfg.bands[0].fb_freq_hz = fb_freq;
        let prep = cfg.prepare(ProcessSpec::new(SR, 512).unwrap()).unwrap();
        let mut p = MultibandProcessor::new(&prep).unwrap();
        let mut l = vec![0.0_f64; 8192];
        l[0] = 0.5;
        let mut r = l.clone();
        p.process_stereo(&mut l, &mut r).unwrap();
        assert!(l.iter().all(|v| v.is_finite() && v.abs() < 6.0), "feedback blew up");
        bh_spectrum(&l[2048..6144])
    };
    let spec_low_fb = run_fb(600.0);
    let spec_hi_fb = run_fb(3_600.0);
    let bin_600 = (600.0 * 4096.0 / SR).round() as usize;
    let bin_3600 = (3_600.0 * 4096.0 / SR).round() as usize;
    assert!(
        spec_low_fb[bin_600] > spec_low_fb[bin_3600] * 2.0,
        "600 Hz feedback resonance missing"
    );
    assert!(
        spec_hi_fb[bin_3600] > spec_hi_fb[bin_600] * 2.0,
        "3600 Hz feedback resonance missing"
    );

    // 4. Auto-Gain: loudness stays closely matched to input RMS across heavy drive.
    let mut cfg = MultibandConfig::new();
    cfg.oversampling = OversamplingFactor::X4;
    cfg.bands[0].style_index = style_index("heavy_amp").unwrap();
    cfg.bands[0].drive = 0.85;
    cfg.bands[0].auto_gain = true;
    let prep = cfg.prepare(ProcessSpec::new(SR, 512).unwrap()).unwrap();
    let mut p = MultibandProcessor::new(&prep).unwrap();
    let n = 24_000_usize;
    let mut l: Vec<f64> = (0..n).map(|i| 0.25 * (TAU * 330.0 * (i as f64) / SR).sin()).collect();
    let in_rms = (l[n / 2..].iter().map(|v| v * v).sum::<f64>() / (n / 2) as f64).sqrt();
    let mut r = l.clone();
    p.process_stereo(&mut l, &mut r).unwrap();
    let out_rms = (l[n / 2..].iter().map(|v| v * v).sum::<f64>() / (n / 2) as f64).sqrt();
    let err_db = (20.0 * (out_rms / in_rms).log10()).abs();
    assert!(err_db < 1.5, "auto-gain RMS error too large: {err_db:.2} dB");

    // 5. Global Mix = 0.0 matches exact delayed dry signal to 1e-12 even in LinearPhase + 8x.
    let mut cfg = MultibandConfig::new();
    cfg.band_count = 4;
    cfg.crossover_mode = CrossoverMode::LinearPhase;
    cfg.oversampling = OversamplingFactor::X8;
    cfg.global_mix = 0.0;
    cfg.bands[0].drive = 1.0;
    let prep = cfg.prepare(ProcessSpec::new(SR, 512).unwrap()).unwrap();
    let mut p = MultibandProcessor::new(&prep).unwrap();
    let lat = p.latency();
    let src: Vec<f64> = (0..4096).map(|i| 0.5 * (i as f64 * 0.13).sin()).collect();
    let mut l = src.clone();
    let mut r = src.clone();
    p.process_stereo(&mut l, &mut r).unwrap();
    let max_err = (lat..4096).map(|i| (l[i] - src[i - lat]).abs()).fold(0.0_f64, f64::max);
    assert!(max_err < 1e-12, "global_mix=0 did not match exact delayed dry: {max_err}");
}

#[test]
fn modulation_xlfo_musical_sync_eg_ef_and_midi() {
    // 1. XLFO tempo sync in musical note values (1/4 vs 1/8 at 120 BPM vs 180 BPM).
    let count_zero_crossings = |bpm: f64, note_idx: usize| -> usize {
        let mut cfg = MultibandConfig::new();
        cfg.oversampling = OversamplingFactor::Off;
        cfg.bands[0].drive = 0.5;
        cfg.mod_sources[0] = ModSourceConfig {
            options: Default::default(),
            kind: ModSourceKind::Xlfo,
            sync: true,
            note_index: note_idx,
            rate_hz: 1.0,
            mode: XlfoWave::Sine as usize,
            attack: 0.0,
            release: 0.0,
        };
        cfg.mod_slots[0] = ModSlotConfig {
            source: 0,
            target: ModTarget::Band {
                band: 0,
                param: BandModParam::Drive,
            },
            depth: 0.5,
        };
        let prep = cfg.prepare(ProcessSpec::new(SR, 512).unwrap()).unwrap();
        let mut p = MultibandProcessor::new(&prep).unwrap();
        p.set_transport(TransportInfo {
            position_qn: 0.0,
            tempo_bpm: bpm,
            playing: true,
        });
        let mut crossings = 0_usize;
        let mut prev = 0.0_f32;
        let mut l = [0.0_f64; 64];
        let mut r = [0.0_f64; 64];
        // Process 2 seconds (96,000 samples = 1500 blocks of 64).
        for _ in 0..1500 {
            p.process_stereo(&mut l, &mut r).unwrap();
            let v = p.meters().mod_sources[0];
            if prev <= 0.0 && v > 0.0 {
                crossings += 1;
            }
            prev = v;
        }
        crossings
    };

    // Index 6 = "1/4" (1 beat): at 120 BPM (2 beats/sec), 2 sec = 4 cycles!
    // Index 9 = "1/8" (0.5 beat): at 120 BPM, 2 sec = 8 cycles!
    // At 180 BPM (3 beats/sec), "1/4" in 2 sec = 6 cycles!
    let c_120_q = count_zero_crossings(120.0, 6);
    let c_120_e = count_zero_crossings(120.0, 9);
    let c_180_q = count_zero_crossings(180.0, 6);
    assert!((3..=5).contains(&c_120_q), "120 BPM 1/4 in 2s expected ~4 cycles, got {c_120_q}");
    assert!((7..=9).contains(&c_120_e), "120 BPM 1/8 in 2s expected ~8 cycles, got {c_120_e}");
    assert!((5..=7).contains(&c_180_q), "180 BPM 1/4 in 2s expected ~6 cycles, got {c_180_q}");

    // 2. Envelope Generator (MIDI trigger), Envelope Follower, and MIDI ModWheel / Velocity.
    let mut cfg = MultibandConfig::new();
    cfg.oversampling = OversamplingFactor::Off;
    cfg.bands[0].drive = 0.2;
    cfg.mod_sources[2] = ModSourceConfig {
        options: Default::default(),
        kind: ModSourceKind::EnvelopeGenerator,
        sync: false,
        note_index: 6,
        rate_hz: 1.0,
        mode: 0, // MIDI triggered
        attack: 0.05,
        release: 0.25,
    };
    cfg.mod_sources[3] = ModSourceConfig {
        options: Default::default(),
        kind: ModSourceKind::EnvelopeFollower,
        sync: false,
        note_index: 6,
        rate_hz: 1.0,
        mode: 0, // Global input
        attack: 0.05,
        release: 0.2,
    };
    cfg.mod_sources[4] = ModSourceConfig {
        options: Default::default(),
        kind: ModSourceKind::Midi,
        sync: false,
        note_index: 6,
        rate_hz: 1.0,
        mode: MidiSourceKind::ModWheel as usize,
        attack: 0.0,
        release: 0.0,
    };
    cfg.mod_slots[0] = ModSlotConfig {
        source: 2,
        target: ModTarget::Band {
            band: 0,
            param: BandModParam::Drive,
        },
        depth: 0.5,
    };
    cfg.mod_slots[1] = ModSlotConfig {
        source: 4,
        target: ModTarget::GlobalMix,
        depth: -0.5,
    };

    let prep = cfg.prepare(ProcessSpec::new(SR, 512).unwrap()).unwrap();
    let mut p = MultibandProcessor::new(&prep).unwrap();

    p.push_midi(MidiModEvent::NoteOn { note: 64, velocity: 0.9 });
    p.push_midi(MidiModEvent::ModWheel(0.8));

    let mut l = vec![0.6_f64; 2048];
    let mut r = vec![0.6_f64; 2048];
    p.process_stereo(&mut l, &mut r).unwrap();

    let meters = p.meters();
    assert!(
        meters.mod_sources[2] > 0.7,
        "MIDI EG did not rise on NoteOn: {}",
        meters.mod_sources[2]
    );
    assert!(
        meters.mod_sources[3] > 0.4,
        "EF did not follow audio input: {}",
        meters.mod_sources[3]
    );
    assert!(
        meters.mod_sources[4] > 0.7,
        "MIDI ModWheel did not track: {}",
        meters.mod_sources[4]
    );

    // Release note and let EG decay.
    p.push_midi(MidiModEvent::NoteOff { note: 64 });
    let mut silence_l = vec![0.0_f64; 24_000];
    let mut silence_r = vec![0.0_f64; 24_000];
    p.process_stereo(&mut silence_l, &mut silence_r).unwrap();
    assert!(p.meters().mod_sources[2] < 0.05, "MIDI EG did not decay after NoteOff");
}

#[test]
fn multiband_process_and_apply_never_allocate() {
    for mode in [CrossoverMode::MinimumPhase, CrossoverMode::LinearPhase] {
        let mut cfg_a = MultibandConfig::new();
        cfg_a.band_count = 6;
        cfg_a.crossover_mode = mode;
        cfg_a.crossover_slope = CrossoverSlope::Db24;
        cfg_a.oversampling = OversamplingFactor::X4;
        for b in 0..MAX_BANDS {
            cfg_a.bands[b].style_index = (b * 4) % STYLES.len();
            cfg_a.bands[b].drive = 0.6;
            cfg_a.bands[b].dynamics = 0.3;
            cfg_a.bands[b].tone = 0.2;
            cfg_a.bands[b].feedback = 0.25;
            cfg_a.bands[b].auto_gain = true;
        }
        cfg_a.mod_slots[0] = ModSlotConfig {
            source: 0,
            target: ModTarget::Band {
                band: 0,
                param: BandModParam::Drive,
            },
            depth: 0.4,
        };
        cfg_a.mod_slots[1] = ModSlotConfig {
            source: 1,
            target: ModTarget::CrossoverFreq(0),
            depth: 0.2,
        };

        let mut cfg_b = cfg_a.clone();
        cfg_b.crossovers_hz = [160.0, 520.0, 1_900.0, 5_800.0, 11_500.0];
        cfg_b.oversampling = OversamplingFactor::X8;
        cfg_b.bands[2].style_index = style_index("foldback").unwrap();
        cfg_b.bands[2].drive = 0.85;

        let spec = ProcessSpec::new(SR, 512).unwrap();
        let prep_a = cfg_a.prepare(spec).unwrap();
        let prep_b = cfg_b.prepare(spec).unwrap();
        let mut proc = MultibandProcessor::new(&prep_a).unwrap();

        let mut l = [0.0_f64; 256];
        let mut r = [0.0_f64; 256];
        let mut lf = [0.0_f32; 256];
        let mut rf = [0.0_f32; 256];
        for i in 0..256 {
            let v = 0.35 * ((i as f64) * 0.08).sin();
            l[i] = v;
            r[i] = -v;
            lf[i] = v as f32;
            rf[i] = -v as f32;
        }

        let before = allocation_count();
        for block in 0..40_usize {
            if block == 10 {
                proc.apply(&prep_b);
            }
            if block == 20 {
                proc.push_midi(MidiModEvent::NoteOn { note: 60, velocity: 0.8 });
                proc.push_midi(MidiModEvent::ModWheel(0.6));
            }
            if block == 30 {
                proc.reset();
            }
            proc.process_stereo(&mut l, &mut r).unwrap();
            proc.process_stereo_f32(&mut lf, &mut rf).unwrap();
        }
        let after = allocation_count();
        assert_eq!(after, before, "{mode:?}: audio path allocated {} times", after - before);
    }
}

#[test]
#[ignore = "release measurement, run alone with --ignored --nocapture"]
fn bench_cpu_cost_per_band() {
    let block_size = 256_usize;
    let blocks = 200_usize; // ~1.07s of 48 kHz audio
    let budget_us = (block_size as f64) / SR * 1_000_000.0; // 5333.3 µs per block

    for mode in [CrossoverMode::MinimumPhase, CrossoverMode::LinearPhase] {
        for os in [
            OversamplingFactor::Off,
            OversamplingFactor::X4,
            OversamplingFactor::X8,
            OversamplingFactor::X16,
            OversamplingFactor::X32,
        ] {
            for band_count in 1..=MAX_BANDS {
                let mut cfg = MultibandConfig::new();
                cfg.band_count = band_count;
                cfg.crossover_mode = mode;
                cfg.oversampling = os;
                for b in 0..band_count {
                    cfg.bands[b].style_index = (b * 3) % STYLES.len();
                    cfg.bands[b].drive = 0.65;
                    cfg.bands[b].dynamics = 0.25;
                    cfg.bands[b].tone = 0.15;
                }
                let prep = cfg.prepare(ProcessSpec::new(SR, block_size).unwrap()).unwrap();
                let mut proc = MultibandProcessor::new(&prep).unwrap();
                let signal: Vec<_> = (0..block_size)
                    .map(|i| {
                        let phase = TAU * i as f64 / block_size as f64;
                        0.25 * phase.sin() + 0.17 * (phase * 9.0).sin() + 0.09 * (phase * 57.0).sin()
                    })
                    .collect();
                let mut l = signal.clone();
                let mut r = signal.clone();

                // Warmup
                for _ in 0..8 {
                    proc.process_stereo(&mut l, &mut r).unwrap();
                }

                let t0 = Instant::now();
                for _ in 0..blocks {
                    l.copy_from_slice(&signal);
                    r.copy_from_slice(&signal);
                    proc.process_stereo(&mut l, &mut r).unwrap();
                }
                let elapsed_us = t0.elapsed().as_secs_f64() * 1_000_000.0;
                let us_per_block = elapsed_us / (blocks as f64);
                let pct = 100.0 * us_per_block / budget_us;
                eprintln!("[cpu] {mode:?} {os:?} {band_count} band(s): {us_per_block:7.1} us/256-blk ({pct:5.2}% of 48kHz budget)");
                assert!(l[0].is_finite());
            }
        }
    }
}

#[test]
fn moving_a_split_and_returning_to_zero_restores_the_low_band() {
    use crate::multiband::{CrossoverDesign, CrossoverProcessor};
    for mode in [CrossoverMode::MinimumPhase, CrossoverMode::LinearPhase] {
        let design = CrossoverDesign::prepare(SR, 2, mode, CrossoverSlope::Db24, [500.0; 5]).unwrap();
        let mut bank = CrossoverProcessor::new(&design);
        let before = allocation_count();
        let mut measure = |octaves| {
            bank.modulate_cutoffs(&[octaves, 0.0, 0.0, 0.0, 0.0]);
            let mut bands = [[0.0; 2]; MAX_BANDS];
            let mut power = 0.0;
            for i in 0..8192 {
                let x = (TAU * 1000.0 * i as f64 / SR).sin();
                bank.process_frame([x, x], &mut bands);
                if i >= 4096 {
                    power += bands[0][0].powi(2);
                }
            }
            power
        };
        let initial = measure(0.0);
        let opened = measure(2.0);
        let restored = measure(0.0);
        assert_eq!(before, allocation_count());
        assert!(opened > initial * 50.0, "{mode:?}");
        assert!((restored - initial).abs() < initial * 1e-6, "{mode:?}");
    }
}

#[test]
fn parallel_clean_bands_do_not_comb_filter() {
    let spec = ProcessSpec::new(SR, 256).unwrap();
    let mut config = MultibandConfig::new().with_band_count(6);
    config.bands.fill(BandConfig::clean());
    let play = |mix| {
        let mut settings = config.clone();
        settings.global_mix = mix;
        let mut dsp = MultibandProcessor::new(&settings.prepare(spec).unwrap()).unwrap();
        let mut l = vec![0.0; 4096];
        l[0] = 1.0;
        let mut r = l.clone();
        dsp.process_stereo(&mut l, &mut r).unwrap();
        l
    };
    assert_eq!(play(0.5), play(1.0));
}

#[test]
fn one_slot_controls_another_slots_depth_on_the_next_tick() {
    let mut config = MultibandConfig::new();
    config.mod_sources[0].kind = ModSourceKind::Midi;
    config.mod_sources[0].mode = MidiSourceKind::Velocity as usize;
    config.mod_slots[0] = ModSlotConfig {
        source: 0,
        target: ModTarget::GlobalMix,
        depth: 0.0,
    };
    config.mod_slots[1] = ModSlotConfig {
        source: 0,
        target: ModTarget::RouteDepth(0),
        depth: -0.5,
    };
    let mut matrix = crate::multiband::ModulationEngine::new(SR);
    matrix.configure(&config.mod_sources, &config.mod_slots);
    matrix.push_midi(MidiModEvent::NoteOn { note: 60, velocity: 1.0 });
    let first = matrix.advance(16, 0.0, &[0.0; MAX_BANDS]);
    assert_eq!(first.global_mix, 0.0);
    assert!(first.depth[0] < 0.0);
    let second = matrix.advance(16, 0.0, &[0.0; MAX_BANDS]);
    assert_eq!(second.global_mix, first.depth[0] * matrix.source_values()[0]);
}

fn calibrated_pair(c: &MultibandConfig, hz: f64, db: f64) -> [f64; 2] {
    let mut p = MultibandProcessor::new(&c.prepare(ProcessSpec::new(SR, 256).unwrap()).unwrap()).unwrap();
    let input: Vec<_> = (0..12000)
        .map(|i| 10_f64.powf(db / 20.) * (TAU * hz * i as f64 / SR).sin())
        .collect();
    let mut l = input.clone();
    let mut r = input;
    let before = allocation_count();
    p.process_stereo(&mut l, &mut r).unwrap();
    assert_eq!(before, allocation_count());
    [l, r].map(|a| 10. * (a[6000..].iter().map(|x| x * x).sum::<f64>() / 6000.).max(1e-20).log10())
}

#[test]
fn tone_pan_and_dynamics_follow_measured_reference_directions() {
    let mut c = MultibandConfig::new();
    c.oversampling = OversamplingFactor::Off;
    c.bands[0].drive = 0.;
    c.bands[0].pan = 0.5;
    let [l, r] = calibrated_pair(&c, 1000., -24.);
    assert!((r - l - 6.0206).abs() < 0.01);
    c.bands[0].pan = 0.;
    for (i, freq, expected) in [(0, 40., 20.6), (1, 640., 23.8), (2, 2500., 12.), (3, 16000., 23.5)] {
        let flat = calibrated_pair(&c, freq, -40.)[0];
        c.bands[0].eq_db[i] = 24.;
        let boost = calibrated_pair(&c, freq, -40.)[0] - flat;
        eprintln!("tone {freq} Hz {boost:.2} dB");
        assert!((boost - expected).abs() < 3.0, "tone {i} gain {boost}");
        c.bands[0].eq_db[i] = 0.;
    }
    let flat = calibrated_pair(&c, 1000., -36.)[0];
    for sign in [-1., 1.] {
        c.bands[0].dynamics = sign;
        let change = calibrated_pair(&c, 1000., -36.)[0] - flat;
        assert!((change * sign - 24.).abs() < 3., "dynamics {change}");
    }
}

#[test]
fn mid_side_balance_and_master_bypass_preserve_timing() {
    let mut c = MultibandConfig::new().with_band_count(4);
    c.stereo.mid_side = true;
    c.stereo.output_pan = 1.;
    c.crossover_mode = CrossoverMode::LinearPhase;
    c.split_slopes = [Some(CrossoverSlope::Db6), None, Some(CrossoverSlope::Db48), None, None];
    c.bands.fill(BandConfig::clean());
    assert!(calibrated_pair(&c, 1000., -18.)[0] < -140.);
    c.stereo.bypass = true;
    c.input_db = 12.;
    let mut p = MultibandProcessor::new(&c.prepare(ProcessSpec::new(SR, 256).unwrap()).unwrap()).unwrap();
    let mut l = vec![0.; 4096];
    l[0] = 0.7;
    let mut r = vec![0.; 4096];
    r[0] = -0.5;
    p.process_stereo(&mut l, &mut r).unwrap();
    assert_eq!([l[p.latency()], r[p.latency()]], [0.7, -0.5]);
}

#[test]
fn external_key_is_silent_until_routed_and_does_not_allocate() {
    let mut cfg = MultibandConfig::new();
    cfg.mod_sources[3].mode = 8;
    cfg.mod_sources[3].attack = 0.;
    let mut p = MultibandProcessor::new(&cfg.prepare(ProcessSpec::new(SR, 256).unwrap()).unwrap()).unwrap();
    let mut l = [0_f32; 256];
    let mut r = l;
    let key = [0.7_f32; 256];
    let before = allocation_count();
    p.process_keyed(&mut l, &mut r, Some([&[], &key])).unwrap();
    assert_eq!(before, allocation_count());
    assert!(p.meters().mod_sources[3] > 0.65);
    assert_eq!(l, [0.; 256]);
    assert_eq!(r, [0.; 256]);
}

#[test]
fn sequence_cc_and_delayed_envelope_follow_their_own_controls() {
    use crate::multiband::ModulationEngine;
    let mut cfg = MultibandConfig::new();
    let seq = &mut cfg.mod_sources[0];
    seq.mode = 6;
    seq.attack = 0.;
    seq.release = 0.;
    seq.options.length = 2;
    seq.options.steps[..2].copy_from_slice(&[-0.7, 0.3]);
    let midi = &mut cfg.mod_sources[4];
    midi.mode = 5;
    midi.options.cc = 74;
    midi.options.curve = 1;
    let eg = &mut cfg.mod_sources[2];
    eg.attack = 0.;
    eg.options.delay_ms = 10.;
    eg.options.decay_ms = 1.;
    eg.options.sustain = 0.4;
    let mut m = ModulationEngine::new(SR);
    m.configure(&cfg.mod_sources, &cfg.mod_slots);
    m.push_midi(MidiModEvent::Controller { number: 74, value: 0.5 });
    m.push_midi(MidiModEvent::NoteOn { note: 60, velocity: 1. });
    let before = allocation_count();
    for _ in 0..20 {
        m.advance(16, 0., &[0.; 6]);
    }
    assert_eq!(m.source_values()[2], 0.);
    assert!((m.source_values()[0] + 0.7).abs() < 0.001);
    for _ in 0..900 {
        m.advance(16, 0., &[0.; 6]);
    }
    assert_eq!(allocation_count(), before);
    let v = m.source_values();
    assert!((v[0] - 0.3).abs() < 0.001);
    assert!((v[2] - 0.4).abs() < 0.001);
    assert!((v[4] - 0.25).abs() < 0.001);
    // All notes off ends it, with no note-off of its own.
    m.push_midi(MidiModEvent::Controller { number: 123, value: 0. });
    for _ in 0..(SR as usize) {
        m.advance(16, 0., &[0.; 6]);
    }
    assert!(m.source_values()[2] < 0.001);
}

#[test]
fn last_pad_axis_modulates_drive_while_xlfo_glides_between_steps() {
    let mut cfg = MultibandConfig::new();
    cfg.pads[11] = 0.5;
    cfg.mod_slots[0] = ModSlotConfig {
        source: saturation::MAX_MOD_SOURCES + 11,
        target: ModTarget::Band {
            band: 0,
            param: BandModParam::Drive,
        },
        depth: 0.4,
    };
    let src = &mut cfg.mod_sources[0];
    src.mode = 6;
    src.attack = 0.;
    src.release = 0.;
    src.options.length = 2;
    src.options.steps[..2].copy_from_slice(&[0., 1.]);
    src.options.glide[0] = 1.;
    src.options.shapes[0] = 1;
    let mut p = MultibandProcessor::new(&cfg.prepare(ProcessSpec::new(SR, 256).unwrap()).unwrap()).unwrap();
    p.set_transport(TransportInfo {
        position_qn: 0.,
        tempo_bpm: 120.,
        playing: true,
    });
    let mut l = [0.; 6000];
    let mut r = l;
    p.process_stereo(&mut l, &mut r).unwrap();
    assert!((p.meters().mod_sources[0] - 0.25).abs() < 0.005);
    assert!((p.meters().bands[0].effective_drive - 0.55).abs() < 0.001);
}

#[test]
fn last_slot_moves_a_pad_that_delays_a_midi_envelope() {
    let mut cfg = MultibandConfig::new();
    cfg.pads[0] = 0.5;
    cfg.mod_slots[49] = ModSlotConfig {
        source: 8,
        target: ModTarget::PadAxis(11),
        depth: 1.,
    };
    cfg.mod_slots[48] = ModSlotConfig {
        source: 19,
        target: ModTarget::SourceControl { source: 2, control: 0 },
        depth: 0.02,
    };
    cfg.mod_sources[2].attack = 0.;
    let mut p = MultibandProcessor::new(&cfg.prepare(ProcessSpec::new(SR, 256).unwrap()).unwrap()).unwrap();
    let mut l = [0.; 256];
    let mut r = l;
    let before = allocation_count();
    p.process_stereo(&mut l, &mut r).unwrap();
    p.push_midi(MidiModEvent::NoteOn { note: 60, velocity: 1. });
    for _ in 0..3 {
        p.process_stereo(&mut l, &mut r).unwrap();
    }
    assert_eq!(p.meters().mod_sources[2], 0.);
    for _ in 0..2 {
        p.process_stereo(&mut l, &mut r).unwrap();
    }
    assert!(p.meters().mod_sources[2] > 0.95);
    assert_eq!(before, allocation_count());
}

#[test]
fn live_spectrum_separates_bands_and_captures_repeated_cc_without_allocating() {
    use crate::multiband::monitor::{Analyzer, BINS};
    let mut cfg = MultibandConfig::new().with_band_count(2);
    cfg.crossovers_hz[0] = 1000.;
    cfg.bands.fill(BandConfig::clean());
    cfg.oversampling = OversamplingFactor::Off;
    let mut p = MultibandProcessor::new(&cfg.prepare(ProcessSpec::new(SR, 256).unwrap()).unwrap()).unwrap();
    let mut analyzer = Analyzer::default();
    p.monitor("meter-test");
    assert!(analyzer.poll("meter-test", 2).unwrap().1.is_none());
    let mut l = [0.; 2048];
    let mut r = l;
    for (i, (a, b)) in l.iter_mut().zip(&mut r).enumerate() {
        let phase = TAU * i as f64 / 2048.;
        *a = 0.5 * (phase * 8.).sin();
        *b = 0.5 * (phase * 256.).sin();
    }
    let before = allocation_count();
    p.push_midi(MidiModEvent::Controller { number: 71, value: 0.5 });
    p.process_stereo(&mut l, &mut r).unwrap();
    assert_eq!(allocation_count(), before);
    let (cc, data) = analyzer.poll("meter-test", 2).unwrap();
    let data = data.unwrap();
    assert_eq!(cc & 255, 71);
    let bin = |hz: f64| ((hz / 20.).log10() * BINS as f64 / 3.) as usize;
    let (lo, hi) = (bin(187.5), bin(6000.));
    assert!(data[0][lo] > data[1][lo] + 20.);
    assert!(data[1][hi] > data[0][hi] + 20.);
    p.push_midi(MidiModEvent::Controller { number: 71, value: 1. });
    assert_ne!(analyzer.poll("meter-test", 2).unwrap().0, cc);
}

#[test]
fn bypass_sleep_does_not_replay_a_previous_wet_tail() {
    let mut cfg = MultibandConfig::new();
    let spec = ProcessSpec::new(SR, 256).unwrap();
    let mut p = MultibandProcessor::new(&cfg.prepare(spec).unwrap()).unwrap();
    let mut l = [0.25; 256];
    let mut r = l;
    p.process_stereo(&mut l, &mut r).unwrap();
    cfg.bands[0].bypass = true;
    p.automate(&cfg);
    for _ in 0..25 {
        l.fill(0.25);
        r.fill(0.25);
        p.process_stereo(&mut l, &mut r).unwrap();
    }
    assert_eq!(l[255], 0.25);
    l.fill(0.);
    r.fill(0.);
    p.process_stereo(&mut l, &mut r).unwrap();
    cfg.bands[0].bypass = false;
    p.automate(&cfg);
    l.fill(0.);
    r.fill(0.);
    p.process_stereo(&mut l, &mut r).unwrap();
    assert!(l.iter().all(|x| x.abs() < 1e-7));
}

#[test]
#[ignore = "release timing, run alone"]
fn bench_sleeping_bands() {
    for (name, bypassed, amplitude) in [("bypass", true, 0.4), ("silence", false, 0.)] {
        let mut cfg = MultibandConfig::new().with_band_count(6);
        cfg.oversampling = OversamplingFactor::X4;
        for band in &mut cfg.bands {
            band.bypass = bypassed;
        }
        let mut p = MultibandProcessor::new(&cfg.prepare(ProcessSpec::new(SR, 256).unwrap()).unwrap()).unwrap();
        let input: [f64; 256] = core::array::from_fn(|i| amplitude * (TAU * i as f64 / 256.).sin());
        let mut l;
        let mut r;
        for _ in 0..210 {
            l = input;
            r = input;
            p.process_stereo(&mut l, &mut r).unwrap();
        }
        let start = Instant::now();
        for _ in 0..200 {
            l = input;
            r = input;
            p.process_stereo(&mut l, &mut r).unwrap();
            std::hint::black_box(&l);
        }
        eprintln!("[cpu] {name} 6 bands 4x {:.1} us", start.elapsed().as_secs_f64() * 5000.);
    }
}

#[test]
#[ignore = "print the input-level and drive grid for comparison with the reference probe"]
fn preset_calibration_grid() {
    for style in 0..STYLES.len() {
        for drive in (0..=100).step_by(5) {
            for amplitude in [0.05, 0.25] {
                let mut cfg = MultibandConfig::new();
                cfg.bands[0].style_index = style;
                cfg.bands[0].drive = drive as f64 / 100.;
                cfg.bands[0].auto_gain = false;
                cfg.global_auto_gain = false;
                let mut p = MultibandProcessor::new(&cfg.prepare(ProcessSpec::new(SR, 256).unwrap()).unwrap()).unwrap();
                let mut l: Vec<_> = (0..24000).map(|i| amplitude * (TAU * 200. * i as f64 / SR).sin()).collect();
                let mut r = l.clone();
                p.process_stereo(&mut l, &mut r).unwrap();
                let spectrum = bh_spectrum(&l[12000..]);
                let harmonics: [f64; 8] = core::array::from_fn(|i| 20. * spectrum[50 * (i + 1)].max(1e-10).log10());
                eprintln!("[calibration] {style} {drive} {amplitude} {harmonics:?}");
            }
        }
    }
}
