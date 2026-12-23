//! Velvet's convolution is the sum of its taps.
//!
//! It was summed tap by tap (#182: 86 % of a core); what it plays now is
//! held to that sum here, from the first sample to past the last tap, and
//! after its parameters have moved.

use dsp_core::golden::assert_no_alloc;
use dsp_core::golden::signal::{noise, widen};

use crate::algorithm::{AlgorithmParams, ReverbAlgorithm};
use crate::algorithms::velvet::Velvet;
use crate::primitives::lcg_random::LcgRandom;
use crate::primitives::one_pole::{Hp1, Lp1};

/// The taps (samples back, signed gain) as they were laid down when they
/// were summed: `length_s` and `diffusion` as [`Velvet`] works them out.
fn taps(rate: f64, p: &AlgorithmParams, seed: u64) -> Vec<(usize, f64)> {
    let length_s = p.size.mul_add(0.5, p.decay * 0.5).mul_add(5.0 - 0.2, 0.2);
    let length = (length_s * rate) as usize;
    let spacing = (48_000.0 / (2000.0 * p.diffusion.mul_add(1.5, 0.5))).max(1.0);
    let whole = spacing as usize;
    let mut rng = LcgRandom::new(seed);
    let mut taps = Vec::new();
    for k in 0..length / whole {
        let jitter = rng.next_float() * (whole as f64 - 1.0);
        let at = (k as f64).mul_add(spacing, jitter) as usize;
        if at >= length {
            break;
        }
        let sign = if rng.next_float() < 0.5 { -1.0 } else { 1.0 };
        taps.push((at, sign * 10f64.powf(-3.0 * at as f64 / length as f64)));
    }
    taps
}

/// One side, `input` heard whole by the summed taps of `p`.
fn summed(rate: f64, p: &AlgorithmParams, seed: u64, input: &[f64]) -> Vec<f64> {
    let (mut hp, mut lp) = (Hp1::new(), Lp1::new());
    hp.set_freq(p.extra_a.mul_add(480.0, 20.0), rate);
    lp.set_freq((1.0 - p.damping).mul_add(14_000.0, 1500.0), rate);
    let input: Vec<f64> = input.iter().map(|x| hp.tick(*x)).collect();
    // The silence after it adds nothing, thousands of taps over.
    let sounding = input.iter().rposition(|x| *x != 0.0).map_or(0, |last| last + 1);
    let mut out = vec![0.0; input.len()];
    for (at, gain) in taps(rate, p, seed) {
        for (y, x) in out.iter_mut().skip(at).zip(&input[..sounding]) {
            *y += gain * x;
        }
    }
    out.iter().map(|y| lp.tick(*y)).collect()
}

fn params(size: f64, decay: f64, diffusion: f64) -> AlgorithmParams {
    AlgorithmParams {
        size,
        decay,
        diffusion,
        ..AlgorithmParams::default()
    }
}

/// `seconds` of silence with a burst of noise ahead of it.
fn burst(rate: f64, frames: usize, seconds: f64, seed: u64) -> Vec<f64> {
    let mut x = widen(&noise(frames, seed));
    x.resize((seconds * rate) as usize, 0.0);
    x
}

/// The largest difference between them, dB below the largest of `want`.
fn difference_db(want: &[f64], got: &[f64]) -> f64 {
    assert_eq!(want.len(), got.len());
    // A NaN would pass for no difference below.
    assert!(got.iter().all(|x| x.is_finite()), "a sample that isn't finite");
    let peak = want.iter().fold(0.0_f64, |m, x| m.max(x.abs()));
    let worst = want.iter().zip(got).fold(0.0_f64, |m, (a, b)| m.max((a - b).abs()));
    assert!(peak > 0.1, "silent");
    20.0 * (worst.max(1e-300) / peak).log10()
}

