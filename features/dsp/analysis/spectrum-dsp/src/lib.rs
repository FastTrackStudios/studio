//! A recording's spectrum over time, a tile at a time.
//!
//! Every [`hop`] of the recording is one column: a Hann window centred on it,
//! transformed. A tile is [`COLUMNS`] of them at level 0; a level up, each
//! column is the louder of the two under it, as peaks are, so a click never
//! disappears from far away and two zooms never disagree.
//!
//! Levels are kept a byte a bin, [`FLOOR_DB`] to 0 dB: a full-scale sine
//! reads 0.

use std::ops::Range;
use std::sync::Arc;

use realfft::{RealFftPlanner, RealToComplex, num_complex::Complex};

#[cfg(test)]
mod tests;

/// Columns a tile.
pub const COLUMNS: usize = 256;
/// The quietest told apart from silence, dB.
pub const FLOOR_DB: f32 = -127.5;
/// dB a step of a level.
const STEP_DB: f32 = 0.5;
/// Hops read from the recording at a time.
const PIECE: u64 = 64;
/// The coarsest level: a column of it is over an hour.
pub const COARSEST: u32 = 20;

/// Frames a column of level 0 covers at `rate`: an eighth of what each is
/// measured over, about 5 ms.
#[must_use]
pub fn hop(rate: u32) -> u64 {
    (dsp_core::audio::spectrum::window(f64::from(rate)) / 8) as u64
}

/// How many bins a column has at `rate`.
#[must_use]
pub fn bins(rate: u32) -> usize {
    dsp_core::audio::spectrum::window(f64::from(rate)) / 2 + 1
}

/// The seconds a column of `level` covers at `rate`.
#[must_use]
pub fn column_seconds(rate: u32, level: u32) -> f64 {
    (hop(rate) << level) as f64 / f64::from(rate.max(1))
}

/// The level drawn at `pixels` a second: the coarsest whose columns are no
/// wider than a pixel.
#[must_use]
pub fn level_for(rate: u32, pixels: f64) -> u32 {
    let columns_a_pixel = 1.0 / (pixels * column_seconds(rate, 0)).max(1e-12);
    (columns_a_pixel.log2().floor().max(0.0) as u32).min(COARSEST)
}

/// A level as it's kept, in dB; none, silence.
#[must_use]
pub fn db(level: u8) -> Option<f32> {
    (level > 0).then(|| FLOOR_DB + f32::from(level) * STEP_DB)
}

/// A level kept from a power.
fn kept(power: f32) -> u8 {
    // The cast holds it in range, and makes silence (no number) nothing.
    ((10.0 * power.log10() - FLOOR_DB) / STEP_DB).round() as u8
}

/// [`COLUMNS`] columns of a recording, each its bins from 0 Hz up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tile {
    bins: usize,
    levels: Arc<[u8]>,
}

impl Tile {
    #[must_use]
    pub fn column(&self, n: usize) -> &[u8] {
        &self.levels[n * self.bins..(n + 1) * self.bins]
    }

    /// Bytes held.
    #[must_use]
    pub fn size(&self) -> usize {
        self.levels.len()
    }
}

/// A recording as it's read: how long it is, its channels, and `frames` of
/// it from a frame on, channel by channel in each (as many as there are).
pub struct Source<'a> {
    pub frames: u64,
    pub channels: usize,
    pub read: &'a mut dyn FnMut(u64, &mut [f32]) -> usize,
}

/// Measures tiles of recordings at one rate.
pub struct Analysis {
    transform: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    hop: u64,
    input: Vec<f32>,
    output: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
    power: Vec<f32>,
    piece: Vec<f32>,
}

impl Analysis {
    #[must_use]
    pub fn new(rate: u32) -> Analysis {
        let size = dsp_core::audio::spectrum::window(f64::from(rate));
        let turn = core::f32::consts::TAU / size as f32;
        let transform = RealFftPlanner::new().plan_fft_forward(size);
        Analysis {
            // For a full-scale sine to read 0 dB.
            window: (0..size).map(|n| (1.0 - (turn * n as f32).cos()) * 2.0 / size as f32).collect(),
            hop: hop(rate),
            input: transform.make_input_vec(),
            output: transform.make_output_vec(),
            scratch: transform.make_scratch_vec(),
            power: vec![0.0; size / 2 + 1],
            piece: Vec::new(),
            transform,
        }
    }

