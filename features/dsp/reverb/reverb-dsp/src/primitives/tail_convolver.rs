//! The part of a long FIR that lies a block or more back, by partitioned
//! FFT convolution, on time and at an even cost.
//!
//! A partition of [`BLOCK`] taps starting `BLOCK · k` samples back needs no
//! input newer than `k` blocks, so a block of its output can be worked out
//! before it is due: the convolution adds no latency as long as the taps
//! nearer than [`BLOCK`] are summed by its owner. All but the nearest
//! partition can even be worked out over the whole block before
//! ([`SLICES`] shares of it), so no single sample pays for a long tail and
//! a host's short blocks cost what their length says.
//!
//! Uniformly partitioned overlap-save (Gardner 1995). `ir` shares the
//! block's length; [`PartitionedConv`](crate::algorithms::convolution)
//! takes its IR whole, a block late, for the Impulse engine.

use std::sync::Arc;

use dsp_core::num;
use realfft::num_complex::Complex;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};

pub use crate::ir::prepared::BLOCK;
use crate::ir::prepared::{FFT_LEN, SPECTRUM_LEN};

/// How many shares a block's work is cut into.
const SLICES: usize = 16;
/// Samples between two shares.
const SLICE: usize = BLOCK / SLICES;

const ZERO: Complex<f64> = Complex::new(0.0, 0.0);

/// The taps from [`BLOCK`] samples back on. Everything is made in
/// [`Self::new`]; nothing after it allocates.
pub struct TailConvolver {
    forward: Arc<dyn RealToComplex<f64>>,
    inverse: Arc<dyn ComplexToReal<f64>>,
    scratch: Vec<Complex<f64>>,
    /// The spectra of the partitions, the one `BLOCK` samples back first,
    /// scaled for the inverse transform.
    taps: Vec<[Complex<f64>; SPECTRUM_LEN]>,
    /// How many of `taps` are in use.
    used: usize,
    /// The spectra of the last blocks of input, a ring as long as `taps`.
    heard: Vec<[Complex<f64>; SPECTRUM_LEN]>,
    /// Where in `heard` the block being filled goes.
    now: usize,
    /// The block being filled, and the one before it ahead of it.
    input: [f64; FFT_LEN],
    /// The block being played.
    output: [f64; BLOCK],
    /// How far into both.
    at: usize,
    /// The next block's spectrum, so far.
    sum: [Complex<f64>; SPECTRUM_LEN],
    /// The next partition to add to it.
    next: usize,
}

impl TailConvolver {
    /// Room for taps up to `longest` samples back, all of them zero.
    #[must_use]
    pub fn new(longest: usize, planner: &mut RealFftPlanner<f64>) -> Self {
        let forward = planner.plan_fft_forward(FFT_LEN);
        let inverse = planner.plan_fft_inverse(FFT_LEN);
        let partitions = longest.div_ceil(BLOCK).saturating_sub(1).max(1);
        let scratch = vec![ZERO; forward.get_scratch_len().max(inverse.get_scratch_len())];
        Self {
            forward,
            inverse,
            scratch,
            taps: vec![[ZERO; SPECTRUM_LEN]; partitions],
            used: 0,
            heard: vec![[ZERO; SPECTRUM_LEN]; partitions],
            now: 0,
            input: [0.0; FFT_LEN],
            output: [0.0; BLOCK],
            at: 0,
            sum: [ZERO; SPECTRUM_LEN],
            next: 1,
        }
    }

