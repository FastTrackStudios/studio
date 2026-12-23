//! Velvet-Noise reverb (Nepenthe-class).
//!
//! Late reverberation modeled as a sparse FIR whose taps are randomly
//! positioned ±1 impulses with an exponential decay envelope. Smooth,
//! diffuse, transparent.
//!
//! References:
//! - Karjalainen & Järveläinen, "Reverberation Modeling Using Velvet
//!   Noise" (AES 30th Conference, 2007).
//! - Välimäki, Holm-Rasmussen, Alary, Lehtonen, "Late reverberation
//!   synthesis using filtered velvet noise" (`DAFx` 2017).
//! - Amalgamated Signals "Nepenthe" — open-source velvet reverb.
//!
//! Architecture:
//!   Input → 1-pole HP → two independent velvet FIRs (L/R) with an
//!   exponential envelope → 1-pole LP → Output.
//!
//! The noise is thousands of taps long and its spacing is a dozen samples
//! or so: summing it tap by tap took most of a core (#182). Only the taps
//! less than a block back are summed; the rest go through
//! [`TailConvolver`], which gives the same output, at the same sample, to
//! within rounding.

use dsp_core::num;
use realfft::RealFftPlanner;

use crate::algorithm::{AlgorithmParams, ReverbAlgorithm};
use crate::primitives::lcg_random::LcgRandom;
use crate::primitives::one_pole::{Hp1, Lp1};
use crate::primitives::tail_convolver::{BLOCK, SLICE, TailConvolver};

const MAX_TAIL_SECONDS: f64 = 5.0;
/// Average impulse density per second. Above ~1500/s the result is
/// perceptually indistinguishable from Gaussian white noise reverb.
const DENSITY_HZ: f64 = 2000.0;

/// The densest the pattern gets: [`Noise::at`] scales [`DENSITY_HZ`] by
/// up to 2 (full diffusion).
const MAX_DENSITY_HZ: f64 = DENSITY_HZ * 2.0;

/// Partitions of new noise each side takes in every [`SLICE`] samples after
/// a parameter moved. The longest noise is taken in within 80 ms.
const PARTITIONS_A_SLICE: usize = 4;

/// Average spacing between impulses at `density_hz`, in samples.
fn spacing_for(density_hz: f64) -> f64 {
    (48000.0_f64 / density_hz).max(1.0)
}

/// The smallest whole spacing a [`Noise`] has.
fn min_spacing() -> usize {
    num::f64_to_index(spacing_for(MAX_DENSITY_HZ)).max(1)
}

/// What the parameters say of both sides' noise.
#[derive(Clone, Copy)]
struct Noise {
    /// Its length, which is also its fall by 60 dB, samples.
    length: usize,
    /// Average spacing between impulses, samples (Karjalainen 2007).
    spacing: f64,
}

impl Noise {
    fn at(length_s: f64, diffusion: f64, sample_rate: f64) -> Self {
        Self {
            length: num::f64_to_index(length_s * sample_rate).min(longest(sample_rate)),
            spacing: spacing_for(DENSITY_HZ * diffusion.mul_add(1.5, 0.5)),
        }
    }

    /// Partitions of [`BLOCK`] samples after the first block.
    fn partitions(self) -> usize {
        self.length.div_ceil(BLOCK).saturating_sub(1)
    }

    /// Where the impulse of grid cell `cell` falls, given its draw. Later
    /// cells fall later. `None` past the noise's end.
    fn position(self, cell: usize, jitter: f64) -> Option<usize> {
        let whole = num::f64_to_index(self.spacing).max(1);
        if cell >= self.length / whole {
            return None;
        }
        let jitter = jitter * (num::count_to_f64(whole) - 1.0);
        let at = num::f64_to_index(num::count_to_f64(cell).mul_add(self.spacing, jitter));
        (at < self.length).then_some(at)
    }

    /// Exponential envelope: gain = 10^(-3 · at / t60).
    fn envelope(self, at: usize) -> f64 {
        10f64.powf(-3.0 * num::count_to_f64(at) / num::count_to_f64(self.length).max(1.0))
    }
}

