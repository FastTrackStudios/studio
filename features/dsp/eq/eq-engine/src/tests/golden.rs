//! eq-dsp's reference renders (moved with it from old Studio, `tests/golden`)
//! played through the engine's processor: the same engine, set up as the
//! reference test sets it up, driven by the same signals in blocks of 512
//! through `process`. The engine hands the stage `f32` and takes `f32`
//! back; the signals are `f32` already, so its output is the reference
//! rounded to `f32`: within the golden's tolerance, never bit-exact.

use crate::{Eq, Stage};
use audio::Audio;
use dsp_core::golden::{Golden, signal};
use eq_dsp::engine::{BandConfig, BandDynamics};
use eq_dsp::runtime::band::Placement;
use processor::{Format, Rig};
use time::{Block, SampleRate};

const RATE: SampleRate = SampleRate::constant(48_000);
const BLOCK: u32 = 512;
const LEN: usize = 8192;
const GENERATOR_RATE: f32 = 48_000.0;

/// eq-dsp's `tests/golden.rs` `band`, as is.
const fn band(shape: u32, gain_db: f64, slope: f64) -> BandConfig {
    BandConfig {
        used: true,
        enabled: true,
        freq_hz: 1000.0,
        gain_db,
        q: 1.2,
        shape,
        slope,
        placement: Placement::Stereo,
        stream: 0,
    }
}

/// A stage playing its parametric engine, set up by `setup` as the
/// reference's `prepared()` engine is.
fn stage(setup: impl FnOnce(&mut eq_dsp::host::CanonicalEq)) -> Stage {
    let mut stage = Stage::new(RATE, BLOCK);
    setup(&mut stage.parametric);
    stage
}

/// `left` and `right` through the engine's processor; interleaved, as the
/// reference is.
fn through_the_engine(stage: Stage, left: &[f64], right: &[f64]) -> Vec<f64> {
    let (_, mut eq) = Eq::with_stage(stage, BLOCK);
    let format = Format {
        max_frames: BLOCK,
        channels: 2,
        events: 8,
    };
    let mut rig = Rig::new(&eq, &format);
    let mut out = Vec::with_capacity(LEN * 2);
    let mut block = Block::new(0, BLOCK, RATE);
    for (l, r) in left.chunks(BLOCK as usize).zip(right.chunks(BLOCK as usize)) {
        let frames = l.len() as u32;
        block = Block::new(block.start, frames, block.rate);
        rig.clear_inputs(frames);
        let sound = rig.input::<Audio>(0).unwrap();
        for k in 0..l.len() {
            sound.channel_mut(0)[k] = l[k] as f32;
            sound.channel_mut(1)[k] = r[k] as f32;
        }
        rig.run(&mut eq, &block);
        let played = rig.output::<Audio>(0).unwrap();
        for k in 0..l.len() {
            out.push(f64::from(played.channel(0)[k]));
            out.push(f64::from(played.channel(1)[k]));
        }
        block = Block::new(block.end(), BLOCK, block.rate);
    }
    out
}

fn golden() -> Golden {
    Golden::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../eq-dsp"))
}

fn check(golden: &Golden, name: &str, out: &[f64]) {
    if let Err(mismatch) = golden.check(name, out) {
        panic!("{name}: {mismatch}");
    }
}

fn impulse_pair() -> (Vec<f64>, Vec<f64>) {
    let left = signal::widen(&signal::impulse(LEN));
    let mut right = vec![0.0; LEN];
    right[1] = 1.0;
    (left, right)
}

#[test]
fn every_shapes_impulse_response_holds_through_the_engine() {
    let golden = golden();
    let (left, right) = impulse_pair();
    for (name, shape) in [
        ("bell", 0),
        ("low_shelf", 1),
        ("high_shelf", 2),
        ("low_cut", 3),
        ("high_cut", 4),
        ("notch", 5),
        ("band_pass", 6),
        ("tilt_shelf", 7),
        ("flat_tilt", 8),
        ("all_pass", 9),
        ("band_shelf", 10),
    ] {
        let out = through_the_engine(stage(|eq| eq.set_band(0, band(shape, 6.0, 2.0))), &left, &right);
        check(&golden, &format!("impulse_{name}"), &out);
    }
}

#[test]
fn the_slope_ladder_holds_through_the_engine() {
    let golden = golden();
    let (left, right) = impulse_pair();
    for slope in [1.0_f64, 2.5, 4.0, 7.5, 12.0, 15.25] {
        let out = through_the_engine(stage(|eq| eq.set_band(0, band(3, 0.0, slope))), &left, &right);
        check(&golden, &format!("slope_{:.0}", (slope * 100.0).round()), &out);
    }
}

#[test]
fn every_placement_holds_through_the_engine() {
    let golden = golden();
    let left = signal::widen(&signal::log_sweep(LEN, 30.0, 16_000.0, GENERATOR_RATE));
    let right = signal::widen(&signal::noise(LEN, 0x00EA_5E11));
    for (name, placement) in [
        ("stereo", Placement::Stereo),
        ("left", Placement::Left),
        ("right", Placement::Right),
        ("mid", Placement::Mid),
        ("side", Placement::Side),
    ] {
        let out = through_the_engine(
            stage(|eq| {
                let mut cfg = band(0, 9.0, 2.0);
                cfg.placement = placement;
                eq.set_band(0, cfg);
            }),
            &left,
            &right,
        );
        check(&golden, &format!("placement_{name}"), &out);
    }
}

#[test]
fn eight_bands_hold_through_the_engine() {
    let left = signal::widen(&signal::log_sweep(LEN, 20.0, 20_000.0, GENERATOR_RATE));
    let right = signal::widen(&signal::transients(LEN, GENERATOR_RATE));
    let out = through_the_engine(
        stage(|eq| {
            for (i, (freq, gain, shape)) in [
                (60.0, -4.0, 3_u32),
                (120.0, 3.5, 1),
                (400.0, -6.0, 0),
                (900.0, 2.0, 0),
                (2_000.0, -3.0, 5),
                (4_500.0, 5.0, 0),
                (9_000.0, -2.5, 2),
                (14_000.0, 4.0, 4),
            ]
            .into_iter()
            .enumerate()
            {
                let mut cfg = band(shape, gain, 2.0);
                cfg.freq_hz = freq;
                eq.set_band(i, cfg);
            }
        }),
        &left,
        &right,
    );
    check(&golden(), "multiband_eight", &out);
}

#[test]
fn the_dynamic_bands_hold_through_the_engine() {
    let golden = golden();
    let left = signal::widen(&signal::transients(LEN, GENERATOR_RATE));
    let right = signal::widen(&signal::sine(LEN, 220.0, GENERATOR_RATE));
    for (name, range_db, spectral) in [("compress", -9.0_f64, false), ("expand", 6.0, false), ("spectral", -9.0, true)] {
        let out = through_the_engine(
            stage(|eq| {
                eq.set_band(0, band(0, 0.0, 2.0));
                eq.set_band_dynamics(
                    0,
                    BandDynamics {
                        range_db,
                        threshold_db: -24.0,
                        attack_pct: if spectral { 50.0 } else { 20.0 },
                        release_pct: if spectral { 50.0 } else { 40.0 },
                        spectral,
                        ..BandDynamics::default()
                    },
                );
            }),
            &left,
            &right,
        );
        check(&golden, &format!("dynamics_{name}"), &out);
    }
}