#[test]
fn it_plays_the_sum_of_its_taps_to_within_rounding() {
    for rate in [44_100.0, 48_000.0, 96_000.0] {
        for (size, decay, diffusion) in [(0.0, 0.0, 0.0), (0.5, 0.5, 0.7), (0.2, 0.9, 0.35), (1.0, 1.0, 1.0)] {
            let p = params(size, decay, diffusion);
            let seconds = p.size.mul_add(2.4, p.decay * 2.4) + 0.5;
            let (left, right) = (burst(rate, 3000, seconds, 5), burst(rate, 3000, seconds, 6));
            let mut velvet = Velvet::new(rate);
            velvet.set_params(&p);
            velvet.reset();
            let (got_l, got_r): (Vec<f64>, Vec<f64>) = left.iter().zip(&right).map(|(l, r)| velvet.tick(*l, *r)).unzip();
            for (side, seed, input, got) in [("left", 0x00C0_FFEE, &left, &got_l), ("right", 0x0BAD_BEEF, &right, &got_r)] {
                let off = difference_db(&summed(rate, &p, seed, input), got);
                assert!(off < -240.0, "{side} at {rate} Hz, {size} {decay} {diffusion}: {off:.0} dB");
            }
        }
    }
}

/// A knob turned while it plays: within a tenth of a second it is the new
/// noise over everything heard, before the turn too.
#[test]
fn a_moved_parameter_is_all_there_within_a_tenth_of_a_second() {
    const RATE: f64 = 48_000.0;
    let turned = RATE as usize;
    let settled = turned + (0.1 * RATE) as usize;
    for (from, to) in [
        ((0.2, 0.2, 0.7), (1.0, 0.9, 0.7)),
        ((0.9, 0.9, 0.7), (0.3, 0.2, 0.2)),
        ((0.5, 0.5, 0.0), (0.5, 0.5, 1.0)),
    ] {
        let (before, after) = (params(from.0, from.1, from.2), params(to.0, to.1, to.2));
        let input = burst(RATE, 2 * turned, 3.0, 7);
        let mut velvet = Velvet::new(RATE);
        velvet.set_params(&before);
        let mut got = Vec::with_capacity(input.len());
        for (n, x) in input.iter().enumerate() {
            if n + 1000 == turned {
                // Turned again before the first turn was taken in.
                velvet.set_params(&params(0.7, 0.7, 0.5));
            }
            if n == turned {
                velvet.set_params(&after);
            }
            got.push(velvet.tick(*x, 0.0).0);
        }
        let want = summed(RATE, &after, 0x00C0_FFEE, &input);
        let off = difference_db(&want[settled..], &got[settled..]);
        assert!(off < -240.0, "{from:?} to {to:?}: {off:.0} dB");
    }
}

/// Turned twice and played: nothing was heard before the hit, so it gets
/// the new noise alone, wherever in a block it falls and however far the
/// first turn had been taken in.
#[test]
fn a_hit_after_silence_hears_only_the_newest_setting() {
    const RATE: f64 = 48_000.0;
    let (first, second) = (params(1.0, 1.0, 0.0), params(1.0, 1.0, 1.0));
    let mut hit = vec![0.0; (6.0 * RATE) as usize];
    hit[0] = 1.0;
    let want = summed(RATE, &second, 0x00C0_FFEE, &hit);
    for silence in [1, 32, 100, 511, 512, 1500, 3000] {
        let mut velvet = Velvet::new(RATE);
        velvet.set_params(&first);
        for _ in 0..silence {
            velvet.tick(0.0, 0.0);
        }
        velvet.set_params(&second);
        let got: Vec<f64> = hit.iter().map(|x| velvet.tick(*x, 0.0).0).collect();
        let off = difference_db(&want, &got);
        assert!(off < -240.0, "{silence} samples between the turns: {off:.0} dB");
    }
}

#[test]
fn turning_its_knobs_while_it_plays_allocates_nothing() {
    let input = widen(&noise(48_000, 9));
    let mut velvet = Velvet::new(48_000.0);
    velvet.set_params(&params(0.0, 0.0, 0.0));
    let heard = assert_no_alloc(|| {
        let mut heard = 0.0;
        for (k, block) in input.chunks(64).enumerate() {
            let turn = k as f64 / 750.0;
            velvet.set_params(&params(turn, turn, turn));
            for x in block {
                heard += velvet.tick(*x, -x).0.abs();
            }
        }
        heard
    });
    assert!(heard > 1.0, "silent");
}
