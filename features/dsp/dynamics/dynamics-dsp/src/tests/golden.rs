//! Reference vectors and stability invariants for the unified compressor core.

use comp::CompressionStyle;
use dsp_core::golden;
use dsp_core::golden::{Golden, signal};

use crate::comp::chain::CompChain;
use crate::comp::components::{DynamicsMode, GainComputer};
use crate::comp::multiband::MultiBandCompressor;
use crate::comp::{CompressorConfig, CompressorProcessor, Model, ProCControls, ProcessSpec};

const SAMPLE_RATE: f64 = 48_000.0;
const GENERATOR_RATE: f32 = 48_000.0;
const LEN: usize = 8192;

fn program(len: usize) -> Vec<f64> {
    let hits = signal::transients(len, GENERATOR_RATE);
    let bed = signal::sine(len, 110.0, GENERATOR_RATE);
    signal::widen(&hits)
        .into_iter()
        .zip(signal::widen(&bed))
        .map(|(hit, tone)| hit.mul_add(0.9, tone * 0.15))
        .collect()
}

fn compressor(style: CompressionStyle) -> CompressorProcessor {
    let controls = ProCControls {
        style,
        threshold_db: -18.0,
        ratio: 4.0,
        knee_db: 6.0,
        attack_ms: 5.0,
        release_ms: 80.0,
        ..ProCControls::default()
    };
    CompressorConfig::new(Model::ProC(controls))
        .prepare(ProcessSpec::new(SAMPLE_RATE, 1024).unwrap())
        .unwrap()
        .processor()
}

#[test]
fn every_style_holds_its_reference_on_program_material() {
    let g: Golden = golden!();
    let input = program(LEN);
    for style in CompressionStyle::ALL {
        let mut comp = compressor(style);
        let out: Vec<f64> = input.iter().map(|&x| comp.process_frame([x, x])[0]).collect();
        let name = style.label().to_lowercase();
        dsp_core::assert_golden!(g, &format!("style_{name}"), &out);
    }
}

#[test]
fn the_gain_reduction_trajectory_is_pinned_not_just_the_output() {
    let g: Golden = golden!();
    let input = program(LEN);
    let mut comp = compressor(CompressionStyle::Classic);
    let mut trajectory = Vec::with_capacity(LEN);
    for &x in &input {
        let _ = comp.process_frame([x, x]);
        trajectory.push(comp.gain_reduction_db()[0]);
    }
    dsp_core::assert_golden!(g, "gain_reduction_trajectory", &trajectory);
}

#[test]
fn the_static_gain_curve_is_pinned_per_style() {
    let g: Golden = golden!();
    for style in CompressionStyle::ALL {
        let controls = ProCControls {
            style,
            mode: DynamicsMode::DownwardComp,
            threshold_db: -18.0,
            ratio: 4.0,
            knee_db: 9.0,
            range_db: 60.0,
            ..ProCControls::default()
        };
        let curve = controls.effective_curve();
        let out: Vec<f64> = (0..1024)
            .map(|n| curve.reduction_db(f64::from(n).mul_add(72.0 / 1024.0, -60.0)))
            .collect();
        let name = style.label().to_lowercase();
        dsp_core::assert_golden!(g, &format!("curve_{name}"), &out);
    }
}

#[test]
fn extreme_settings_hold_their_references() {
    let g: Golden = golden!();
    let input = program(LEN);
    for (name, threshold, ratio, knee) in [
        ("limit", -30.0_f64, f64::INFINITY, 0.0_f64),
        ("gentle", -6.0, 1.5, 24.0),
        ("hard_knee", -18.0, 8.0, 0.0),
    ] {
        let controls = ProCControls {
            style: CompressionStyle::Clean,
            threshold_db: threshold,
            ratio,
            knee_db: knee,
            attack_ms: 5.0,
            release_ms: 80.0,
            ..ProCControls::default()
        };
        let mut comp = CompressorConfig::new(Model::ProC(controls))
            .prepare(ProcessSpec::new(SAMPLE_RATE, 1024).unwrap())
            .unwrap()
            .processor();
        let out: Vec<f64> = input.iter().map(|&x| comp.process_frame([x, x])[0]).collect();
        dsp_core::assert_golden!(g, &format!("extreme_{name}"), &out);
    }
}

#[test]
fn the_multiband_split_holds_its_reference() {
    let g: Golden = golden!();
    let input = program(LEN);
    let mut multi = MultiBandCompressor::new(SAMPLE_RATE);
    let mut config = crate::comp::multiband::MultibandConfig::default();
    for band in &mut config.bands {
        band.controls.ratio = 3.;
        band.controls.attack_ms = 8.;
        band.controls.release_ms = 120.;
    }
    multi.apply(config);
    multi.reset();

    let out: Vec<f64> = input
        .iter()
        .enumerate()
        .map(|(n, x)| multi.process_frame([*x, *x], [0.; 2])[n % 2])
        .collect();
    dsp_core::assert_golden!(g, "multiband", &out);
}

#[test]
fn the_full_chain_holds_its_reference_in_stereo() {
    let g: Golden = golden!();
    let bed = program(LEN);
    let other = signal::widen(&signal::noise(LEN, 0x00C0_FFEE));
    let mut chain = CompChain::new();
    let mut cfg = chain.pro_c_config();
    if let Model::ProC(ref mut c) = cfg.model {
        c.threshold_db = -15.0;
        c.ratio = 4.0;
    }
    chain.apply_pro_c(cfg);
    chain.set_sidechain_freq(120.0);
    chain.set_lookahead(2.0);

    let mut out = Vec::with_capacity(LEN * 2);
    for (l, r) in bed.iter().zip(&other) {
        let (mut left, mut right) = (*l, *r);
        chain.process_sample(&mut left, &mut right);
        out.push(left);
        out.push(right);
    }
    dsp_core::assert_golden!(g, "chain_stereo_lookahead", &out);
}

#[test]
fn no_style_diverges() {
    let input = program(4096);
    for style in CompressionStyle::ALL {
        let mut comp = compressor(style);
        for (n, &x) in input.iter().enumerate() {
            let [l, r] = comp.process_frame([x, -x * 0.5]);
            assert!(l.is_finite() && r.is_finite(), "{style:?} produced ({l}, {r}) at sample {n}");
        }
    }
}

#[test]
fn silence_stays_silent_through_every_style() {
    for style in CompressionStyle::ALL {
        let mut comp = compressor(style);
        let mut worst = 0.0_f64;
        for _ in 0..4096 {
            let [l, r] = comp.process_frame([0.0, 0.0]);
            worst = worst.max(l.abs()).max(r.abs());
        }
        assert!(worst < 1e-12, "style {style:?} emitted {worst} on silence");
    }
}

#[test]
fn processing_allocates_nothing() {
    let input = program(1024);
    let mut comp = compressor(CompressionStyle::Classic);
    let mut multi = MultiBandCompressor::new(SAMPLE_RATE);

    let mut chain = CompChain::new();
    chain.set_lookahead(3.0);

    let mut sink = 0.0_f64;
    let mut run = |sink: &mut f64| {
        for (n, &x) in input.iter().enumerate() {
            let ch = n % 2;
            let [l, r] = comp.process_frame([x, x]);
            *sink += l + r + multi.process_frame([x, x], [0.; 2])[ch];
            let (mut cl, mut cr) = (x, x);
            chain.process_sample(&mut cl, &mut cr);
            *sink += cl + cr;
        }
    };
    run(&mut sink);
    dsp_core::golden::assert_no_alloc(|| run(&mut sink));
    assert!(sink.is_finite());
}
