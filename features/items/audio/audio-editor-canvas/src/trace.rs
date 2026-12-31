//! A recording as a waveform, and the columns read of it so far.

use std::collections::HashMap;
use std::rc::Rc;

/// What a [`Trace`] could say of the columns asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Read {
    /// As fine as asked: worth keeping.
    Whole,
    /// Coarser than asked, until its samples are read: drawn, asked again.
    Rough,
    /// Nothing of it is here yet.
    Nothing,
}

/// A recording's waveform over its own seconds.
pub trait Trace {
    /// What it's drawn from, as a number: another when it changes.
    fn key(&self) -> u64;

    /// Seconds between its samples: no column says more than one.
    fn sample(&self) -> f64;

    /// The lowest and highest it reaches (−1 to 1) in each of `out.len()`
    /// columns `step` seconds wide, the first at `from`.
    fn columns(&self, from: f64, step: f64, out: &mut [(f32, f32)]) -> Read;

    /// How loud its louder moments are (1, full scale), all of it: what its
    /// lane is drawn to fit. None until that's known.
    fn loudness(&self) -> Option<f32> {
        Some(1.0)
    }
}

/// Columns a chunk.
pub(crate) const CHUNK: usize = 256;

/// How many chunks are kept: 16 lanes, two screens wide, at a dozen zooms.
const KEPT: usize = 6_144;

/// A chunk's place: whose, at which level, which one along.
type Place = (u64, i32, i64);

/// The columns read so far, by recording and level.
#[derive(Default)]
pub struct Traces {
    kept: HashMap<Place, Rc<[(f32, f32)]>>,
    /// Each recording's [`Trace::loudness`], once known.
    loud: HashMap<u64, f32>,
    pub(crate) pictures: crate::spectrum::Pictures,
    /// Columns read since [`Traces::take_read`].
    read: usize,
}

/// The level drawn at `pixels` a second: the coarsest whose columns are no
/// wider than a pixel, and none finer than `sample` seconds.
pub(crate) fn level_for(pixels: f64, sample: f64) -> i32 {
    let finest = sample.max(1e-9).log2().floor() as i32;
    ((1.0 / pixels.max(1e-9)).log2().floor() as i32).max(finest)
}

pub(crate) fn step_of(level: i32) -> f64 {
    2f64.powi(level)
}

impl Traces {
    #[must_use]
    pub fn new() -> Traces {
        Traces::default()
    }

    /// Columns read since the last call.
    pub fn take_read(&mut self) -> usize {
        std::mem::take(&mut self.read)
    }

    /// `trace`'s loudness, asked for once.
    pub(crate) fn loudness(&mut self, trace: &dyn Trace) -> Option<f32> {
        let key = trace.key();
        if let Some(loud) = self.loud.get(&key) {
            return Some(*loud);
        }
        let loud = trace.loudness()?;
        if self.loud.len() >= KEPT {
            self.loud.clear();
        }
        self.loud.insert(key, loud);
        Some(loud)
    }

    /// Each column of `trace` at `level` from `from` to `to` seconds of it:
    /// where it starts, and how low and high it goes. False when nothing of
    /// it is here.
    pub(crate) fn each(&mut self, trace: &dyn Trace, level: i32, (from, to): (f64, f64), mut each: impl FnMut(f64, f32, f32)) -> bool {
        let step = step_of(level);
        let (first, last) = ((from / step).floor() as i64, (to / step).ceil() as i64);
        let chunk = CHUNK as i64;
        let mut any = false;
        for n in first.div_euclid(chunk)..=last.div_euclid(chunk) {
            let Some(columns) = self.chunk(trace, level, n) else { continue };
            any = true;
            let start = n * chunk;
            let (a, b) = ((first - start).max(0) as usize, ((last - start + 1).max(0) as usize).min(CHUNK));
            for (i, (low, high)) in columns.iter().enumerate().take(b).skip(a) {
                each((start + i as i64) as f64 * step, *low, *high);
            }
        }
        any
    }

    fn chunk(&mut self, trace: &dyn Trace, level: i32, n: i64) -> Option<Rc<[(f32, f32)]>> {
        let place = (trace.key(), level, n);
        if let Some(kept) = self.kept.get(&place) {
            return Some(kept.clone());
        }
        let step = step_of(level);
        let mut columns = vec![(0.0f32, 0.0f32); CHUNK];
        let read = trace.columns((n * CHUNK as i64) as f64 * step, step, &mut columns);
        if read == Read::Nothing {
            return None;
        }
        self.read += CHUNK;
        let columns: Rc<[(f32, f32)]> = columns.into();
        if read == Read::Whole {
            if self.kept.len() >= KEPT {
                self.kept.clear();
            }
            self.kept.insert(place, columns.clone());
        }
        Some(columns)
    }
}
