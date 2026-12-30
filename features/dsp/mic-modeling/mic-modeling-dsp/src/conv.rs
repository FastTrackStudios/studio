//! Zero-latency FIR convolution: a direct-form head plus non-uniformly
//! partitioned FFT convolution for the rest (Gardner, "Efficient
//! Convolution Without Input/Output Delay", JAES 1995).
//!
//! Taps `0..BLOCK` run as a plain FIR, sample by sample, so the output has
//! no added delay. The rest is cut into levels of growing partition size —
//! [`LEVELS`]: 64-sample partitions from tap 64, 256 from 256 and 512 from
//! 1024 to the end. The long tail starts two partitions back. Its newest
//! input pair is complete a full period before the output is due. Stagger
//! the two transforms across that period, and accumulate the products
//! between them. This moves work only: all instances use exactly the same
//! input pairs and sum in the same order, including after a preset change.
//!
//! Everything is `f64`: the point of this crate is to null against a
//! reference, and the accumulated error of single-precision FFTs over a
//! 16k-tap kernel would sit well above the target floor.

use std::sync::Arc;

use dsp_core::convolution::{STEP, Sweep};
use realfft::num_complex::Complex;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};

/// Length of the direct-form head, and the smallest partition.
pub const BLOCK: usize = 64;

/// Partition lengths. See [`start`] for the tap ranges.
const LEVELS: [usize; 3] = [BLOCK, 4 * BLOCK, 8 * BLOCK];

const LONG: usize = 512;

/// The first tap a level covers, also the history before its input.
const fn start(block: usize) -> usize {
    if block == LONG { 2 * LONG } else { block }
}

const ZERO: Complex<f64> = Complex::new(0.0, 0.0);

/// One FIR filter, run with no latency.
pub struct Convolver {
    _resident: Option<realtime_thread::resident::Resident>,
    /// Taps `0..BLOCK`, applied directly.
    head: [f64; BLOCK],
    /// The last `BLOCK` inputs twice over, so the newest `BLOCK` are always
    /// the contiguous `history[at..at + BLOCK]`, newest first.
    history: [f64; 2 * BLOCK],
    at: usize,
    /// The partitioned levels, smallest block first.
    levels: Vec<Level>,
    /// Frames until every overlap pair and every spectrum has been
    /// replaced by zeros, even if a longer kernel is selected later.
    remaining: usize,
    flush: usize,
}

impl Convolver {
    /// A convolver for kernels up to `max_taps` long, initially silent.
    #[must_use]
    pub fn new(max_taps: usize) -> Self {
        Self::offset(max_taps, 0)
    }

    /// Stagger the FFTs of different capsules without delaying the signal.
    /// The offset only sets when the long transform runs.
    #[must_use]
    pub fn offset(max_taps: usize, phase: usize) -> Self {
        // Allow for a partial block, the overlapping block after it
        // and a full turn of each level's history at maximum capacity.
        let flush = level_spans(max_taps)
            .map(|(block, parts)| block.saturating_mul(parts.saturating_add(3)))
            .max()
            .unwrap_or(BLOCK);
        let mut planner = RealFftPlanner::<f64>::new();
        let levels: Vec<_> = level_spans(max_taps)
            .map(|(block, parts)| Level::new(block, parts, phase, &mut planner))
            .collect();
        Self {
            _resident: realtime_thread::resident::prepared(|held| {
                held.keep(&levels);
                for level in &levels {
                    held.keep(&level.parts);
                    held.keep(&level.fdl);
                    held.keep(&level.input);
                    held.keep(&level.tail);
                    held.keep(&level.time);
                    held.keep(&level.spec);
                    held.keep(&level.scratch);
                }
            }),
            head: [0.0; BLOCK],
            history: [0.0; 2 * BLOCK],
            at: 0,
            levels,
            flush,
            remaining: 0,
        }
    }

    /// Replace the kernel (truncated to the capacity given at
    /// construction). The input history is kept, so the output moves to
    /// the new kernel without a gap; no allocation.
    pub fn set_kernel(&mut self, kernel: &[f64]) {
        self.head.fill(0.0);
        self.head.iter_mut().zip(kernel).for_each(|(h, &k)| *h = k);
        for level in &mut self.levels {
            level.set_kernel(kernel.get(start(level.block)..).unwrap_or_default());
        }
    }