    /// How many partitions there is room for.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.taps.len()
    }

    /// Set partition `index` (from 0) to the [`BLOCK`] taps starting
    /// `BLOCK · (index + 1)` samples back. One past the last in use puts it
    /// in use; one further on is left alone. Then say so once, with
    /// [`Self::taps_changed`].
    pub fn set_partition(&mut self, index: usize, taps: &[f64; BLOCK]) {
        let Some(spectrum) = self.taps.get_mut(index).filter(|_| index <= self.used) else {
            return;
        };
        let mut padded = [0.0; FFT_LEN];
        let scale = 1.0 / num::count_to_f64(FFT_LEN);
        for (to, tap) in padded.iter_mut().zip(taps) {
            *to = tap * scale;
        }
        // The lengths are the plan's own: the transform can't fail.
        let _ = self.forward.process_with_scratch(&mut padded, spectrum, &mut self.scratch);
        self.used = self.used.max(index.saturating_add(1));
    }

    /// The taps have changed: the rest of the block being played is worked
    /// out again with them, and so is what's been added of the next. From
    /// here on the output is as if they had always been these.
    pub fn taps_changed(&mut self) {
        self.start_sum();
        for index in 0..self.used {
            // A block further back than for the next one.
            self.add_partition(index, 1);
        }
        self.play_sum();
        self.start_sum();
    }

    /// Drop the partitions from `count` on.
    pub fn truncate(&mut self, count: usize) {
        self.used = self.used.min(count);
    }

    /// Forget what it heard; the taps stay.
    pub fn reset(&mut self) {
        self.heard.fill([ZERO; SPECTRUM_LEN]);
        self.now = 0;
        self.input.fill(0.0);
        self.output.fill(0.0);
        self.at = 0;
        self.sum.fill(ZERO);
        self.next = 1;
    }

    /// The tail's output at the sample `input` comes in at.
    #[inline]
    pub fn tick(&mut self, input: f64) -> f64 {
        if self.at.is_multiple_of(SLICE) {
            self.add_share();
        }
        let output = self.output.get(self.at).copied().unwrap_or(0.0);
        if let Some(cell) = self.input.get_mut(BLOCK.saturating_add(self.at)) {
            *cell = input;
        }
        self.at = self.at.saturating_add(1);
        if self.at >= BLOCK {
            self.at = 0;
            self.finish_block();
        }
        output
    }

    /// Add this share of the partitions two blocks back and further: what
    /// they convolve has all been heard.
    fn add_share(&mut self) {
        let shares_left = SLICES.saturating_sub(self.at / SLICE).max(1);
        let share = self.used.saturating_sub(self.next).div_ceil(shares_left);
        for _ in 0..share {
            self.add_partition(self.next, 0);
            self.next = self.next.saturating_add(1);
        }
    }

    /// Add partition `index`'s part of the block after the one being
    /// filled, or of the one `before` it.
    fn add_partition(&mut self, index: usize, before: usize) {
        let ring = self.heard.len();
        let back = self
            .now
            .saturating_add(ring)
            .saturating_sub(before)
            .saturating_add(ring)
            .saturating_sub(index)
            % ring.max(1);
        if let (Some(taps), Some(heard)) = (self.taps.get(index), self.heard.get(back)) {
            for ((sum, tap), x) in self.sum.iter_mut().zip(taps).zip(heard) {
                *sum += tap * x;
            }
        }
    }

    fn start_sum(&mut self) {
        self.sum.fill(ZERO);
        self.next = 1;
    }

    /// The sum, as the block to play.
    fn play_sum(&mut self) {
        let mut frame = [0.0; FFT_LEN];
        // The bins at 0 Hz and Nyquist are sums of products of real ones:
        // real, so the transform can't fail.
        let _ = self.inverse.process_with_scratch(&mut self.sum, &mut frame, &mut self.scratch);
        for (out, sample) in self.output.iter_mut().zip(frame.iter().skip(BLOCK)) {
            *out = *sample;
        }
    }

    /// The block is in: its spectrum, what's left of the next block's sum
    /// (the nearest partition, and any the shares didn't reach since the
    /// taps changed), and the next block to play.
    fn finish_block(&mut self) {
        if let Some(spectrum) = self.heard.get_mut(self.now) {
            let mut frame = self.input;
            let _ = self.forward.process_with_scratch(&mut frame, spectrum, &mut self.scratch);
        }
        self.input.copy_within(BLOCK.., 0);
        if self.used > 0 {
            self.add_partition(0, 0);
        }
        while self.next < self.used {
            self.add_partition(self.next, 0);
            self.next = self.next.saturating_add(1);
        }
        self.play_sum();
        self.start_sum();
        self.now = self.now.saturating_add(1) % self.heard.len().max(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tap_comes_out_exactly_as_late_as_it_is_far_back() {
        for tap in [BLOCK, BLOCK + 1, BLOCK + 100, 2 * BLOCK - 1, 2 * BLOCK, 3 * BLOCK + 300] {
            for at in [0, 1, 300, BLOCK - 1, BLOCK, BLOCK + 300] {
                let mut tail = TailConvolver::new(4 * BLOCK, &mut RealFftPlanner::new());
                for index in 0..tail.capacity() {
                    let mut taps = [0.0; BLOCK];
                    if tap / BLOCK == index + 1 {
                        taps[tap % BLOCK] = 0.5;
                    }
                    tail.set_partition(index, &taps);
                }
                for n in 0..8 * BLOCK {
                    let out = tail.tick(if n == at { 1.0 } else { 0.0 });
                    let want = if n == at + tap { 0.5 } else { 0.0 };
                    assert!((out - want).abs() < 1e-15, "tap {tap}, input at {at}: {out} at {n}");
                }
            }
        }
    }
    #[test]
    fn taps_changed_mid_block_are_heard_from_the_next_sample_over_all_that_was_heard() {
        let sound = |n: usize| ((n * 37 % 101) as f64 / 50.0) - 1.0;
        let old = |back: usize| {
            if back >= BLOCK {
                ((back * 13 % 29) as f64 - 14.0) / 100.0
            } else {
                0.0
            }
        };
        let new = |back: usize| {
            if back >= BLOCK {
                ((back * 7 % 31) as f64 - 15.0) / 100.0
            } else {
                0.0
            }
        };
        let set = |tail: &mut TailConvolver, partitions: usize, tap: &dyn Fn(usize) -> f64| {
            tail.truncate(partitions);
            for index in 0..partitions {
                tail.set_partition(index, &std::array::from_fn(|k| tap((index + 1) * BLOCK + k)));
            }
            tail.taps_changed();
        };
        // Longer and shorter, in every part of a block.
        for (before, after) in [(2, 5), (5, 2), (5, 5)] {
            for at in [6 * BLOCK, 6 * BLOCK + 1, 6 * BLOCK + 300, 7 * BLOCK - 1] {
                let mut tail = TailConvolver::new(6 * BLOCK, &mut RealFftPlanner::new());
                set(&mut tail, before, &old);
                for n in 0..9 * BLOCK {
                    if n == at {
                        set(&mut tail, after, &new);
                    }
                    let out = tail.tick(sound(n));
                    if n >= at {
                        let want: f64 = (0..=n.min((after + 1) * BLOCK - 1)).map(|back| new(back) * sound(n - back)).sum();
                        assert!(
                            (out - want).abs() < 1e-10,
                            "{before} to {after} at {at}: {out} at {n}, {want} summed"
                        );
                    }
                }
            }
        }
    }
}
