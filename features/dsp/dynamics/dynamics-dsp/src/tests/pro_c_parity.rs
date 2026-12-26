//! Comprehensive FabFilter Pro-C 3 parity verification suite:
//! - Static transfer curves across all 12 styles, 4 modes, knees, ∞:1 ratio, range
//! - Attack / release / hold / auto-release timing on step inputs
//! - Exact lookahead latency (0–20 ms) and dry vs delayed-dry null
//! - Stereo link (0–100%, Mid-only, Side-only) and Mid/Side processing
//! - Sidechain EQ frequency response (HP, LP, Bell) + audition
//! - External sidechain & ducking
//! - Oversampling (Off / 2x / 4x / 8x) latency & anti-aliasing
//! - Character modes & Pro-C-style auto-gain
//! - Zero-allocation verification (counting allocator)
//! - CPU benchmark across oversampling rates

use std::f64::consts::PI;

use comp::CompressionStyle;

use crate::comp::components::{CharacterMode, DynamicsMode, GainComputer, db_gain};
use crate::comp::oversample::OversampleFactor;
use crate::comp::styles::{StyleCurveBehavior, style_spec};
use crate::comp::{
    CompressorConfig, Model, ProCControls, ProcessSpec, SidechainBand, SidechainSource, StereoLinkMode, biquad_magnitude_db,
};

const SR: f64 = 48_000.0;

fn make_processor(controls: ProCControls, mix: f64, stereo_link: f64, max_block: usize) -> crate::comp::CompressorProcessor {
    let mut cfg = CompressorConfig::new(Model::ProC(controls));
    cfg.mix = mix;
    cfg.stereo_link = stereo_link;
    cfg.prepare(ProcessSpec::new(SR, max_block).unwrap()).unwrap().processor()
}

/// Independent reference formula for all 4 dynamics modes (positive dB = attenuation, negative = boost).
fn reference_mode_reduction_db(mode: DynamicsMode, level_db: f64, threshold_db: f64, ratio: f64, knee_db: f64, range_db: f64) -> f64 {
    let half_knee = knee_db * 0.5;
    let slope = if ratio.is_infinite() { 1.0 } else { 1.0 - 1.0 / ratio };
    match mode {
        DynamicsMode::DownwardComp => {
            let over = level_db - threshold_db;
            let r = if over <= -half_knee {
                0.0
            } else if knee_db <= 1e-12 || over >= half_knee {
                over.max(0.0) * slope
            } else {
                (over + half_knee).powi(2) * slope / (2.0 * knee_db)
            };
            r.min(range_db)
        }
        DynamicsMode::UpwardComp => {
            let below = threshold_db - level_db;
            let b = if below <= -half_knee {
                0.0
            } else if knee_db <= 1e-12 || below >= half_knee {
                below.max(0.0) * slope
            } else {
                (below + half_knee).powi(2) * slope / (2.0 * knee_db)
            };
            -b.min(range_db)
        }
        DynamicsMode::DownwardExp => {
            let below = threshold_db - level_db;
            let r = if below <= -half_knee {
                0.0
            } else if ratio.is_infinite() {
                if knee_db <= 1e-12 {
                    if below > 0.0 { range_db } else { 0.0 }
                } else if below >= half_knee {
                    range_db
                } else {
                    ((below + half_knee) / knee_db) * range_db
                }
            } else {
                let exp_slope = (ratio - 1.0).max(0.0);
                if knee_db <= 1e-12 || below >= half_knee {
                    below.max(0.0) * exp_slope
                } else {
                    (below + half_knee).powi(2) * exp_slope / (2.0 * knee_db)
                }
            };
            r.min(range_db)
        }
        DynamicsMode::UpwardExp => {
            let over = level_db - threshold_db;
            let b = if over <= -half_knee {
                0.0
            } else if ratio.is_infinite() {
                if knee_db <= 1e-12 {
                    if over > 0.0 { range_db } else { 0.0 }
                } else if over >= half_knee {
                    range_db
                } else {
                    ((over + half_knee) / knee_db) * range_db
                }
            } else {
                let exp_slope = (ratio - 1.0).max(0.0);
                if knee_db <= 1e-12 || over >= half_knee {
                    over.max(0.0) * exp_slope
                } else {
                    (over + half_knee).powi(2) * exp_slope / (2.0 * knee_db)
                }
            };
            -b.min(range_db)
        }
    }
}

