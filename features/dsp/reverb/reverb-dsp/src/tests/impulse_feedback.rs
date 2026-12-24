//! The Impulse engine's Feedback fades at every setting (#1699): whatever
//! the impulse response, however it is shaped, and through everything that
//! mixes two of them.

use std::f64::consts::PI;
use std::sync::Arc;

use dsp_core::golden::measure_alloc;
use dsp_core::golden::signal::{noise, widen};
use dsp_core::num;

use crate::algorithm::{ConvolutionModParams, ImpulseDirection, ImpulseParams, ImpulseTail, IrSlot, ReverbAlgorithm};
use crate::algorithms::convolution::Convolution;
use crate::ir::prepared::PreparedIrPair;

const SR: f64 = 48_000.0;
/// −60 dB.
const FADED: f64 = 1e-3;

fn samples(seconds: f64) -> usize {
    num::f64_to_index(SR * seconds)
}

/// `make` of each sample's time, falling 60 dB over `seconds`.
fn decaying(seconds: f64, make: impl Fn(usize) -> f64) -> Vec<f64> {
    let len = samples(seconds);
    (0..len)
        .map(|n| make(n) * 10f64.powf(-3.0 * num::count_to_f64(n) / num::count_to_f64(len)))
        .collect()
}

fn noise_ir() -> Vec<f64> {
    let noise = widen(&noise(samples(0.15), 11));
    decaying(0.15, |n| noise[n])
}

/// One frequency, turned up far more than the rest: the worst for a loop.
fn resonant_ir() -> Vec<f64> {
    decaying(0.15, |n| (2.0 * PI * 440.0 * num::count_to_f64(n) / SR).sin())
}

/// An engine playing `ir` with `impulse`'s shape and feedback.
fn engine(ir: &[f64], impulse: &ImpulseParams, mods: &ConvolutionModParams) -> Convolution {
    let mut conv = Convolution::new(SR);
    conv.load_ir_stereo(ir, ir);
    conv.set_mod_params(mods, true);
    conv.set_impulse(impulse, true);
    if !impulse.shape_is_identity() {
        conv.reprepare_now();
    }
    conv
}

fn with_feedback(feedback: f64) -> ImpulseParams {
    ImpulseParams {
        feedback,
        ..Default::default()
    }
}

/// The louder side of each sample, a hit on both sides at the start.
fn hit(conv: &mut Convolution, seconds: f64) -> Vec<f64> {
    (0..samples(seconds))
        .map(|n| {
            let x = f64::from(u8::from(n == 0));
            let (left, right) = conv.tick(x, x);
            assert!(left.is_finite() && right.is_finite(), "not finite at {n}");
            left.abs().max(right.abs())
        })
        .collect()
}

fn highest(heard: &[f64]) -> f64 {
    heard.iter().copied().fold(0.0, f64::max)
}

/// When `heard` is last above −60 dB of its highest, s; `None` when it still
/// is in the last tenth.
fn fades_in(heard: &[f64]) -> Option<f64> {
    let floor = highest(heard) * FADED;
    assert!(floor > 0.0, "silent");
    let last = heard.iter().rposition(|y| *y > floor)?;
    (last < heard.len() / 10 * 9).then(|| num::count_to_f64(last) / SR)
}

#[test]
fn the_tail_is_longer_with_every_step_of_feedback_and_always_ends() {
    for (name, ir) in [("noise", noise_ir()), ("resonant", resonant_ir())] {
        for predelay_ms in [0.0, 80.0] {
            let mods = ConvolutionModParams {
                predelay_ms,
                ..Default::default()
            };
            let times: Vec<f64> = [0.0, 0.3, 0.5, 0.9, 1.0]
                .into_iter()
                .map(|feedback| {
                    let heard = hit(&mut engine(&ir, &with_feedback(feedback), &mods), 10.0);
                    fades_in(&heard).unwrap_or_else(|| panic!("{name}, {predelay_ms} ms, {feedback}: still heard after 9 s"))
                })
                .collect();
            println!("{name}, pre-delay {predelay_ms} ms: -60 dB at 0/30/50/90/100 % after {times:.3?} s");
            assert!(
                times.windows(2).all(|pair| pair[1] > pair[0]),
                "{name}, {predelay_ms} ms: {times:?}"
            );
        }
    }
}

#[test]
fn it_fades_however_the_impulse_response_is_shaped() {
    let full = with_feedback(1.0);
    let shapes = [
        (
            "reversed",
            ImpulseParams {
                direction: ImpulseDirection::Reverse,
                ..full
            },
        ),
        ("stretched to half", ImpulseParams { stretch: 0.5, ..full }),
        ("stretched to double", ImpulseParams { stretch: 2.0, ..full }),
        (
            "cut short",
            ImpulseParams {
                decay: 0.05,
                tail: ImpulseTail::Gate,
                ..full
            },
        ),
        (
            "decay equalised up",
            ImpulseParams {
                decay_lo_db: 12.0,
                decay_hi_db: 12.0,
                ..full
            },
        ),
    ];
    for (name, impulse) in shapes {
        for ir in [noise_ir(), resonant_ir()] {
            let heard = hit(&mut engine(&ir, &impulse, &ConvolutionModParams::default()), 14.0);
            let faded = fades_in(&heard);
            println!("{name}: {faded:?}");
            assert!(faded.is_some(), "{name}: still heard after 12.6 s");
        }
    }
}

