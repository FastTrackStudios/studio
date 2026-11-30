//! Varispeed through the sinc resampler (`dsp::resample`, WDL's): an item
//! whose speed or sample rate differs from the output's, its pitch moving
//! with its speed, read without the aliasing and the dulled top that
//! linear interpolation gave it.
//!
//! The resampler is fed the source in order, from the frame a seek put it
//! at, and asked for each chunk at the ratio that lands it where the map
//! says ([`super::Voice::play`]), so a drift never adds up. A seek starts
//! half a kernel early and throws those frames away: the kernel starts on
//! the source, not on the silence WDL primes it with.

use dsp::resample::{Mode, Resampler};

use super::{CHUNK, Source};

/// The quality: REAPER's "Good (64pt sinc)".
pub(crate) const MODE: Mode = Mode::Sinc64;

/// The fastest and slowest it plays, source frames per output frame
/// (three octaves either way).
const MAX_RATIO: f64 = 8.0;
const MIN_RATIO: f64 = 1.0 / 8.0;

/// The rate the ratio is spelled at (`set_rates(ratio × RATE, RATE)`).
const RATE: f64 = 48_000.0;

/// How far the cutoff may wobble before its table is rebuilt (the ratio
/// moves by a hair each chunk to follow the map).
const CUTOFF_TOLERANCE: f64 = 0.002;

/// Source frames a seek starts early by: half the kernel.
const LEAD_IN: f64 = 32.0;

/// The most input frames one chunk asks for: `MAX_RATIO × CHUNK`, the
/// resampler's margin and its kernel.
const MAX_INPUT: usize = 4096;

pub(crate) struct Varispeed {
    rs: Resampler,
    /// The source frame fed first since the last seek, and how many since.
    base: i64,
    fed: usize,
    left: Vec<f32>,
    right: Vec<f32>,
    out: Vec<f32>,
}

impl Varispeed {
    pub(super) fn new() -> Box<Self> {
        let mut rs = Resampler::new(MODE, 2, CHUNK, MAX_RATIO);
        rs.set_cutoff_tolerance(CUTOFF_TOLERANCE);
        Box::new(Self {
            rs,
            base: 0,
            fed: 0,
            left: vec![0.0; MAX_INPUT],
            right: vec![0.0; MAX_INPUT],
            out: vec![0.0; CHUNK * 2],
        })
    }

    /// The source frame the next output frame plays.
    fn position(&self) -> f64 {
        self.base as f64 + self.fed as f64 - self.rs.pending_input()
    }

    /// Up to `n` output frames at `ratio` into `self.out`; how many.
    fn run(&mut self, n: usize, ratio: f64, source: &mut dyn Source) -> usize {
        self.rs.set_rates(ratio * RATE, RATE);
        let slot = self.rs.prepare(n);
        let m = (slot.len() / 2).min(self.left.len());
        let (l, r) = (&mut self.left[..m], &mut self.right[..m]);
        source.read(self.base.saturating_add(self.fed as i64), l, r);
        for ((frame, &a), &b) in slot.chunks_exact_mut(2).zip(l.iter()).zip(r.iter()) {
            frame[0] = a;
            frame[1] = b;
        }
        self.fed += m;
        self.rs.resample_out(&mut self.out, m, n)
    }

    /// Starts again so the next output frame plays source frame `from`,
    /// leading in on the source at `ratio`.
    fn seek(&mut self, from: f64, ratio: f64, source: &mut dyn Source) {
        let lead = ((LEAD_IN / ratio).ceil() as usize).min(CHUNK);
        let start = from - lead as f64 * ratio;
        let base = start.floor();
        self.base = base as i64;
        self.fed = 0;
        self.rs.reset(start - base);
        self.run(lead, ratio, source);
    }

    /// `frames` output frames into `left` / `right`, the first at source
    /// frame `from` and the frame after the last at `to`, from `at` (where
    /// this voice is, `None` after a seek is due). Returns where it is now.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn play(
        &mut self,
        frames: usize,
        from: f64,
        to: f64,
        at: Option<f64>,
        far: f64,
        source: &mut dyn Source,
        left: &mut [f32],
        right: &mut [f32],
    ) -> f64 {
        let n = frames as f64;
        let at = match at {
            Some(at) if (at - from).abs() <= far => at,
            _ => {
                let nominal = ((to - from) / n).clamp(MIN_RATIO, MAX_RATIO);
                self.seek(from, nominal, source);
                self.position()
            }
        };
        let ratio = ((to - at) / n).clamp(MIN_RATIO, MAX_RATIO);
        let made = self.run(frames, ratio, source).min(frames);
        for (k, (l, r)) in left
            .iter_mut()
            .zip(right.iter_mut())
            .take(frames)
            .enumerate()
        {
            (*l, *r) = if k < made {
                (self.out[k * 2], self.out[k * 2 + 1])
            } else {
                (0.0, 0.0)
            };
        }
        self.position()
    }
}