    /// Clear all signal state (the kernel is kept).
    pub fn reset(&mut self) {
        self.remaining = 0;
        self.history.fill(0.0);
        self.at = 0;
        self.levels.iter_mut().for_each(Level::reset);
    }

    /// One sample in, one sample out.
    pub fn process(&mut self, x: f64) -> f64 {
        if x != 0.0 {
            self.remaining = self.flush;
        } else if self.remaining == 0 {
            // Keep FFT boundaries fixed. Moving the next nonzero input
            // to a different partition changes rounding on wake.
            for level in &mut self.levels {
                level.pos = level.pos.wrapping_add(1) & level.block.wrapping_sub(1);
            }
            return 0.0;
        } else {
            self.remaining = self.remaining.saturating_sub(1);
        }
        let direct = self.direct(x);
        self.levels.iter_mut().fold(direct, |acc, level| acc + level.process(x))
    }

    /// The head's FIR over the newest `BLOCK` inputs, `x` included.
    fn direct(&mut self, x: f64) -> f64 {
        self.at = self.at.checked_sub(1).unwrap_or(BLOCK - 1);
        if let Some(s) = self.history.get_mut(self.at) {
            *s = x;
        }
        if let Some(s) = self.history.get_mut(self.at.saturating_add(BLOCK)) {
            *s = x;
        }
        let recent = self.history.get(self.at..self.at.saturating_add(BLOCK)).unwrap_or(&[]);
        dot(&self.head, recent)
    }
}

/// Each level's block and its partition count, for kernels of `max_taps`.
fn level_spans(max_taps: usize) -> impl Iterator<Item = (usize, usize)> {
    LEVELS.iter().enumerate().filter_map(move |(i, &block)| {
        let end = match LEVELS.get(i.saturating_add(1)) {
            Some(&next) => start(next).min(max_taps),
            None => max_taps,
        };
        let parts = end.saturating_sub(start(block)).div_ceil(block);
        (parts > 0).then_some((block, parts))
    })
}

/// `Σ a·b`, in four running sums so it vectorises.
fn dot(a: &[f64], b: &[f64]) -> f64 {
    let mut acc = [0.0f64; 4];
    for (x, y) in a.as_chunks::<4>().0.iter().zip(b.chunks_exact(4)) {
        for ((s, &p), &q) in acc.iter_mut().zip(x).zip(y) {
            *s = p.mul_add(q, *s);
        }
    }
    let [s0, s1, s2, s3] = acc;
    (s0 + s1) + (s2 + s3)
}

/// Uniform overlap-save partitions within one span of the kernel.
struct Level {
    block: usize,
    /// Spectra of the partitions, `bins` each, in order.
    parts: Vec<Complex<f64>>,
    /// Spectra of past input block pairs, `bins` each, as a ring.
    fdl: Vec<Complex<f64>>,
    /// Slot in `fdl` holding the newest block pair.
    newest: usize,
    /// Partitions in use for the current kernel (≤ the capacity).
    used: usize,
    /// The complete input pair and, for the long level, the block filling after it.
    input: Vec<f64>,
    /// Position within the current block.
    pos: usize,
    phase: usize,
    /// An inverse already computed in `time`. A kernel change invalidates it.
    ready: bool,
    sweep: Sweep,
    /// Output of this level for the current block.
    tail: Vec<f64>,
    fwd: Arc<dyn RealToComplex<f64>>,
    inv: Arc<dyn ComplexToReal<f64>>,
    time: Vec<f64>,
    spec: Vec<Complex<f64>>,
    scratch: Vec<Complex<f64>>,
}

impl Level {
    fn new(block: usize, parts: usize, phase: usize, planner: &mut RealFftPlanner<f64>) -> Self {
        let fft_len = block.saturating_mul(2);
        let bins = block.saturating_add(1);
        let fwd = planner.plan_fft_forward(fft_len);
        let inv = planner.plan_fft_inverse(fft_len);
        let scratch_len = fwd.get_scratch_len().max(inv.get_scratch_len());
        Self {
            block,
            parts: vec![ZERO; parts.saturating_mul(bins)],
            fdl: vec![ZERO; parts.saturating_mul(bins)],
            newest: 0,
            used: 0,
            input: vec![0.0; start(block).saturating_add(block)],
            pos: 0,
            phase: phase % (LONG / 2),
            ready: false,
            sweep: Sweep::default(),
            tail: vec![0.0; block],
            fwd,
            inv,
            time: vec![0.0; fft_len],
            spec: vec![ZERO; bins],
            scratch: vec![ZERO; scratch_len],
        }
    }