/// The longest noise there is, samples.
fn longest(sample_rate: f64) -> usize {
    num::f64_to_index(sample_rate * MAX_TAIL_SECONDS)
}

/// What the generator drew for one grid cell: where in the cell its impulse
/// falls (0..1), and its sign.
struct Draw {
    jitter: f64,
    sign: f64,
}

/// One velvet-noise FIR: the taps of the first block summed as they are,
/// the rest convolved.
struct VelvetFir {
    /// The generator's draws, a cell each, for the longest and densest
    /// noise: the same whatever the parameters, so any part of the noise
    /// can be made on its own.
    draws: Vec<Draw>,
    /// The last [`BLOCK`] samples of input.
    recent: [f64; BLOCK],
    write_idx: usize,
    /// The taps of the first block: (`delay_samples`, `signed_gain`) — gain
    /// folds tap sign and the exponential decay envelope at that position.
    near: Vec<(usize, f64)>,
    far: TailConvolver,
}

impl VelvetFir {
    fn new(sample_rate: f64, seed: u64, planner: &mut RealFftPlanner<f64>) -> Self {
        let longest = longest(sample_rate);
        let mut rng = LcgRandom::new(seed);
        let draws = (0..=longest / min_spacing())
            .map(|_| {
                let jitter = rng.next_float();
                // Sign: ±1 with equal probability.
                let sign = if rng.next_float() < 0.5 { -1.0 } else { 1.0 };
                Draw { jitter, sign }
            })
            .collect();
        Self {
            draws,
            recent: [0.0; BLOCK],
            write_idx: 0,
            near: Vec::with_capacity(BLOCK / min_spacing() + 1),
            far: TailConvolver::new(longest, planner),
        }
    }

    /// Visit the taps of the block of `noise` starting `from` samples back,
    /// as (samples into the block, signed gain).
    fn taps_of_block(draws: &[Draw], noise: Noise, from: usize, mut tap: impl FnMut(usize, f64)) {
        // The first cell that can reach the block: a cell's impulse falls
        // less than a spacing after the cell's start.
        let first = num::f64_to_index(num::count_to_f64(from) / noise.spacing).saturating_sub(1);
        for (cell, draw) in draws.iter().enumerate().skip(first) {
            let Some(at) = noise.position(cell, draw.jitter) else { break };
            let Some(into) = at.checked_sub(from) else { continue };
            if into >= BLOCK {
                break;
            }
            tap(into, draw.sign * noise.envelope(at));
        }
    }

    fn set_near(&mut self, noise: Noise) {
        let Self { draws, near, .. } = self;
        near.clear();
        Self::taps_of_block(draws, noise, 0, |at, gain| {
            // Room for the densest block was made in `new`.
            if near.len() < near.capacity() {
                near.push((at, gain));
            }
        });
    }

    fn set_far(&mut self, noise: Noise, partition: usize) {
        let mut taps = [0.0; BLOCK];
        let from = partition.saturating_add(1).saturating_mul(BLOCK);
        Self::taps_of_block(&self.draws, noise, from, |at, gain| {
            if let Some(tap) = taps.get_mut(at) {
                *tap = gain;
            }
        });
        self.far.set_partition(partition, &taps);
    }

    fn reset(&mut self) {
        self.recent.fill(0.0);
        self.write_idx = 0;
        self.far.reset();
    }

    #[inline]
    fn tick(&mut self, input: f64) -> f64 {
        const MASK: usize = BLOCK - 1;
        if let Some(cell) = self.recent.get_mut(self.write_idx & MASK) {
            *cell = input;
        }
        let mut acc = 0.0;
        for &(delay, gain) in &self.near {
            if let Some(&sample) = self.recent.get(self.write_idx.wrapping_sub(delay) & MASK) {
                acc += sample * gain;
            }
        }
        self.write_idx = self.write_idx.wrapping_add(1) & MASK;
        acc + self.far.tick(input)
    }
}

/// The partitions of the noise the parameters ask for still to be taken in,
/// in two runs: from the near end, and from where the last change's refresh
/// had got to. A partition is heard no sooner than a block after the one
/// before it, so the near run is ahead of anything played after the change,
/// however often the knob moves; and the far run goes on through a sweep
/// that never rests, so the far end is reached too.
#[derive(Clone, Copy, Default)]
struct Refresh {
    near: usize,
    near_end: usize,
    far: usize,
    far_end: usize,
    /// Samples until the next few.
    wait: usize,
}

