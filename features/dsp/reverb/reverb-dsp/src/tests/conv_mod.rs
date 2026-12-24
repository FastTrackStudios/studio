//! Convolution modulation options: motion, mod sources (wet duck,
//! predelay), and dual-IR morph. (That they change nothing at their
//! defaults is held in `algorithms::convolution`'s own tests, against the
//! sum of the impulse response's taps.)

use std::f64::consts::PI;

use crate::algorithm::{ConvolutionModParams, IrSlot, ReverbAlgorithm};
use crate::algorithms::convolution::Convolution;
use dsp_core::num;

const SR: f64 = 48000.0;

/// Deterministic probe input: impulse + two sines.
fn probe_input(i: usize) -> f64 {
    let t = num::count_to_f64(i) / SR;
    0.1f64.mul_add(
        (2.0 * PI * 1337.0 * t).sin(),
        0.25f64.mul_add((2.0 * PI * 440.0 * t).sin(), if i == 0 { 1.0 } else { 0.0 }),
    )
}

/// Render `seconds` of output for a given config mutation.
fn render(setup: impl Fn(&mut ConvolutionModParams), seconds: f64) -> (Vec<f64>, Vec<f64>) {
    let mut conv = Convolution::new(SR);
    let mut params = ConvolutionModParams::default();
    setup(&mut params);
    conv.set_conv_mod_params(&params, true);
    let n = num::f64_to_index(SR * seconds);
    let mut out_l = Vec::with_capacity(n);
    let mut out_r = Vec::with_capacity(n);
    for i in 0..n {
        let x = probe_input(i);
        let (wet_l, wet_r) = conv.tick(x, x);
        out_l.push(wet_l);
        out_r.push(wet_r);
    }
    (out_l, out_r)
}

/// Motion on: output differs from motion off, stays finite, and the
/// *difference* evolves over time (it's modulation, not a static filter).
#[test]
fn motion_moves_and_is_finite() {
    let (base_l, _) = render(|_| {}, 2.0);
    let (mov_l, mov_r) = render(
        |p| {
            p.motion_depth = 0.7;
            p.motion_rate = 1.0;
        },
        2.0,
    );

    for (i, (&l, &r)) in mov_l.iter().zip(mov_r.iter()).enumerate() {
        assert!(l.is_finite() && r.is_finite(), "NaN at {i}");
    }

    // Differs from bypass at all…
    let diff: f64 = base_l.iter().zip(mov_l.iter()).map(|(a, b)| (a - b).abs()).sum();
    assert!(diff > 1e-3, "motion should alter the wet signal: {diff}");

    // …and the alteration itself moves: compare the base→motion delta over
    // two windows a second apart against the same input phase. The input
    // sines (440/1337 Hz) repeat every 48000 samples, so identical windows
    // of a STATIC filter would produce identical deltas.
    let w = 4800;
    let d1: f64 = (24000..24000 + w).map(|i| (base_l[i] - mov_l[i]).abs()).sum();
    let d2: f64 = (72000..72000 + w).map(|i| (base_l[i] - mov_l[i]).abs()).sum();
    let ratio = (d1 - d2).abs() / d1.max(1e-12);
    assert!(ratio > 0.01, "motion delta should evolve over time (got ratio {ratio})");
}

/// Envelope ducking: wet output during a loud burst is quieter with
/// `duck_wet_depth` engaged than without.
#[test]
fn duck_reduces_wet_during_burst() {
    let run = |duck: f64| -> f64 {
        let mut conv = Convolution::new(SR);
        let params = ConvolutionModParams {
            duck_wet_depth: duck,
            ..Default::default()
        };
        conv.set_conv_mod_params(&params, true);
        // Prime the tail with an impulse, then a loud sustained burst.
        let n = num::f64_to_index(SR * 1.5);
        let mut burst_energy = 0.0;
        for i in 0..n {
            let x = if i < 100 {
                0.8
            } else if i > 24000 {
                0.9 * (2.0 * PI * 220.0 * num::count_to_f64(i) / SR).sin()
            } else {
                0.0
            };
            let (wet_l, wet_r) = conv.tick(x, x);
            if i > 30000 {
                burst_energy += wet_l.mul_add(wet_l, wet_r * wet_r);
            }
        }
        burst_energy
    };

    let no_duck = run(0.0);
    let ducked = run(1.0);
    assert!(
        ducked < no_duck * 0.7,
        "ducking should reduce wet during input: ducked={ducked}, free={no_duck}"
    );
}

/// Base predelay shifts the convolution's arrival time.
#[test]
fn predelay_shifts_arrival() {
    let arrival = |pd_ms: f64| -> usize {
        let mut c = Convolution::new(SR);
        // Distinct, known IR so arrival is unambiguous.
        let ir: Vec<f64> = (0..256).map(|i| if i == 0 { 1.0 } else { 0.0 }).collect();
        c.load_ir_stereo(&ir, &ir);
        let p = ConvolutionModParams {
            predelay_ms: pd_ms,
            ..Default::default()
        };
        c.set_conv_mod_params(&p, true);
        for i in 0..48000 {
            let x = if i == 0 { 1.0 } else { 0.0 };
            let (l, _) = c.tick(x, x);
            if l.abs() > 1e-3 {
                return i;
            }
        }
        usize::MAX
    };

    let base = arrival(0.0);
    let delayed = arrival(50.0);
    let shift = i64::try_from(delayed).unwrap_or(i64::MAX) - i64::try_from(base).unwrap_or(i64::MAX);
    let expect = num::trunc_to_i64(0.050 * SR);
    assert!(
        (shift - expect).abs() < 256,
        "50 ms predelay should shift arrival ~{expect} samples, got {shift} (base {base}, delayed {delayed})"
    );
}