    const fn bins(&self) -> usize {
        self.block.saturating_add(1)
    }

    /// Take this level's partitions from `taps` (the kernel from tap
    /// `start(block)` on); what `taps` does not reach is silent.
    fn set_kernel(&mut self, taps: &[f64]) {
        let bins = self.bins();
        let mut chunks = taps.chunks(self.block);
        let mut used = 0usize;
        for slot in self.parts.chunks_exact_mut(bins) {
            let Some(part) = chunks.next() else {
                slot.fill(ZERO);
                continue;
            };
            self.time.fill(0.0);
            self.time.iter_mut().zip(part).for_each(|(t, &k)| *t = k);
            // A length mismatch is impossible here (buffers are sized for
            // this plan); a failed transform leaves the slot silent rather
            // than half-written.
            if self.fwd.process_with_scratch(&mut self.time, slot, &mut self.scratch).is_err() {
                slot.fill(ZERO);
            }
            used = used.saturating_add(1);
        }
        self.used = used;
        // A mid-round replacement invalidates only the partial sum.
        self.ready = false;
        self.sweep = Sweep::default();
        self.spec.fill(ZERO);
    }

    fn reset(&mut self) {
        self.fdl.fill(ZERO);
        self.input.fill(0.0);
        self.tail.fill(0.0);
        self.pos = 0;
        self.ready = false;
        self.sweep = Sweep::default();
        self.spec.fill(ZERO);
    }

    /// One input sample in, this level's share of the output out.
    fn process(&mut self, x: f64) -> f64 {
        let out = self.tail.get(self.pos).copied().unwrap_or(0.0);
        if let Some(c) = self.input.get_mut(start(self.block).saturating_add(self.pos)) {
            *c = x;
        }
        if self.block == LONG
            && let Some(at) = self.pos.checked_sub(self.phase)
        {
            const HALF: usize = LONG / 2;
            if at == 0 {
                self.forward();
            }
            if at < HALF && at.is_multiple_of(STEP) {
                for part in self.sweep.share(at, HALF, self.used) {
                    self.add(part);
                }
            }
            if at == HALF {
                self.inverse();
            }
        }
        self.pos = self.pos.saturating_add(1);
        if self.pos >= self.block {
            if self.block != LONG {
                self.forward();
            }
            if !self.ready {
                self.inverse();
            }
            self.play();
            self.input.copy_within(self.block.., 0);
            self.pos = 0;
        }
        out
    }

    fn add(&mut self, part: usize) {
        let bins = self.bins();
        let capacity = self.fdl.len() / bins;
        let slot = self.newest.saturating_add(part).checked_rem(capacity).unwrap_or(0);
        if let Some(x) = self.fdl.chunks_exact(bins).nth(slot)
            && let Some(h) = self.parts.chunks_exact(bins).nth(part)
        {
            for ((a, xv), hv) in self.spec.iter_mut().zip(x).zip(h) {
                *a += xv * hv;
            }
        }
    }

    fn forward(&mut self) {
        let bins = self.bins();
        let capacity = self.fdl.len().checked_div(bins).unwrap_or(0);
        if capacity == 0 {
            return;
        }
        self.newest = self.newest.checked_sub(1).unwrap_or(capacity.saturating_sub(1));
        let len = self.time.len();
        self.time.copy_from_slice(&self.input[..len]);
        if let Some(slot) = self.fdl.chunks_exact_mut(bins).nth(self.newest)
            && self.fwd.process_with_scratch(&mut self.time, slot, &mut self.scratch).is_err()
        {
            slot.fill(ZERO);
        }
    }

    fn inverse(&mut self) {
        // After a mid-round change complete the new kernel in the same
        // order as if every product had run at the deadline.
        for part in self.sweep.finish(self.used) {
            self.add(part);
        }
        if self.used > 0 {
            self.add(0);
        }
        let failed = self
            .inv
            .process_with_scratch(&mut self.spec, &mut self.time, &mut self.scratch)
            .is_err();
        self.spec.fill(ZERO);
        if failed {
            self.time.fill(0.0);
        }
        self.ready = true;
    }