impl Refresh {
    /// All of `partitions` to take in, beginning at the next sample.
    fn restart(&mut self, partitions: usize) {
        let reached = if self.far < self.far_end { self.far } else { self.near };
        let from = if self.is_done() || reached >= partitions { 0 } else { reached };
        *self = Self {
            near: 0,
            near_end: from,
            far: from,
            far_end: partitions,
            wait: 0,
        };
    }

    const fn is_done(&self) -> bool {
        self.near >= self.near_end && self.far >= self.far_end
    }

    /// The partition to take in as the `turn`th of a slice: the runs in
    /// turn, or the one that's left.
    fn next(&mut self, turn: usize) -> Option<usize> {
        let near = self.near < self.near_end && (turn.is_multiple_of(2) || self.far >= self.far_end);
        let (at, end) = if near {
            (&mut self.near, self.near_end)
        } else {
            (&mut self.far, self.far_end)
        };
        (*at < end).then(|| {
            let partition = *at;
            *at = at.saturating_add(1);
            partition
        })
    }
}

pub struct Velvet {
    fir_l: VelvetFir,
    fir_r: VelvetFir,
    // Spectral shaping in the wet bus.
    hp_l: Hp1,
    hp_r: Hp1,
    lp_l: Lp1,
    lp_r: Lp1,
    sample_rate: f64,
    size: f64,
    decay: f64,
    diffusion: f64,
    noise: Noise,
    refresh: Refresh,
    /// Tracks the params used to build the FIR so we only rebuild on change.
    last_built_key: u64,
}

/// The noise's shortest length at `size`, and what the full decay adds to
/// it, s.
#[must_use]
pub fn length_span(size: f64) -> (f64, f64) {
    let half = 0.5 * (MAX_TAIL_SECONDS - 0.2);
    (size.mul_add(half, 0.2), half)
}

impl Velvet {
    #[must_use]
    pub fn new(sample_rate: f64) -> Self {
        let mut planner = RealFftPlanner::new();
        let mut v = Self {
            fir_l: VelvetFir::new(sample_rate, 0x00C0_FFEE, &mut planner),
            fir_r: VelvetFir::new(sample_rate, 0x0BAD_BEEF, &mut planner),
            hp_l: Hp1::new(),
            hp_r: Hp1::new(),
            lp_l: Lp1::new(),
            lp_r: Lp1::new(),
            sample_rate,
            size: 0.5,
            decay: 0.5,
            diffusion: 0.5,
            noise: Noise { length: 0, spacing: 1.0 },
            refresh: Refresh::default(),
            last_built_key: u64::MAX,
        };
        v.hp_l.set_freq(80.0, sample_rate);
        v.hp_r.set_freq(80.0, sample_rate);
        v.lp_l.set_freq(12000.0, sample_rate);
        v.lp_r.set_freq(12000.0, sample_rate);
        v.rebuild_firs();
        while !v.refresh.is_done() {
            v.refresh_some();
        }
        v
    }

    /// The noise's length, which is also its fall by 60 dB, s.
    fn length_s(&self) -> f64 {
        self.size.mul_add(0.5, self.decay * 0.5).mul_add(MAX_TAIL_SECONDS - 0.2, 0.2)
    }

    /// Take up the noise the parameters ask for: the first block of it now,
    /// the rest over the next samples ([`Refresh`]).
    fn rebuild_firs(&mut self) {
        // Length: 0.2s..MAX_TAIL_SECONDS, scaled jointly by size & decay.
        self.noise = Noise::at(self.length_s(), self.diffusion, self.sample_rate);
        let partitions = self.noise.partitions().min(self.fir_l.far.capacity());
        for fir in [&mut self.fir_l, &mut self.fir_r] {
            fir.set_near(self.noise);
            fir.far.truncate(partitions);
        }
        self.refresh.restart(partitions);
    }

