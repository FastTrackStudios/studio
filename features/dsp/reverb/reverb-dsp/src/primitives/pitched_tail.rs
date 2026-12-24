//! How long a tank rings when pitch-shifted copies of its output go back
//! into it: each octave rings on with what the octave below it still sends
//! up, so it outlasts its own loop.
//!
//! The energy in each of a panel's log-spaced bins is followed through
//! time: it falls at the tank's own rate there, and rises by what the
//! voices bring from the bin their shift comes from.

use dsp_core::num;

use crate::spectra::{BINS, RANGE_HZ, bin_hz};

/// The tank at a frequency: how long it rings alone (s) and its loop's gain
/// a trip.
#[derive(Clone, Copy)]
pub struct Tank {
    pub t60: f64,
    pub gain: f64,
}

/// A voice fed back into the tank: its pitch as a speed (2 = an octave
/// up) and the power it returns per unit of the tank's output at the
/// frequency it lands on.
pub struct Voice<P: Fn(f64) -> f64> {
    pub speed: f64,
    pub power: P,
    /// From leaving the tank to being heard from it again, s: the shifter,
    /// the diffusion and the tank's first trip.
    pub delay: f64,
}

/// Each bin's decay time with `voices` feeding the tank back, s. Allocates:
/// for the control side.
#[must_use]
pub fn t60s<P: Fn(f64) -> f64>(tank: impl Fn(f64) -> Tank, voices: &[Voice<P>]) -> [f64; BINS] {
    /// Steps the longest tail is followed in, and how much longer than the
    /// tank's own it is followed for.
    const STEPS: usize = 600;
    const LONGER: f64 = 3.0;
    let alone: [Tank; BINS] = core::array::from_fn(|k| tank(bin_hz(k)));
    let longest = alone.iter().fold(0.0_f64, |t, a| t.max(a.t60));
    if !longest.is_finite() || longest <= 0.0 || voices.is_empty() {
        return alone.map(|a| a.t60);
    }
    let dt = longest * LONGER / num::count_to_f64(STEPS);
    let octaves_a_bin = (RANGE_HZ.1 / RANGE_HZ.0).log2() / num::count_to_f64(BINS - 1);
    // Per bin: what a step leaves, and what a step brings of each voice.
    let left = alone.map(|a| (-13.815_510_557_964_274 * dt / a.t60.max(1e-3)).exp());
    let returned = alone.map(|a| 1.0 / a.gain.mul_add(-a.gain, 1.0).max(1e-4));
    let shifts: Vec<(f64, [f64; BINS], usize)> = voices
        .iter()
        .map(|voice| {
            let mut power = [0.0; BINS];
            for (k, p) in power.iter_mut().enumerate() {
                *p = (voice.power)(bin_hz(k));
            }
            (
                voice.speed.max(1e-3).log2() / octaves_a_bin,
                power,
                num::f64_to_index((voice.delay / dt).max(0.0)),
            )
        })
        .collect();
    // An impulse: the same energy in every Hz.
    let mut now = [0.0_f64; BINS];
    for (k, (e, a)) in now.iter_mut().zip(&alone).enumerate() {
        *e = bin_hz(k) / a.t60.max(1e-3) * returned.get(k).copied().unwrap_or(0.0);
    }
    let mut history = vec![now];
    for _ in 0..STEPS {
        let mut next = [0.0_f64; BINS];
        for (k, (((e, was), keep), gain)) in next.iter_mut().zip(&now).zip(&left).zip(&returned).enumerate() {
            let brought: f64 = shifts
                .iter()
                .map(|(shift, power, late)| {
                    let then = history.len().checked_sub(late.saturating_add(1)).and_then(|at| history.get(at));
                    power.get(k).copied().unwrap_or(0.0) * then.map_or(0.0, |bins| between(bins, num::count_to_f64(k) - shift))
                })
                .sum();
            *e = was.mul_add(*keep, brought * gain * (1.0 - keep));
        }
        now = next;
        history.push(now);
    }
    core::array::from_fn(|k| {
        let mut energy: Vec<f64> = history.iter().map(|h| h.get(k).copied().unwrap_or(0.0)).collect();
        fall(&mut energy, dt)
    })
}

/// `bins` at a place between two of them; nothing outside the band.
fn between(bins: &[f64; BINS], at: f64) -> f64 {
    if at < 0.0 {
        return 0.0;
    }
    let below = num::f64_to_index(at);
    let (Some(a), Some(b)) = (bins.get(below), bins.get(below.saturating_add(1).min(BINS - 1))) else {
        return 0.0;
    };
    (b - a).mul_add(at - num::count_to_f64(below), *a)
}

/// Twice the time the energy still to come takes from −5 to −35 dB.
fn fall(energy: &mut [f64], dt: f64) -> f64 {
    let mut total = 0.0;
    for e in energy.iter_mut().rev() {
        total += *e;
        *e = total;
    }
    let reaches = |db: f64| -> f64 {
        let goal = total * 10.0_f64.powf(-db / 10.0);
        energy
            .windows(2)
            .enumerate()
            .find_map(|(k, w)| match w {
                [a, b] if *b <= goal && *b > 0.0 => {
                    Some(num::count_to_f64(k) + ((a / goal).ln() / (a / b).ln().max(1e-12)).clamp(0.0, 1.0))
                }
                _ => None,
            })
            .unwrap_or(num::count_to_f64(energy.len()))
    };
    2.0 * (reaches(35.0) - reaches(5.0)) * dt
}