/// LFO on predelay: modulated read produces pitch wobble — outputs at
/// identical input phases differ, and everything stays finite.
#[test]
fn predelay_modulation_wobbles() {
    let (static_l, _) = render(|p| p.predelay_ms = 40.0, 2.0);
    let (wobble_l, _) = render(
        |p| {
            p.predelay_ms = 40.0;
            p.mod_predelay_depth = 0.8;
            p.lfo_rate = 1.0;
        },
        2.0,
    );
    let diff: f64 = static_l.iter().zip(wobble_l.iter()).skip(4800).map(|(a, b)| (a - b).abs()).sum();
    assert!(diff > 1e-2, "predelay LFO should modulate output: {diff}");
    assert!(wobble_l.iter().all(|x| x.is_finite()));
}

/// Morph at 0.5 mixes energy from both IR slots. Loads two disjoint
/// single-tap IRs (A at 0 samples, B at 4000 samples) so each slot's
/// contribution is separable in time.
#[test]
fn morph_blends_both_slots() {
    let ir_a: Vec<f64> = (0..8000).map(|i| if i == 0 { 1.0 } else { 0.0 }).collect();
    let ir_b: Vec<f64> = (0..8000).map(|i| if i == 4000 { 1.0 } else { 0.0 }).collect();

    let run = |morph: f64| -> (f64, f64) {
        let mut c = Convolution::new(SR);
        c.load_ir_stereo_slot(&ir_a, &ir_a, IrSlot::A);
        c.load_ir_stereo_slot(&ir_b, &ir_b, IrSlot::B);
        let p = ConvolutionModParams {
            morph,
            ..Default::default()
        };
        c.set_conv_mod_params(&p, true);
        let mut early = 0.0; // A's tap window (0..2000 + block latency)
        let mut late = 0.0; // B's tap window (4000..6000 + block latency)
        for i in 0..12000usize {
            let x = if i == 0 { 1.0 } else { 0.0 };
            let (l, _) = c.tick(x, x);
            if i < 3000 {
                early += l * l;
            } else if (4000..8000).contains(&i) {
                late += l * l;
            }
        }
        (early, late)
    };

    let (early_a, late_a) = run(0.0);
    assert!(early_a > 1e-6, "morph 0: A tap audible: {early_a}");
    assert!(late_a < early_a * 1e-6, "morph 0: B tap must be silent: {late_a}");

    let (early_b, late_b) = run(1.0);
    assert!(late_b > 1e-6, "morph 1: B tap audible: {late_b}");
    assert!(early_b < late_b * 1e-6, "morph 1: A tap must be silent: {early_b}");

    let (early_m, late_m) = run(0.5);
    assert!(
        early_m > 1e-7 && late_m > 1e-7,
        "morph 0.5: both slots audible: early={early_m}, late={late_m}"
    );
    // Equal-power: each side sits ~3 dB under its solo level.
    let ratio_a = early_m / early_a;
    let ratio_b = late_m / late_b;
    assert!(
        (0.3..0.7).contains(&ratio_a) && (0.3..0.7).contains(&ratio_b),
        "equal-power crossfade at 0.5: A ratio {ratio_a}, B ratio {ratio_b}"
    );
}

/// LFO-swept morph changes the mix over time and stays finite.
#[test]
fn morph_lfo_sweeps() {
    let (l1, _) = render(
        |p| {
            p.morph = 0.5;
            p.morph_lfo_depth = 0.5;
            p.lfo_rate = 0.8;
        },
        2.0,
    );
    assert!(l1.iter().all(|x| x.is_finite()));

    let (l_static, _) = render(|p| p.morph = 0.5, 2.0);
    let diff: f64 = l1.iter().zip(l_static.iter()).skip(9600).map(|(a, b)| (a - b).abs()).sum();
    assert!(diff > 1e-3, "LFO-swept morph should differ from static: {diff}");
}

/// Wet-gain LFO: amplitude of the tail breathes at the LFO rate.
#[test]
fn wet_gain_lfo_breathes() {
    let (l_mod, _) = render(
        |p| {
            p.mod_wet_depth = 1.0;
            p.lfo_rate = 2.0;
        },
        2.0,
    );
    let (l_base, _) = render(|_| {}, 2.0);

    // Per-window RMS ratio mod/base should swing around 1 (±6 dB peak).
    let w = 2400; // 50 ms
    let mut ratios = Vec::new();
    for k in (9600..l_mod.len() - w).step_by(w) {
        let rm: f64 = l_mod[k..k + w].iter().map(|x| x * x).sum::<f64>().sqrt();
        let rb: f64 = l_base[k..k + w].iter().map(|x| x * x).sum::<f64>().sqrt();
        if rb > 1e-9 {
            ratios.push(rm / rb);
        }
    }
    let max = ratios.iter().copied().fold(0.0, f64::max);
    let min = ratios.iter().copied().fold(f64::MAX, f64::min);
    assert!(
        max > 1.2 && min < 0.85,
        "wet gain should breathe with the LFO: min={min}, max={max}"
    );
}

/// Damping LFO darkens/brightens the tail over time.
#[test]
fn damp_modulation_is_active_and_finite() {
    let (l_mod, _) = render(
        |p| {
            p.mod_damp_depth = 1.0;
            p.lfo_rate = 1.0;
        },
        2.0,
    );
    assert!(l_mod.iter().all(|x| x.is_finite()));
    let (l_base, _) = render(|_| {}, 2.0);
    let diff: f64 = l_mod.iter().zip(l_base.iter()).skip(4800).map(|(a, b)| (a - b).abs()).sum();
    assert!(diff > 1e-2, "damping LFO should alter the wet: {diff}");
}