/// Four equal legs: both sides come round on both, twice what one leg gives.
#[test]
fn it_fades_in_true_stereo() {
    let ir = resonant_ir();
    let mut conv = Convolution::new(SR);
    assert!(conv.load_ir_true_stereo(&ir, &ir, &ir, &ir));
    conv.set_impulse(&with_feedback(1.0), true);
    let faded = fades_in(&hit(&mut conv, 10.0));
    println!("true stereo: {faded:?}");
    assert!(faded.is_some());
}

/// The same IR in both slots: half way, the equal-power mix is 3 dB up.
#[test]
fn it_fades_between_two_equal_slots() {
    let ir = resonant_ir();
    let mut conv = Convolution::new(SR);
    conv.load_ir_stereo_slot(&ir, &ir, IrSlot::A);
    conv.load_ir_stereo_slot(&ir, &ir, IrSlot::B);
    let mods = ConvolutionModParams {
        morph: 0.5,
        ..Default::default()
    };
    conv.set_mod_params(&mods, true);
    conv.set_impulse(&with_feedback(1.0), true);
    let faded = fades_in(&hit(&mut conv, 10.0));
    println!("morph: {faded:?}");
    assert!(faded.is_some());
}

/// A knob swept for seconds: a crossfade is always under way, between two
/// IRs that add up.
#[test]
fn it_fades_through_reshape_crossfades() {
    let ir = resonant_ir();
    let quieter: Vec<f64> = ir.iter().map(|tap| tap * 0.5).collect();
    let mut conv = engine(&ir, &with_feedback(1.0), &ConvolutionModParams::default());
    let pairs = [&ir, &quieter].map(|ir| PreparedIrPair {
        reshape: true,
        raw: Some((Arc::new(ir.clone()), Arc::new(ir.clone()))),
        ..PreparedIrPair::build(ir, ir)
    });
    let every = samples(0.06);
    let mut heard = Vec::with_capacity(samples(10.0));
    for n in 0..samples(10.0) {
        if n % every == every - 1 {
            assert!(conv.swap_reshaped_ir(pairs[n / every % 2].clone(), IrSlot::A));
        }
        let x = f64::from(u8::from(n == 0));
        let (left, right) = conv.tick(x, x);
        heard.push(left.abs().max(right.abs()));
    }
    let faded = fades_in(&heard);
    println!("reshaping: {faded:?}");
    assert!(faded.is_some());
}

/// The IR it plays before anyone loads one, whose peak isn't measured.
#[test]
fn it_fades_on_the_synthetic_impulse_response() {
    let mut conv = Convolution::new(SR);
    conv.set_impulse(&with_feedback(1.0), true);
    let faded = fades_in(&hit(&mut conv, 10.0));
    println!("synthetic: {faded:?}");
    assert!(faded.is_some());
}

/// The morph and the pre-delay swung as far as they go: bounded while it
/// plays, and gone once the input stops.
#[test]
fn it_fades_with_the_loop_modulated_at_full_depth() {
    for lfo_rate in [0.5, 5.0] {
        let mods = ConvolutionModParams {
            lfo_rate,
            predelay_ms: 80.0,
            mod_predelay_depth: 1.0,
            morph: 0.5,
            morph_lfo_depth: 1.0,
            ..Default::default()
        };
        let mut conv = Convolution::new(SR);
        conv.load_ir_stereo_slot(&noise_ir(), &resonant_ir(), IrSlot::A);
        conv.load_ir_stereo_slot(&resonant_ir(), &noise_ir(), IrSlot::B);
        conv.set_mod_params(&mods, true);
        conv.set_impulse(&with_feedback(1.0), true);
        let input = widen(&noise(samples(1.0), 13));
        let heard: Vec<f64> = (0..samples(15.0))
            .map(|n| {
                let x = input.get(n).copied().unwrap_or(0.0);
                let (left, right) = conv.tick(x, x);
                assert!(left.is_finite() && right.is_finite(), "{lfo_rate} Hz: not finite at {n}");
                left.abs().max(right.abs())
            })
            .collect();
        let faded = fades_in(&heard);
        println!("modulated at {lfo_rate} Hz: highest {}, {faded:?}", highest(&heard));
        assert!(faded.is_some(), "{lfo_rate} Hz: still heard 12.5 s after the input stopped");
    }
}

#[test]
fn feedback_allocates_nothing_while_it_plays() {
    let ir = noise_ir();
    let mods = ConvolutionModParams {
        predelay_ms: 80.0,
        morph: 0.5,
        ..Default::default()
    };
    let mut conv = engine(&ir, &with_feedback(1.0), &mods);
    let _ = hit(&mut conv, 0.1);
    let (sum, report) = measure_alloc(|| (0..samples(0.2)).map(|_| conv.tick(0.1, -0.1).0.abs()).sum::<f64>());
    assert!(sum > 0.0, "silent");
    assert_eq!(report.allocations, 0, "{report:?}");
}