    /// Take in the next [`PARTITIONS_A_SLICE`] partitions.
    fn refresh_some(&mut self) {
        for turn in 0..PARTITIONS_A_SLICE {
            if let Some(partition) = self.refresh.next(turn) {
                self.fir_l.set_far(self.noise, partition);
                self.fir_r.set_far(self.noise, partition);
            }
        }
    }
}

impl ReverbAlgorithm for Velvet {
    fn reset(&mut self) {
        self.fir_l.reset();
        self.fir_r.reset();
        self.hp_l.reset();
        self.hp_r.reset();
        self.lp_l.reset();
        self.lp_r.reset();
    }

    fn set_sample_rate(&mut self, sample_rate: f64) {
        self.sample_rate = sample_rate;
        *self = Self::new(sample_rate);
    }

    fn tail_t60(&self, _hz: f64) -> Option<f64> {
        // The noise's envelope, the same at every frequency.
        Some(self.length_s())
    }

    fn set_params(&mut self, params: &AlgorithmParams) {
        self.size = params.size;
        self.decay = params.decay;
        self.diffusion = params.diffusion.clamp(0.0, 1.0);

        // Build IR only when one of the size/decay/diffusion buckets changes
        // — rebuilding every set_params would be costly on the audio thread.
        let key = num::f64_to_u64(params.size * 100.0) << 32
            | num::f64_to_u64(params.decay * 100.0) << 16
            | num::f64_to_u64(params.diffusion * 100.0);
        if key != self.last_built_key {
            self.rebuild_firs();
            self.last_built_key = key;
        }

        let lp_hz = (1.0 - params.damping).mul_add(14000.0, 1500.0);
        self.lp_l.set_freq(lp_hz, self.sample_rate);
        self.lp_r.set_freq(lp_hz, self.sample_rate);

        let hp_hz = params.extra_a.mul_add(480.0, 20.0); // extra_a = low-cut sweep
        self.hp_l.set_freq(hp_hz, self.sample_rate);
        self.hp_r.set_freq(hp_hz, self.sample_rate);
    }

    #[inline]
    fn tick(&mut self, left: f64, right: f64) -> (f64, f64) {
        if !self.refresh.is_done() {
            if self.refresh.wait == 0 {
                self.refresh_some();
                self.refresh.wait = SLICE;
            }
            self.refresh.wait = self.refresh.wait.saturating_sub(1);
        }
        let l = self.hp_l.tick(left);
        let r = self.hp_r.tick(right);
        let wet_l = self.fir_l.tick(l);
        let wet_r = self.fir_r.tick(r);
        (self.lp_l.tick(wet_l), self.lp_r.tick(wet_r))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The partitions a slice takes in.
    fn slice(refresh: &mut Refresh) -> Vec<usize> {
        (0..PARTITIONS_A_SLICE).filter_map(|turn| refresh.next(turn)).collect()
    }

    #[test]
    fn a_change_takes_every_partition_in_once_whenever_it_comes() {
        for before in [0, 1, 7, 24, 40] {
            let mut refresh = Refresh::default();
            refresh.restart(100);
            for _ in 0..before {
                slice(&mut refresh);
            }
            refresh.restart(90);
            let mut taken: Vec<usize> = Vec::new();
            while !refresh.is_done() {
                taken.extend(slice(&mut refresh));
                // The near end first, two at least in each slice.
                let slices = taken.len().div_ceil(PARTITIONS_A_SLICE);
                assert!((0..(2 * slices).min(90)).all(|near| taken.contains(&near)), "{before}: {taken:?}");
            }
            taken.sort_unstable();
            assert!(taken.iter().copied().eq(0..90), "{before}: {taken:?}");
        }
    }

    #[test]
    fn a_knob_that_never_rests_still_reaches_the_far_end() {
        let mut refresh = Refresh::default();
        let mut taken = Vec::new();
        // Moved at every other slice, five times round the noise.
        for _ in 0..125 {
            refresh.restart(100);
            taken.extend(slice(&mut refresh));
            taken.extend(slice(&mut refresh));
        }
        for partition in 0..100 {
            let times = taken.iter().filter(|taken| **taken == partition).count();
            assert!(times >= 4, "partition {partition} taken in {times} times");
        }
    }
}