    /// Tile `n` of `level`, of the louder of `heard`'s channels in each bin;
    /// none past the recording's end.
    pub fn tile(&mut self, source: &mut Source, heard: Range<usize>, level: u32, n: u64) -> Option<Tile> {
        let bins = self.power.len();
        let wide = 1_u64 << level.min(COARSEST);
        let first = n.checked_mul(COLUMNS as u64)?.checked_mul(wide)?;
        if source.channels == 0 || first.checked_mul(self.hop)? >= source.frames {
            return None;
        }
        let mut levels = vec![0_u8; COLUMNS * bins];
        for (column, out) in levels.chunks_exact_mut(bins).enumerate() {
            self.power.fill(0.0);
            let mut at = first + column as u64 * wide;
            let end = (at + wide).min(source.frames.div_ceil(self.hop));
            while at < end {
                let until = (at + PIECE).min(end);
                self.measure(source, &heard, at..until);
                at = until;
            }
            for (out, power) in out.iter_mut().zip(&self.power) {
                *out = kept(*power);
            }
        }
        Some(Tile {
            bins,
            levels: levels.into(),
        })
    }

    /// The hops of `hops`, each bin's power kept where it's louder.
    fn measure(&mut self, source: &mut Source, heard: &Range<usize>, hops: Range<u64>) {
        let (size, channels) = (self.window.len(), source.channels);
        // From half a window before the middle of the first hop.
        let from = (hops.start * self.hop + self.hop / 2) as i64 - (size / 2) as i64;
        let frames = (hops.end - hops.start - 1) as usize * self.hop as usize + size;
        self.piece.clear();
        self.piece.resize(frames * channels, 0.0);
        let before = from.min(0).unsigned_abs() as usize;
        (source.read)(from.max(0) as u64, &mut self.piece[before * channels..]);
        for start in (0..=frames - size).step_by(self.hop as usize) {
            for channel in heard.start..heard.end.min(channels) {
                let samples = self.piece[start * channels..].iter().skip(channel).step_by(channels);
                for ((into, sample), shape) in self.input.iter_mut().zip(samples).zip(&self.window) {
                    *into = sample * shape;
                }
                self.transform
                    .process_with_scratch(&mut self.input, &mut self.output, &mut self.scratch)
                    .expect("every buffer was made by the transform");
                for (most, bin) in self.power.iter_mut().zip(&self.output) {
                    *most = most.max(bin.norm_sqr());
                }
            }
        }
    }
}

/// The frequencies a picture goes from and to, even in octaves.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scale {
    pub low: f64,
    pub high: f64,
}

impl Scale {
    /// The frequency `height` of the way up, 0 to 1.
    #[must_use]
    pub fn hz(&self, height: f64) -> f64 {
        self.low * (self.high / self.low).powf(height)
    }

    /// How far up `hz` is.
    #[must_use]
    pub fn height(&self, hz: f64) -> f64 {
        (hz / self.low).ln() / (self.high / self.low).ln()
    }

    /// What each of `rows`, from the top down, shows of a column at `rate`.
    #[must_use]
    pub fn rows(&self, rate: u32, rows: usize) -> Vec<Row> {
        let wide = f64::from(rate) / (2 * (bins(rate) - 1)) as f64;
        let last = bins(rate) - 1;
        (0..rows)
            .map(|row| {
                let edge = |row: usize| self.hz(1.0 - row as f64 / rows as f64) / wide;
                let (high, low) = (edge(row), edge(row + 1));
                let (from, to) = (low.ceil() as usize, high.floor() as usize);
                if low > last as f64 {
                    Row::Nothing
                } else if to > from {
                    Row::Loudest(from, to.min(last))
                } else {
                    let middle = (low * high).sqrt().min(last as f64);
                    Row::Between(
                        (middle as usize).min(last - 1),
                        (middle - (middle as usize).min(last - 1) as f64) as f32,
                    )
                }
            })
            .collect()
    }
}

/// What a row of a picture shows of a column.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Row {
    /// Over what the recording can hold.
    Nothing,
    /// The loudest of these bins.
    Loudest(usize, usize),
    /// So far from this bin to the next.
    Between(usize, f32),
}

impl Row {
    #[must_use]
    pub fn of(self, column: &[u8]) -> u8 {
        match self {
            Row::Nothing => 0,
            Row::Loudest(from, to) => column[from..=to].iter().copied().max().unwrap_or(0),
            Row::Between(bin, way) => {
                let (a, b) = (f32::from(column[bin]), f32::from(column[bin + 1]));
                (a + (b - a) * way).round() as u8
            }
        }
    }
}