#[test]
fn static_curves_match_formula_for_every_style_mode_knee_ratio_and_range() {
    let threshold_db = -20.0;
    let levels = [-60.0, -40.0, -29.0, -24.0, -20.0, -16.0, -11.0, -6.0, 0.0];

    for style in CompressionStyle::ALL {
        let spec = style_spec(style);
        for mode in DynamicsMode::ALL {
            for knee_db in [0.0, 6.0, 18.0] {
                for ratio in [1.0, 1.5, 2.0, 4.0, 10.0, f64::INFINITY] {
                    for range_db in [6.0, 24.0, 60.0] {
                        let controls = ProCControls {
                            style,
                            mode,
                            threshold_db,
                            ratio,
                            knee_db,
                            range_db,
                            ..ProCControls::default()
                        };
                        let curve = controls.effective_curve();
                        let eff_knee = (knee_db + spec.knee_offset_db).clamp(0.0, 72.0);

                        for &level_db in &levels {
                            let expected = match (mode, spec.curve_behavior) {
                                (DynamicsMode::DownwardComp, _) if style == CompressionStyle::Classic => {
                                    let limit = 0.92 * range_db * (1.0 - 1.0 / ratio);
                                    reference_mode_reduction_db(mode, level_db, threshold_db, ratio, eff_knee, limit)
                                }
                                (DynamicsMode::DownwardComp, StyleCurveBehavior::Upward) => reference_mode_reduction_db(
                                    DynamicsMode::UpwardComp,
                                    level_db,
                                    threshold_db - 3.0,
                                    ratio,
                                    eff_knee,
                                    range_db,
                                ),
                                (DynamicsMode::DownwardComp, StyleCurveBehavior::DualTtm) => {
                                    let down = reference_mode_reduction_db(
                                        DynamicsMode::DownwardComp,
                                        level_db,
                                        threshold_db + 4.0,
                                        if ratio < 2.0 { 4.0 / (5.0 - ratio) } else { ratio / 1.5 },
                                        eff_knee,
                                        f64::INFINITY,
                                    );
                                    let up = reference_mode_reduction_db(
                                        DynamicsMode::UpwardComp,
                                        level_db,
                                        threshold_db - 5.8,
                                        ratio,
                                        eff_knee,
                                        f64::INFINITY,
                                    );
                                    down.min(range_db) + (0.46 * up).max(-0.6 * range_db)
                                }
                                _ => reference_mode_reduction_db(mode, level_db, threshold_db, ratio, eff_knee, range_db),
                            };
                            let actual = curve.reduction_db(level_db);
                            assert!(
                                (actual - expected).abs() < 1e-9,
                                "mismatch style={style:?} mode={mode:?} knee={knee_db} ratio={ratio} range={range_db} level={level_db}: got {actual}, expected {expected}"
                            );
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn end_to_end_steady_state_audio_matches_static_curve_across_modes_and_infinity_ratio() {
    for (mode, ratio, input_db, expected_reduction_db) in [
        (DynamicsMode::DownwardComp, 4.0, -8.0, 9.0),
        (DynamicsMode::DownwardComp, f64::INFINITY, -8.0, 12.0),
        (DynamicsMode::UpwardComp, 4.0, -32.0, -9.0),
        (DynamicsMode::DownwardExp, 2.0, -32.0, 12.0),
        (DynamicsMode::UpwardExp, 2.0, -14.0, -6.0),
    ] {
        let controls = ProCControls {
            style: CompressionStyle::Clean,
            mode,
            threshold_db: -20.0,
            ratio,
            knee_db: 0.0,
            range_db: 60.0,
            attack_ms: 0.5,
            release_ms: 5.0,
            ..ProCControls::default()
        };
        let mut proc = make_processor(controls, 1.0, 1.0, 512);
        let amp = db_gain(input_db);
        let mut out = [0.0; 2];
        for _ in 0..8_000 {
            out = proc.process_frame([amp, amp]);
        }
        let out_db = 20.0 * out[0].abs().log10();
        let actual_reduction_db = input_db - out_db;
        assert!(
            (actual_reduction_db - expected_reduction_db).abs() < 0.05,
            "mode={mode:?} ratio={ratio}: expected reduction {expected_reduction_db} dB, got {actual_reduction_db} dB"
        );
    }
}

#[test]
fn attack_and_release_timing_match_step_response_and_hold_delays_release() {
    let attack_ms = 20.0;
    let release_ms = 100.0;
    let controls = ProCControls {
        style: CompressionStyle::Clean,
        mode: DynamicsMode::DownwardComp,
        threshold_db: -20.0,
        ratio: 4.0,
        knee_db: 0.0,
        range_db: 60.0,
        attack_ms,
        release_ms,
        hold_ms: 0.0,
        ..ProCControls::default()
    };
    let mut proc = make_processor(controls, 1.0, 1.0, 512);
    // Warm up parameter smoothers at silence.
    for _ in 0..2048 {
        proc.process_frame([0.0, 0.0]);
    }

    // Step to 0 dBFS => target GR = (0 - (-20)) * (1 - 1/4) = 15 dB.
    let target_gr = 15.0;
    let attack_samples = (attack_ms * 0.001 * SR).round() as usize;
    let mut gr_at_tau_attack = 0.0;
    for i in 0..attack_samples {
        proc.process_frame([1.0, 1.0]);
        if i + 1 == attack_samples {
            gr_at_tau_attack = proc.gain_reduction_db()[0];
        }
    }
    // Exponential step response reaches (1 - 1/e) ≈ 63.21% of target at t = tau.
    let expected_at_tau = target_gr * (1.0 - (-1.0_f64).exp());
    assert!(
        (gr_at_tau_attack - expected_at_tau).abs() < 0.35,
        "attack at tau ({attack_ms} ms): got {gr_at_tau_attack:.3} dB, expected {expected_at_tau:.3} dB"
    );

    // Settle fully at 15 dB GR.
    for _ in 0..16_000 {
        proc.process_frame([1.0, 1.0]);
    }
    let settled = proc.gain_reduction_db()[0];
    assert!((settled - target_gr).abs() < 0.05, "settled GR={settled}");

    // Drop to silence: after t = release_ms, GR should decay to settled / e ≈ 36.79%.
    let release_samples = (release_ms * 0.001 * SR).round() as usize;
    for _ in 0..release_samples {
        proc.process_frame([0.0, 0.0]);
    }
    let gr_at_tau_release = proc.gain_reduction_db()[0];
    let expected_release = settled * (-1.0_f64).exp();
    assert!(
        (gr_at_tau_release - expected_release).abs() < 0.35,
        "release at tau ({release_ms} ms): got {gr_at_tau_release:.3} dB, expected {expected_release:.3} dB"
    );

    // Hold test: with 50 ms hold, GR must remain near settled value for 45 ms after drop.
    let mut hold_controls = controls;
    hold_controls.hold_ms = 50.0;
    let mut hold_proc = make_processor(hold_controls, 1.0, 1.0, 512);
    for _ in 0..16_000 {
        hold_proc.process_frame([1.0, 1.0]);
    }
    let held_peak = hold_proc.gain_reduction_db()[0];
    let check_samples = (45.0 * 0.001 * SR).round() as usize;
    for _ in 0..check_samples {
        hold_proc.process_frame([0.0, 0.0]);
    }
    let gr_during_hold = hold_proc.gain_reduction_db()[0];
    assert!(
        (gr_during_hold - held_peak).abs() < 0.1,
        "hold should prevent release during 45ms of 50ms hold: peak={held_peak:.3}, at 45ms={gr_during_hold:.3}"
    );
}

#[test]
fn auto_release_releases_faster_on_transients_than_sustained_material() {
    let controls = ProCControls {
        style: CompressionStyle::Clean,
        threshold_db: -20.0,
        ratio: 4.0,
        knee_db: 0.0,
        attack_ms: 1.0,
        release_ms: 120.0,
        auto_release: true,
        ..ProCControls::default()
    };

    // High-crest transient pulse train.
    let mut transient_proc = make_processor(controls, 1.0, 1.0, 512);
    for n in 0..12_000 {
        let x = if n % 480 < 24 { 1.0 } else { 0.0 };
        transient_proc.process_frame([x, x]);
    }
    // Brief 1 ms peak aligns GR without flattening the transient crest factor.
    for _ in 0..48 {
        transient_proc.process_frame([1.0, 1.0]);
    }
    let transient_start = transient_proc.gain_reduction_db()[0];
    for _ in 0..2400 {
        transient_proc.process_frame([0.0, 0.0]);
    }
    let transient_ratio = transient_proc.gain_reduction_db()[0] / transient_start.max(1e-6);

    // Sustained low-crest constant signal.
    let mut sustained_proc = make_processor(controls, 1.0, 1.0, 512);
    for _ in 0..12_048 {
        sustained_proc.process_frame([1.0, 1.0]);
    }
    let sustained_start = sustained_proc.gain_reduction_db()[0];
    for _ in 0..2400 {
        sustained_proc.process_frame([0.0, 0.0]);
    }
    let sustained_ratio = sustained_proc.gain_reduction_db()[0] / sustained_start.max(1e-6);

    assert!(
        transient_ratio < sustained_ratio - 0.05,
        "auto-release should recover faster after transients ({transient_ratio:.3}) than sustained ({sustained_ratio:.3})"
    );
}

#[test]
fn lookahead_latency_is_exact_and_dry_nulls_with_delayed_dry() {
    for lookahead_ms in [0.0, 1.0, 5.0, 12.5, 20.0] {
        let expected_samples = (lookahead_ms * 0.001 * SR).round() as usize;
        // Threshold 0 dB with quiet signal => unity gain compression, so wet == delayed dry.
        let controls = ProCControls {
            style: CompressionStyle::Clean,
            threshold_db: 0.0,
            ratio: 4.0,
            knee_db: 0.0,
            lookahead_ms,
            ..ProCControls::default()
        };
        let mut proc_wet = make_processor(controls, 1.0, 1.0, 2048);
        let mut proc_dry = make_processor(controls, 0.0, 1.0, 2048);
        assert_eq!(proc_wet.latency_samples(), expected_samples);
        assert_eq!(proc_dry.latency_samples(), expected_samples);

        // Impulse test verifies exact latency sample index.
        let n = expected_samples + 128;
        let mut impulse_l = vec![0.0; n];
        let mut impulse_r = vec![0.0; n];
        impulse_l[0] = 0.5;
        impulse_r[0] = -0.25;
        proc_dry.process_stereo(&mut impulse_l, &mut impulse_r).unwrap();
        for (i, (&l, &r)) in impulse_l.iter().zip(&impulse_r).enumerate() {
            let exp_l = if i == expected_samples { 0.5 } else { 0.0 };
            let exp_r = if i == expected_samples { -0.25 } else { 0.0 };
            assert!(
                (l - exp_l).abs() < 1e-14 && (r - exp_r).abs() < 1e-14,
                "lookahead={lookahead_ms}ms sample {i}: got ({l}, {r}), expected ({exp_l}, {exp_r})"
            );
        }

        // Program null test: dry-only output must exactly equal delayed input (0.0 residual),
        // and wet output on sub-threshold signal must also null with delayed dry!
        proc_wet.reset();
        proc_dry.reset();
        let block = 1024;
        let input_l: Vec<f64> = (0..block).map(|i| 0.25 * (2.0 * PI * 440.0 * i as f64 / SR).sin()).collect();
        let input_r: Vec<f64> = (0..block).map(|i| 0.20 * (2.0 * PI * 660.0 * i as f64 / SR).cos()).collect();
        let mut wet_l = input_l.clone();
        let mut wet_r = input_r.clone();
        let mut dry_l = input_l.clone();
        let mut dry_r = input_r.clone();
        proc_wet.process_stereo(&mut wet_l, &mut wet_r).unwrap();
        proc_dry.process_stereo(&mut dry_l, &mut dry_r).unwrap();

        let mut max_null_err = 0.0_f64;
        for i in 0..block {
            let expected_ref_l = if i >= expected_samples {
                input_l[i - expected_samples]
            } else {
                0.0
            };
            let expected_ref_r = if i >= expected_samples {
                input_r[i - expected_samples]
            } else {
                0.0
            };
            max_null_err = max_null_err
                .max((dry_l[i] - expected_ref_l).abs())
                .max((dry_r[i] - expected_ref_r).abs())
                .max((wet_l[i] - dry_l[i]).abs())
                .max((wet_r[i] - dry_r[i]).abs());
        }
        assert!(
            max_null_err < 1e-13,
            "lookahead={lookahead_ms}ms dry vs delayed-dry null residual = {max_null_err:e}"
        );
    }
}

#[test]
fn stereo_link_modes_and_mid_side_processing_are_correct() {
    let base = ProCControls {
        style: CompressionStyle::Clean,
        threshold_db: -20.0,
        ratio: 4.0,
        knee_db: 0.0,
        attack_ms: 0.5,
        release_ms: 10.0,
        ..ProCControls::default()
    };

    // 1. 0% link: loud L, quiet R -> L compressed, R untouched.
    let mut unlinked = make_processor(base, 1.0, 0.0, 512);
    for _ in 0..4000 {
        unlinked.process_frame([1.0, 0.01]);
    }
    let gr_unlinked = unlinked.gain_reduction_db();
    assert!(gr_unlinked[0] > 14.0 && gr_unlinked[1] < 0.05, "unlinked GR={gr_unlinked:?}");

    // 2. 100% link: loud L, quiet R -> both channels get identical GR.
    let mut linked = make_processor(base, 1.0, 1.0, 512);
    for _ in 0..4000 {
        linked.process_frame([1.0, 0.01]);
    }
    let gr_linked = linked.gain_reduction_db();
    assert!(
        (gr_linked[0] - gr_linked[1]).abs() < 1e-6 && gr_linked[0] > 14.0,
        "linked GR={gr_linked:?}"
    );

    // 3. 50% link: right channel gets intermediate reduction between 0% and 100%.
    let mut half = make_processor(base, 1.0, 0.5, 512);
    for _ in 0..4000 {
        half.process_frame([1.0, 0.01]);
    }
    let gr_half = half.gain_reduction_db();
    assert!(gr_half[1] > 5.0 && gr_half[1] < gr_half[0] - 2.0, "50% link GR={gr_half:?}");

    // 4. MidOnly: pure Side signal [0.8, -0.8] (Mid = 0) passes uncompressed; pure Mid [0.8, 0.8] compresses.
    let mut mid_only = make_processor(
        ProCControls {
            stereo_link_mode: StereoLinkMode::MidOnly,
            ..base
        },
        1.0,
        1.0,
        512,
    );
    let mut side_out = [0.0; 2];
    for _ in 0..4000 {
        side_out = mid_only.process_frame([0.8, -0.8]);
    }
    assert!(
        (side_out[0] - 0.8).abs() < 1e-4 && (side_out[1] + 0.8).abs() < 1e-4,
        "MidOnly must leave pure Side untouched: {side_out:?}"
    );
    mid_only.reset();
    let mut mid_out = [0.0; 2];
    for _ in 0..4000 {
        mid_out = mid_only.process_frame([0.8, 0.8]);
    }
    assert!(
        mid_out[0] < 0.35 && (mid_out[0] - mid_out[1]).abs() < 1e-6,
        "MidOnly must compress Mid: {mid_out:?}"
    );

    // 5. SideOnly: pure Mid signal [0.8, 0.8] passes uncompressed; pure Side [0.8, -0.8] compresses.
    let mut side_only = make_processor(
        ProCControls {
            stereo_link_mode: StereoLinkMode::SideOnly,
            ..base
        },
        1.0,
        1.0,
        512,
    );
    let mut mid_pass = [0.0; 2];
    for _ in 0..4000 {
        mid_pass = side_only.process_frame([0.8, 0.8]);
    }
    assert!(
        (mid_pass[0] - 0.8).abs() < 1e-4 && (mid_pass[1] - 0.8).abs() < 1e-4,
        "SideOnly must leave pure Mid untouched: {mid_pass:?}"
    );
    side_only.reset();
    let mut side_comp = [0.0; 2];
    for _ in 0..4000 {
        side_comp = side_only.process_frame([0.8, -0.8]);
    }
    assert!(
        side_comp[0].abs() < 0.35 && (side_comp[0] + side_comp[1]).abs() < 1e-6,
        "SideOnly must compress Side: {side_comp:?}"
    );

    // 6. Mid/Side processing with 0% link compresses Mid and Side independently.
    let mut ms = make_processor(ProCControls { ms_mode: true, ..base }, 1.0, 0.0, 512);
    let mut out = [0.0; 2];
    // Loud Mid (0.8) + quiet Side (0.02) => L=0.82, R=0.78.
    for _ in 0..4000 {
        out = ms.process_frame([0.82, 0.78]);
    }
    let out_mid = 0.5 * (out[0] + out[1]);
    let out_side = 0.5 * (out[0] - out[1]);
    assert!(out_mid < 0.35, "MS mode should compress loud Mid: {out_mid}");
    assert!(
        (out_side - 0.02).abs() < 0.002,
        "MS mode with 0% link should leave quiet Side uncompressed: {out_side}"
    );
}

#[test]
fn oversampling_preserves_low_sidechain_cutoffs() {
    for sidechain_hp_hz in [30.0, 45.0, 100.0] {
        let at_cutoff = |oversampling| {
            let controls = ProCControls {
                oversampling,
                sidechain_hp_hz,
                ..ProCControls::default()
            };
            make_processor(controls, 1.0, 1.0, 128).sidechain_magnitude_db(sidechain_hp_hz)
        };
        let reference = at_cutoff(OversampleFactor::Off);
        for factor in [OversampleFactor::X2, OversampleFactor::X4, OversampleFactor::X8] {
            assert!((at_cutoff(factor) - reference).abs() < 0.01);
        }
    }
}

#[test]
fn sidechain_eq_response_and_audition_match_filter_design() {
    // Configure HP @ 250 Hz, LP @ 4000 Hz, Bell @ 1000 Hz +9 dB Q=2.0, with audition enabled.
    let mut controls = ProCControls {
        style: CompressionStyle::Clean,
        sc_audition: true,
        sidechain_hp_hz: 250.0,
        sidechain_lp_hz: 4000.0,
        ..ProCControls::default()
    };
    controls.sc_eq[0] = SidechainBand {
        shape: 0, // Bell
        freq_hz: 1000.0,
        gain_db: 9.0,
        q: 2.0,
        ..SidechainBand::default()
    };

    let measure_db = |freq_hz: f64| -> f64 {
        let mut proc = make_processor(controls, 1.0, 1.0, 512);
        let mut peak = 0.0_f64;
        for n in 0..16_000 {
            let x = (2.0 * PI * freq_hz * n as f64 / SR).sin();
            let [y, _] = proc.process_frame([x, x]);
            if n >= 8_000 {
                peak = peak.max(y.abs());
            }
        }
        20.0 * peak.max(1e-9).log10()
    };

    let db_50 = measure_db(50.0);
    let db_1k = measure_db(1000.0);
    let db_12k = measure_db(12_000.0);

    // 50 Hz is ~2.3 octaves below 250 Hz 2nd-order Butterworth HP (~ -28 dB).
    assert!(db_50 < -20.0, "SC HP at 250 Hz should strongly attenuate 50 Hz, got {db_50:.2} dB");
    // 1000 Hz sits at the +9 dB Bell center (minus small HP/LP skirt loss).
    assert!(
        db_1k > 7.5 && db_1k < 10.0,
        "SC Bell +9 dB at 1 kHz should measure ~+9 dB, got {db_1k:.2} dB"
    );
    // 12 kHz is well above 4 kHz 2nd-order Butterworth LP (~ -19 dB).
    assert!(
        db_12k < -15.0,
        "SC LP at 4 kHz should strongly attenuate 12 kHz, got {db_12k:.2} dB"
    );

    // Verify analytical helper `biquad_magnitude_db` matches measured bell response within 0.2 dB.
    let mut bell_only = ProCControls {
        sc_audition: true,
        sidechain_hp_hz: 20.0,
        sidechain_lp_hz: 20.0,
        ..ProCControls::default()
    };
    bell_only.sc_eq[0] = SidechainBand {
        shape: 0,
        freq_hz: 1000.0,
        gain_db: 6.0,
        q: 1.4,
        ..SidechainBand::default()
    };
    let mut biquad = dsp_core::audio::biquad::Biquad::new();
    biquad.set(dsp_core::audio::biquad::FilterType::Peak { gain_db: 6.0 }, 1000.0, 1.4, SR);
    let analytic_1k = biquad_magnitude_db(&biquad, 1000.0, SR);
    assert!((analytic_1k - 6.0).abs() < 0.05, "analytic bell peak = {analytic_1k}");
    let mut proc = make_processor(bell_only, 1.0, 1.0, 512);
    let mut peak = 0.0_f64;
    for n in 0..16_000 {
        let x = (2.0 * PI * 1000.0 * n as f64 / SR).sin();
        let [y, _] = proc.process_frame([x, x]);
        if n >= 8_000 {
            peak = peak.max(y.abs());
        }
    }
    let measured_1k = 20.0 * peak.log10();
    assert!(
        (measured_1k - analytic_1k).abs() < 0.2,
        "measured bell ({measured_1k:.2} dB) vs analytic ({analytic_1k:.2} dB)"
    );
}

#[test]
fn external_sidechain_and_ducking_respond_to_key_not_main() {
    let controls = ProCControls {
        style: CompressionStyle::Clean,
        threshold_db: -20.0,
        ratio: 8.0,
        knee_db: 0.0,
        attack_ms: 0.5,
        release_ms: 20.0,
        ducking: true,
        sc_source: SidechainSource::External,
        ..ProCControls::default()
    };
    let mut proc = make_processor(controls, 1.0, 1.0, 512);

    // Loud main signal with silent key -> no ducking!
    let mut out = [0.0; 2];
    for _ in 0..4000 {
        out = proc.process_frame_with_sidechain([0.8, 0.8], [0.0, 0.0]);
    }
    assert!(
        (out[0] - 0.8).abs() < 1e-3 && proc.gain_reduction_db()[0] < 0.05,
        "ducking with silent key must not attenuate main: out={out:?}, gr={:?}",
        proc.gain_reduction_db()
    );

    // Loud key -> main gets ducked strongly!
    for _ in 0..4000 {
        out = proc.process_frame_with_sidechain([0.8, 0.8], [1.0, 1.0]);
    }
    assert!(
        out[0] < 0.15 && proc.gain_reduction_db()[0] > 16.0,
        "ducking with 0 dBFS key must duck main: out={out:?}, gr={:?}",
        proc.gain_reduction_db()
    );
}

#[test]
fn oversampling_latency_passband_and_aliasing_reduction() {
    for (factor, expected_latency) in [
        (OversampleFactor::Off, 0),
        (OversampleFactor::X2, 11),
        (OversampleFactor::X4, 17),
        (OversampleFactor::X8, 20),
    ] {
        let controls = ProCControls {
            style: CompressionStyle::Clean,
            threshold_db: 0.0,
            ratio: 1.0,
            oversampling: factor,
            ..ProCControls::default()
        };
        let mut proc = make_processor(controls, 1.0, 1.0, 512);
        assert_eq!(proc.latency_samples(), expected_latency);

        // 1 kHz sine should pass at unity gain (within 0.1 dB) for all oversampling factors.
        let mut l: Vec<f64> = (0..512).map(|i| 0.5 * (2.0 * PI * 1000.0 * i as f64 / SR).sin()).collect();
        let mut r = l.clone();
        proc.process_stereo(&mut l, &mut r).unwrap();
        let peak = l[128..].iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
        let gain_db = 20.0 * (peak / 0.5).log10();
        assert!(
            gain_db.abs() < 0.15,
            "oversampling {factor:?} 1 kHz passband gain = {gain_db:.3} dB"
        );
    }

    // Driven high-frequency tone (11 kHz) through Tube coloration should produce less aliasing
    // below 6 kHz at 4x oversampling than at 1x.
    let measure_alias_energy = |os: OversampleFactor| -> f64 {
        let controls = ProCControls {
            style: CompressionStyle::Clean,
            threshold_db: 0.0,
            ratio: 1.0,
            drive: 0.9,
            character_mode: CharacterMode::Tube,
            oversampling: os,
            ..ProCControls::default()
        };
        let mut proc = make_processor(controls, 1.0, 1.0, 512);
        let n = 2048;
        let mut out = Vec::with_capacity(n);
        for blk in 0..(n / 512) {
            let mut l: Vec<f64> = (0..512)
                .map(|i| 0.8 * (2.0 * PI * 11_000.0 * (blk * 512 + i) as f64 / SR).sin())
                .collect();
            let mut r = l.clone();
            proc.process_stereo(&mut l, &mut r).unwrap();
            out.extend_from_slice(&l);
        }
        // Check DFT magnitude at folded 3rd harmonic: 3 * 11 kHz = 33 kHz -> aliases to 15 kHz;
        // 5 * 11 kHz = 55 kHz -> aliases to 7 kHz; 4 * 11 kHz = 44 kHz -> aliases to 4 kHz!
        let slice = &out[512..];
        let mut energy = 0.0;
        for alias_hz in [4_000.0_f64, 7_000.0, 15_000.0] {
            let (mut re, mut im) = (0.0, 0.0);
            for (i, &s) in slice.iter().enumerate() {
                let w = 2.0 * PI * alias_hz * i as f64 / SR;
                re += s * w.cos();
                im -= s * w.sin();
            }
            energy += (re * re + im * im).sqrt() / slice.len() as f64;
        }
        energy
    };

    let alias_1x = measure_alias_energy(OversampleFactor::Off);
    let alias_4x = measure_alias_energy(OversampleFactor::X4);
    assert!(
        alias_4x < alias_1x * 0.5,
        "4x oversampling should reduce aliasing significantly: 1x={alias_1x:.5}, 4x={alias_4x:.5}"
    );
}

#[test]
fn auto_gain_and_character_modes_behave_sensibly() {
    let base = ProCControls {
        style: CompressionStyle::Clean,
        threshold_db: -24.0,
        ratio: 4.0,
        knee_db: 6.0,
        auto_makeup: false,
        ..ProCControls::default()
    };
    let auto_db = base.effective_curve().auto_gain_db();
    assert!(auto_db > 3.0 && auto_db < 18.0, "expected meaningful auto-gain dB, got {auto_db}");

    // Every character mode must be finite and alter a driven signal smoothly.
    let mut signatures = Vec::new();
    for mode in CharacterMode::ALL {
        let mut proc = make_processor(
            ProCControls {
                threshold_db: 0.0,
                ratio: 1.0,
                drive: 0.75,
                character_mode: mode,
                ..ProCControls::default()
            },
            1.0,
            1.0,
            512,
        );
        let mut sum = 0.0;
        for i in 0..1024 {
            let x = 0.7 * (2.0 * PI * 300.0 * i as f64 / SR).sin();
            let [y, _] = proc.process_frame([x, x]);
            assert!(y.is_finite());
            sum += y.abs();
        }
        signatures.push((mode, sum));
    }
    assert!(signatures.iter().all(|(_, s)| *s > 100.0));
}

#[test]
fn pro_c_process_apply_lookahead_and_oversampling_switches_allocate_nothing() {
    let spec = ProcessSpec::new(SR, 512).unwrap();
    let controls_a = ProCControls {
        style: CompressionStyle::Vocal,
        threshold_db: -18.0,
        ratio: 4.0,
        knee_db: 6.0,
        lookahead_ms: 5.0,
        oversampling: OversampleFactor::Off,
        ..ProCControls::default()
    };
    let controls_b = ProCControls {
        style: CompressionStyle::Ttm,
        threshold_db: -24.0,
        ratio: f64::INFINITY,
        knee_db: 12.0,
        lookahead_ms: 20.0,
        oversampling: OversampleFactor::X4,
        drive: 0.5,
        character_mode: CharacterMode::Tube,
        ..ProCControls::default()
    };
    let prep_a = CompressorConfig::new(Model::ProC(controls_a)).prepare(spec).unwrap();
    let prep_b = CompressorConfig::new(Model::ProC(controls_b)).prepare(spec).unwrap();
    let mut proc = prep_a.processor();

    let mut l = [0.4_f64; 512];
    let mut r = [-0.3_f64; 512];
    let kl = [0.6_f64; 512];
    let kr = [0.6_f64; 512];

    // Everything inside assert_no_alloc must perform ZERO heap allocations.
    dsp_core::golden::assert_no_alloc(|| {
        proc.process_stereo(&mut l, &mut r).unwrap();
        proc.apply(&prep_b).unwrap();
        proc.process_stereo_with_sidechain(&mut l, &mut r, &kl, &kr).unwrap();
        proc.apply(&prep_a).unwrap();
        proc.reset();
        proc.process_stereo(&mut l, &mut r).unwrap();
    });
}

#[test]
fn oversampled_dry_nulls_across_irregular_blocks_and_single_frames() {
    for oversampling in [
        OversampleFactor::Off,
        OversampleFactor::X2,
        OversampleFactor::X4,
        OversampleFactor::X8,
    ] {
        let controls = ProCControls {
            oversampling,
            lookahead_ms: 7.5,
            ..ProCControls::default()
        };
        let mut processor = make_processor(controls, 0.0, 1.0, 173);
        let delay = 360 + oversampling.latency_samples();
        let input: Vec<_> = (0..1200).map(|n| (n as f64 * 2.7).sin()).collect();
        let mut left = input.clone();
        let mut right: Vec<_> = input.iter().map(|x| -x).collect();
        for (l, r) in left.chunks_mut(173).zip(right.chunks_mut(173)) {
            [l[0], r[0]] = processor.process_frame([l[0], r[0]]);
            processor.process_stereo(&mut l[1..], &mut r[1..]).unwrap();
        }
        for i in 0..left.len() {
            let sample = i.checked_sub(delay).map_or(0.0, |j| input[j]);
            assert_eq!([left[i], right[i]], [sample, -sample], "{oversampling:?} at {i}");
        }
    }
}

// Linux reports time scheduled on a CPU separately from time waiting to run.
// Read only at the benchmark boundaries, outside the measured audio loop.
fn thread_cpu_ns() -> Option<u64> {
    std::fs::read_to_string("/proc/thread-self/schedstat")
        .ok()?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

#[test]
#[ignore = "manual CPU benchmark"]
fn bench_pro_c_cpu_cost() {
    for style in [CompressionStyle::Vocal, CompressionStyle::Pumping, CompressionStyle::Ttm] {
        bench_style(style);
    }
}

fn bench_style(style: CompressionStyle) {
    use std::time::Instant;

    let block_size = 128;
    let blocks = 4000; // ~10.67 seconds of stereo audio at 48 kHz
    let audio_seconds = (block_size * blocks) as f64 / SR;

    for factor in [
        OversampleFactor::Off,
        OversampleFactor::X2,
        OversampleFactor::X4,
        OversampleFactor::X8,
    ] {
        let mut controls = ProCControls {
            style,
            threshold_db: -18.0,
            ratio: 4.0,
            knee_db: 6.0,
            attack_ms: 5.0,
            release_ms: 80.0,
            auto_release: true,
            lookahead_ms: 4.0,
            drive: 0.35,
            character_mode: CharacterMode::Tube,
            sidechain_hp_hz: 100.0,
            oversampling: factor,
            ..ProCControls::default()
        };
        controls.sc_eq[0] = SidechainBand {
            shape: 0,
            freq_hz: 3000.0,
            gain_db: 3.0,
            q: 1.0,
            ..SidechainBand::default()
        };
        let mut proc = make_processor(controls, 0.85, 1.0, block_size);
        let src_l: Vec<f64> = (0..block_size).map(|i| 0.6 * (2.0 * PI * 440.0 * i as f64 / SR).sin()).collect();
        let src_r: Vec<f64> = (0..block_size).map(|i| 0.5 * (2.0 * PI * 554.37 * i as f64 / SR).cos()).collect();
        let mut l = src_l.clone();
        let mut r = src_r.clone();

        // Warmup
        for _ in 0..50 {
            l.copy_from_slice(&src_l);
            r.copy_from_slice(&src_r);
            proc.process_stereo(&mut l, &mut r).unwrap();
        }

        let cpu_start = thread_cpu_ns();
        let start = Instant::now();
        let mut sink = 0.0_f64;
        for _ in 0..blocks {
            l.copy_from_slice(&src_l);
            r.copy_from_slice(&src_r);
            proc.process_stereo(&mut l, &mut r).unwrap();
            sink += l[0] + r[block_size - 1];
        }
        let elapsed = start.elapsed();
        let wall_us = elapsed.as_secs_f64() * 1e6 / blocks as f64;
        let cpu = cpu_start.zip(thread_cpu_ns()).and_then(|(start, end)| end.checked_sub(start));
        let Some(ns) = cpu else {
            println!("{factor:?}: {wall_us:.2} us/block elapsed, thread CPU clock unavailable");
            continue;
        };
        let secs = ns as f64 * 1e-9;
        let us_per_block = (secs * 1e6) / blocks as f64;
        let ns_per_frame = (secs * 1e9) / (blocks * block_size) as f64;
        let cpu_pct = (secs / audio_seconds) * 100.0;
        println!(
            "Pro-C CPU ({style:?}, {factor:?}, 48kHz, 128f): {us_per_block:.2} us/block CPU | {wall_us:.2} us/block elapsed | {ns_per_frame:.1} ns/frame | {cpu_pct:.3}% of 1 core (sink={sink:.2})"
        );
        assert!(sink.is_finite());
    }
}

#[test]
fn silent_external_key_cannot_hear_the_program_even_in_feedback_styles() {
    for style in CompressionStyle::ALL {
        for ducking in [false, true] {
            let controls = ProCControls {
                style,
                ducking,
                sc_source: SidechainSource::External,
                threshold_db: -32.0,
                feedback: 0.6,
                ..Default::default()
            };
            let mut loud = make_processor(controls, 1.0, 1.0, 128);
            let mut quiet = make_processor(controls, 1.0, 1.0, 128);
            for block in 0..48 {
                let key = if block < 24 { [0.0; 128] } else { [0.25; 128] };
                for (proc, level) in [(&mut loud, 0.8), (&mut quiet, 0.001)] {
                    proc.process_stereo_with_sidechain(&mut [level; 128], &mut [level; 128], &key, &key)
                        .unwrap();
                }
                assert_eq!(
                    loud.gain_reduction_db(),
                    quiet.gain_reduction_db(),
                    "{style:?} ducking={ducking} block={block}"
                );
                if ducking && block < 24 {
                    assert_eq!(loud.gain_reduction_db(), [0.0; 2], "{style:?}");
                }
            }
            if ducking {
                assert!(loud.gain_reduction_db()[0] > 6.0, "{style:?}");
            }
        }
    }
}

#[test]
fn feedback_compression_is_independent_of_parallel_mix_and_makeup() {
    for oversampling in [OversampleFactor::Off, OversampleFactor::X2] {
        let controls = ProCControls {
            style: CompressionStyle::Classic,
            oversampling,
            ..Default::default()
        };
        let mut wet = make_processor(controls, 1.0, 1.0, 128);
        let mut parallel = make_processor(controls, 0.25, 1.0, 128);
        let mut boosted = make_processor(
            ProCControls {
                output_gain_db: 9.0,
                ..controls
            },
            1.0,
            1.0,
            128,
        );
        for block in 0..48 {
            let input = core::array::from_fn::<_, 128, _>(|i| 0.7 * (2.0 * PI * 110.0 * (128 * block + i) as f64 / SR).sin());
            for proc in [&mut wet, &mut parallel, &mut boosted] {
                let mut left = input;
                let mut right = input;
                proc.process_stereo(&mut left, &mut right).unwrap();
            }
            for other in [&parallel, &boosted] {
                assert!(
                    (wet.gain_reduction_db()[0] - other.gain_reduction_db()[0]).abs() < 1e-9,
                    "{oversampling:?} block={block}"
                );
            }
        }
    }
}

#[test]
fn upward_gain_clears_between_phrases_and_on_loud_notes() {
    for (style, mode) in [
        (CompressionStyle::Upward, DynamicsMode::DownwardComp),
        (CompressionStyle::Ttm, DynamicsMode::DownwardComp),
        (CompressionStyle::Clean, DynamicsMode::UpwardComp),
    ] {
        let controls = ProCControls {
            style,
            mode,
            threshold_db: -24.0,
            attack_ms: 5.0,
            release_ms: 100.0,
            range_db: 60.0,
            ..Default::default()
        };
        let mut proc = make_processor(controls, 1.0, 1.0, 480);
        let mut feed = |sample: f64, blocks: usize| {
            let mut last_block = [0.0; 480];
            for _ in 0..blocks {
                let mut left = [sample; 480];
                proc.process_stereo(&mut left, &mut [sample; 480]).unwrap();
                last_block = left;
            }
            last_block
        };
        assert!(feed(0.005, 100)[479] > 0.007, "{style:?} must lift quiet detail");
        assert!(feed(0.5, 4)[479] < 0.501, "{style:?} kept boosting a loud note");
        for rest in [10, 20, 30, 100] {
            feed(0.0, rest);
            assert!(
                feed(0.5, 1).iter().all(|&sample| sample < 0.501),
                "{style:?} accumulated boost during a rest"
            );
        }
    }
}

#[test]
fn optical_release_blends_two_independent_time_constants() {
    use crate::comp::{AdaptiveEnvelope, Envelope};
    for sr in [44_100.0, 96_000.0] {
        let mut env = AdaptiveEnvelope::new(sr, 0.0, 100.0);
        env.configure(sr, 0.0, 100.0, 0.0, false, 0.0, 0.0, 1.0, 1.0, 0.5, 0.0);
        env.reduction_db(12.0);
        let mut reduction = 0.0;
        for _ in 0..(sr as usize / 10) {
            reduction = env.reduction_db(0.0);
        }
        let expected = 12.0 * (0.825 * (-1.0_f64).exp() + 0.175 * (-0.2_f64).exp());
        assert!((reduction - expected).abs() < 1e-8, "{sr} Hz, got {reduction}");
    }
}

#[test]
fn punch_tracks_measured_tone_burst_attack_and_recovery() {
    // Independent Pro-C 3 reference, 1 kHz, -40 to -12.04 dBFS and back.
    // Each reading is attenuation over a 20 ms window, not a meter sample.
    let controls = ProCControls {
        style: CompressionStyle::Punch,
        threshold_db: -24.0,
        attack_ms: 10.0,
        release_ms: 100.0,
        range_db: 12.0,
        ..Default::default()
    };
    let mut proc = make_processor(controls, 1.0, 1.0, 960);
    for window in 0..115 {
        let amplitude = if (50..100).contains(&window) { 0.25 } else { 0.01 };
        let mut left = core::array::from_fn::<_, 960, _>(|i| amplitude * (2.0 * PI * 1000.0 * i as f64 / SR).sin());
        let mut right = left;
        proc.process_stereo(&mut left, &mut right).unwrap();
        let reference = match window {
            50 => 4.87,
            52 => 8.07,
            74 => 8.12,
            100 => 6.87,
            104 => 1.86,
            114 => 0.07,
            _ => continue,
        };
        let power = left.iter().map(|x| x * x).sum::<f64>() / left.len() as f64;
        let attenuation = 10.0 * (0.5 * amplitude * amplitude / power).log10();
        assert!((attenuation - reference).abs() < 0.5, "window {window} measured {attenuation} dB");
    }
}

#[test]
fn pumping_releases_from_the_detected_peak_before_range_limiting() {
    // 100 ms into recovery from a -6 dBFS tone the reference has about
    // 3 dB of reduction left, whether the range was 6 or 18 dB.
    for range_db in [6.0, 18.0] {
        let controls = ProCControls {
            style: CompressionStyle::Pumping,
            threshold_db: -24.0,
            attack_ms: 10.0,
            release_ms: 100.0,
            range_db,
            ..Default::default()
        };
        let mut proc = make_processor(controls, 1.0, 1.0, 48);
        for ms in 0..350 {
            let amplitude = if ms < 200 { 0.5 } else { 0.01 };
            let mut left = core::array::from_fn::<_, 48, _>(|i| amplitude * (2.0 * PI * i as f64 / 48.0).sin());
            let mut right = left;
            proc.process_stereo(&mut left, &mut right).unwrap();
            let expected: f64 = match ms {
                199 => 13.47,
                225 => 12.5,
                250 => 9.93,
                275 => 6.6,
                300 => 2.99,
                349 => 0.0,
                _ => continue,
            };
            let reduction = proc.gain_reduction_db()[0];
            assert!(
                (reduction - expected.min(range_db)).abs() < 0.65,
                "{ms} ms, {range_db} dB range, got {reduction}"
            );
        }
    }
}

#[test]
fn ttm_matches_measured_band_levels_and_preserves_parallel_phase() {
    // Reference tone sweep, 48 kHz, -24 dB threshold, 4:1, 6 dB knee.
    for (hz, expected) in [
        (60.0, [-3.79, 6.89]),
        (100.0, [-4.24, 5.80]),
        (500.0, [-2.12, 8.68]),
        (2500.0, [-4.24, 7.09]),
        (8000.0, [-2.21, 11.56]),
    ] {
        for (input_db, reference) in [(-36.0, expected[0]), (-6.0, expected[1])] {
            let measured = ttm_tone_reduction(hz, input_db, 4.0, 1.0);
            assert!((measured - reference).abs() < 0.9, "{hz} Hz at {input_db} dBFS, got {measured}");
        }
        let parallel = ttm_tone_reduction(hz, -12.0, 1.0, 0.5);
        assert!(parallel.abs() < 0.01, "{hz} Hz cancelled by {parallel} dB");
    }
}

fn ttm_tone_reduction(hz: f64, input_db: f64, ratio: f64, mix: f64) -> f64 {
    let controls = ProCControls {
        style: CompressionStyle::Ttm,
        threshold_db: -24.0,
        attack_ms: 10.0,
        release_ms: 100.0,
        range_db: 12.0,
        ratio,
        ..Default::default()
    };
    let mut proc = make_processor(controls, mix, 1.0, 480);
    let amplitude = db_gain(input_db);
    let mut power = 0.0;
    for block in 0..50 {
        let mut left = core::array::from_fn::<_, 480, _>(|i| amplitude * (2.0 * PI * hz * (block * 480 + i) as f64 / SR).sin());
        let mut right = left;
        proc.process_stereo(&mut left, &mut right).unwrap();
        if block >= 40 {
            power += left.iter().map(|x| x * x).sum::<f64>();
        }
    }
    10.0 * (0.5 * amplitude * amplitude * 4800.0 / power).log10()
}

#[test]
fn ttm_dry_is_exact_and_reset_clears_every_band() {
    for oversampling in [
        OversampleFactor::Off,
        OversampleFactor::X2,
        OversampleFactor::X4,
        OversampleFactor::X8,
    ] {
        let controls = ProCControls {
            style: CompressionStyle::Ttm,
            oversampling,
            lookahead_ms: 1.0,
            ..Default::default()
        };
        let mut dry = make_processor(controls, 0.0, 1.0, 256);
        let mut wet = make_processor(controls, 1.0, 1.0, 256);
        let signal = core::array::from_fn::<_, 256, _>(|i| (i as f64 * 0.51).sin());
        let mut left = signal;
        let mut right = signal.map(|x| -x);
        dry.process_stereo(&mut left, &mut right).unwrap();
        let latency = dry.latency_samples();
        assert_eq!(left[latency..], signal[..256 - latency]);
        assert!(left.iter().zip(right).all(|(a, b)| *a == -b));
        wet.process_stereo(&mut left, &mut right).unwrap();
        wet.reset();
        left.fill(0.0);
        right.fill(0.0);
        wet.process_stereo(&mut left, &mut right).unwrap();
        assert_eq!(left, [0.0; 256]);
        assert_eq!(right, left);
    }
}

#[test]
fn every_band_tracks_the_wideband_curve_attack_and_release() {
    use crate::comp::multiband::{MultiBandCompressor, MultibandConfig};
    let mut cfg = MultibandConfig {
        count: 6,
        ..Default::default()
    };
    let mut bank = MultiBandCompressor::new(SR);
    for (i, b) in cfg.bands.iter_mut().enumerate() {
        b.controls = ProCControls {
            threshold_db: -24. + i as f64,
            ratio: 2. + i as f64,
            attack_ms: 0.3 + i as f64,
            release_ms: 25. + i as f64 * 5.,
            mode: DynamicsMode::from_id((i % 4) as i32),
            sc_source: SidechainSource::External,
            ..Default::default()
        };
    }
    bank.apply(cfg);
    let mut refs = cfg.bands.map(|b| make_processor(b.controls, 1., 1., 1));
    let mut peak = [0_f64; 6];
    for i in 0..16000 {
        let key = if (500..4000).contains(&i) { [0.8; 2] } else { [0.01; 2] };
        bank.process_frame([0.1; 2], key);
        for (j, reference) in refs.iter_mut().enumerate() {
            reference.process_frame_with_sidechain([0.1; 2], key);
            let want = reference.gain_reduction_db()[0];
            peak[j] = peak[j].max(want.abs());
            assert!((bank.reduction[j] - want).abs() < 1e-8, "band {j}, frame {i}");
        }
    }
    assert!(peak.iter().all(|g| *g > 0.1), "{peak:?}");
}

#[test]
fn six_band_processing_and_changes_allocate_nothing() {
    use crate::comp::multiband::{MultiBandCompressor, MultibandConfig};
    use multiband_dsp::Phase;
    let mut bank = MultiBandCompressor::new(SR);
    let mut cfg = MultibandConfig {
        count: 6,
        ..Default::default()
    };
    dsp_core::golden::assert_no_alloc(|| {
        for phase in [Phase::Linear, Phase::Dynamic, Phase::Minimum] {
            cfg.phase = phase;
            cfg.bands[2].controls.sc_source = SidechainSource::External;
            cfg.bands[4].controls.style = CompressionStyle::Ttm;
            bank.apply(cfg);
            for _ in 0..4096 {
                std::hint::black_box(bank.process_frame([0.2, -0.5], [0.3; 2]));
            }
        }
    });
}

#[test]
#[ignore = "manual six-band CPU benchmark"]
fn bench_six_bands() {
    use crate::comp::multiband::{MultiBandCompressor, MultibandConfig};
    use multiband_dsp::Phase;
    let input: [_; 128] = core::array::from_fn(|i| [(0.1 * i as f64).sin() * 0.6, (0.2 * i as f64).cos() * 0.5]);
    for phase in [Phase::Linear, Phase::Dynamic, Phase::Minimum] {
        let mut bank = MultiBandCompressor::new(SR);
        bank.apply(MultibandConfig {
            count: 6,
            phase,
            ..Default::default()
        });
        let mut block = || {
            for sample in input {
                std::hint::black_box(bank.process_frame(sample, [0.; 2]));
            }
        };
        for _ in 0..50 {
            block();
        }
        let start = thread_cpu_ns().unwrap();
        for _ in 0..4000 {
            block();
        }
        let us = (thread_cpu_ns().unwrap() - start) as f64 / 4_000_000.;
        println!("{phase:?} {us:.2} us/block {:.3}% of one core", us * SR / 1280000.);
    }
}

#[test]
fn solo_mute_bypass_and_parallel_gain_keep_their_own_band() {
    use crate::comp::multiband::{MultiBandCompressor, MultibandConfig};
    let mut bank = MultiBandCompressor::new(SR);
    let mut cfg = MultibandConfig {
        count: 6,
        output_db: 6.,
        ..Default::default()
    };
    let mut steady = |cfg| {
        bank.apply(cfg);
        bank.reset();
        let mut last = 0.;
        for _ in 0..4800 {
            last = bank.process_frame([0.5; 2], [0.; 2])[0];
        }
        last
    };
    let dry = 0.5 * db_gain(6.);
    cfg.bands[0].solo = true;
    let wet = steady(cfg);
    assert!(wet > 0. && wet < dry * 0.6);
    cfg.bands[0].mute = true;
    assert_eq!(steady(cfg), 0.);
    cfg.bands[0].mute = false;
    cfg.bands[0].bypass = true;
    assert!((steady(cfg) - dry).abs() < 1e-6);
    cfg.bands[0].bypass = false;
    cfg.bands[0].mix = 0.5;
    cfg.mix = 0.5;
    assert!((steady(cfg) - (dry * 0.75 + wet * 0.25)).abs() < 1e-6);
    cfg.bands[0].solo = false;
    cfg.bands[4].solo = true;
    assert!(steady(cfg).abs() < 1e-6);
}

#[test]
fn block_meter_uses_channel_peaks_even_when_the_last_frame_is_quiet() {
    for oversampling in [OversampleFactor::Off, OversampleFactor::X4] {
        let controls = ProCControls {
            oversampling,
            lookahead_ms: 0.,
            input_gain_db: 0.,
            ..Default::default()
        };
        let mut compressor = make_processor(controls, 1., 1., 256);
        let mut left = [0.; 256];
        let mut right = [0.; 256];
        left[10] = -0.8;
        right[78] = 0.4;
        compressor.process_stereo(&mut left, &mut right).unwrap();
        let meter = compressor.meter();
        let db = |x: f64| 20. * x.log10();
        let peak = |samples: &[f64]| samples.iter().map(|x| x.abs()).fold(0., f64::max);
        assert_eq!(meter.input_db, [db(0.8), db(0.4)]);
        assert_eq!(meter.output_db, [db(peak(&left)), db(peak(&right))]);
    }
}