    fn play(&mut self) {
        self.ready = false;
        let norm = 1.0 / dsp_core::count_to_f64(self.block.saturating_mul(2));
        self.tail
            .iter_mut()
            .zip(self.time.iter().skip(self.block))
            .for_each(|(t, &v)| *t = v * norm);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resident_mic_holds_the_partitions_only_for_live_use() {
        use realtime_thread::resident::{Budget, preparing};
        let budget = Budget::new(1024 * 1024);
        let mut mic = preparing(Some(budget.clone()), || Convolver::new(4096));
        assert!(mic._resident.is_some());
        let before = budget.bytes();
        mic.set_kernel(&[0.5; 1024]);
        mic.process(1.0);
        assert_eq!(budget.bytes(), before);
        drop(mic);
        assert_eq!(budget.bytes(), 0);
        assert!(Convolver::new(4096)._resident.is_none());
    }

    #[test]
    fn silent_history_keeps_the_fft_phase_and_the_entire_tail() {
        let mut actual = Convolver::new(32_704);
        let mut reference = Convolver::new(32_704);
        let kernel: Vec<_> = (0..32_704).map(|i| f64::from(i).sin()).collect();
        for i in 0..120_000 {
            if let Some(size) = match i {
                0 | 60_113 => Some(32_704),
                17 => Some(65),
                30_011 => Some(32_704),
                _ => None,
            } {
                actual.set_kernel(&kernel[..size]);
                reference.set_kernel(&kernel[..size]);
            }
            let x = match i {
                13 | 58_417 | 109_943 => 0.7,
                58_421 => f64::MIN_POSITIVE,
                _ => 0.0,
            };
            let head = reference.direct(x);
            let expected = reference.levels.iter_mut().fold(head, |sum, level| sum + level.process(x));
            assert_eq!(actual.process(x).to_bits(), expected.to_bits(), "frame {i}");
        }
    }

    #[test]
    fn different_phases_still_land_on_the_same_sample() {
        let kernel: Vec<_> = (0..32_704).map(|i| (f64::from(i) * 1.7).sin()).collect();
        for phase in [0, 17, 211, 511, 512, 1243] {
            let mut c = Convolver::offset(kernel.len(), phase);
            c.set_kernel(&kernel);
            for i in 0usize..34_000 {
                let y = c.process(if i == 37 { 1.0 } else { 0.0 });
                let want = i.checked_sub(37).and_then(|k| kernel.get(k)).copied().unwrap_or_default();
                assert!((y - want).abs() < 1e-12, "phase {phase}, sample {i}");
            }
        }
    }

    #[test]
    fn a_copy_offsets_the_work_but_never_moves_a_sample() {
        let mut source = Convolver::offset(32_704, 0);
        let mut copy = Convolver::offset(32_704, 255);
        let ir: Vec<_> = (0..32_704).map(|i| (f64::from(i) * 1.7).sin()).collect();
        for frame in 0..110_000 {
            match frame {
                0 | 11_519 | 67_100 => {
                    source.set_kernel(&ir);
                    copy.set_kernel(&ir);
                }
                8_590 | 64_789 => {
                    source.set_kernel(&ir[..5_301]);
                    copy.set_kernel(&ir[..5_301]);
                }
                70_101 => {
                    source.reset();
                    copy.reset();
                }
                _ => {}
            }
            let x = if (16_000..61_103).contains(&frame) {
                0.0
            } else {
                f64::from(frame).cos()
            };
            assert_eq!(source.process(x).to_bits(), copy.process(x).to_bits(), "sample {frame}");
        }
    }

    fn direct(kernel: &[f64], x: &[f64]) -> Vec<f64> {
        (0..x.len())
            .map(|n| {
                kernel
                    .iter()
                    .enumerate()
                    .filter_map(|(k, h)| n.checked_sub(k).and_then(|i| x.get(i)).map(|v| h * v))
                    .sum()
            })
            .collect()
    }

    #[test]
    fn matches_direct_convolution_with_no_delay() {
        let kernel: Vec<f64> = (0..1000)
            .map(|i| (f64::from(i) * 0.37).sin() * (-f64::from(i) / 300.0).exp())
            .collect();
        let x: Vec<f64> = (0..3000)
            .map(|i| (f64::from(i) * 1.7).cos().mul_add(0.3, (f64::from(i) * 0.011).sin()))
            .collect();
        let mut c = Convolver::new(1024);
        c.set_kernel(&kernel);
        let y: Vec<f64> = x.iter().map(|&v| c.process(v)).collect();
        let want = direct(&kernel, &x);
        let err = y.iter().zip(&want).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
        assert!(err < 1e-12, "max error {err}");
    }
}
