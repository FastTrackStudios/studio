//! What a panel draws of the delay: the repeats' own level and spectrum
//! (the wet signal before the mix), and what went in over the last
//! seconds, which is what each repeat repeats: a repeat a second after the
//! sound lights by what went in a second ago ([`Meters::input_ago`]).
//!
//! The processor writes them only while somebody reads: a reader asks for
//! the next couple of seconds, so a delay with its panel shut pays for one
//! atomic load a block.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

use realfft::{RealFftPlanner, RealToComplex};

/// Samples a spectrum is made from.
const WINDOW: usize = 4096;
/// The spectrum's bins, even in pitch from 20 Hz to 20 kHz: what Frame's
/// spectrum feed takes.
pub const BINS: usize = 128;
/// How long what went in is kept, points of [`POINT_MS`].
const POINTS: usize = 2048;
/// One point of it, ms: the loudest in that long.
pub const POINT_MS: f64 = 5.0;
/// The least a spectrum says, dB.
const SILENT_DB: f32 = -120.0;
/// How long a read keeps the processor writing, seconds.
const KEPT_S: f64 = 2.0;
/// So many looks with no block between them and nothing plays any more: the
/// track isn't asked for (another is soloed), or the engine stands.
const LOOKS: u32 = 20;

struct Level(AtomicU32);

impl Level {
    const fn new() -> Level {
        Level(AtomicU32::new(0))
    }
    fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
    fn set(&self, to: f32) {
        self.0.store(to.to_bits(), Ordering::Relaxed);
    }
    /// At least `to` (not negative, so its bits are in its order). In one
    /// go: a reader that takes the peak meanwhile isn't given it twice.
    fn raise(&self, to: f32) {
        self.0.fetch_max(to.to_bits(), Ordering::Relaxed);
    }
}

/// The delay's meters. Levels are linear peaks (1 is full scale).
pub struct Meters {
    rate: f64,
    /// Samples left to write for whoever read last.
    wanted: AtomicU32,
    /// Whether what's here has been kept up since somebody last began to
    /// read. If not, it's old, and the processor clears it first.
    kept: AtomicBool,
    /// Blocks written, how many there were at the last look, and the looks
    /// since that saw no more.
    blocks: AtomicU32,
    seen: AtomicU32,
    looks: AtomicU32,
    /// The loudest of the wet since the last read, left and right.
    wet: [Level; 2],
    window: Box<[Level]>,
    transform: Arc<dyn RealToComplex<f32>>,
    written: AtomicUsize,
    input: Box<[[Level; 2]]>,
    /// Samples written into the point at the cursor, and the cursor.
    point: AtomicUsize,
    at: AtomicUsize,
    /// The tempo the synced times play at, bpm; 0 before any is heard.
    tempo: Level,
}

impl Meters {
    pub(crate) fn new(rate: f64) -> Meters {
        Meters {
            rate,
            wanted: AtomicU32::new(0),
            kept: AtomicBool::new(false),
            blocks: AtomicU32::new(0),
            seen: AtomicU32::new(0),
            looks: AtomicU32::new(0),
            wet: [Level::new(), Level::new()],
            window: (0..WINDOW).map(|_| Level::new()).collect(),
            transform: RealFftPlanner::new().plan_fft_forward(WINDOW),
            written: AtomicUsize::new(0),
            input: (0..POINTS).map(|_| [Level::new(), Level::new()]).collect(),
            point: AtomicUsize::new(0),
            at: AtomicUsize::new(0),
            tempo: Level::new(),
        }
    }

    /// The engine's rate, Hz.
    pub(crate) const fn rate(&self) -> f64 {
        self.rate
    }

    /// The tempo the synced times play at, bpm (`None`: none heard yet).
    #[must_use]
    pub fn tempo(&self) -> Option<f64> {
        Some(f64::from(self.tempo.get())).filter(|bpm| *bpm > 0.0)
    }

    /// The transport plays at `bpm` from here. Real-time safe.
    pub(crate) fn set_tempo(&self, bpm: f64) {
        self.tempo.set(bpm as f32);
    }

    /// Once a frame, before it reads the rest: what was last written is old
    /// when no block has come for [`LOOKS`] of them, and reads as silence
    /// until one does.
    pub(crate) fn look(&self) {
        let blocks = self.blocks.load(Ordering::Relaxed);
        if self.seen.swap(blocks, Ordering::Relaxed) != blocks {
            self.looks.store(0, Ordering::Relaxed);
        } else if self.looks.fetch_add(1, Ordering::Relaxed) >= LOOKS {
            self.kept.store(false, Ordering::Release);
        }
    }

    /// Ask for the next seconds. Whether what's here now is current.
    fn want(&self) -> bool {
        self.wanted.store((KEPT_S * self.rate) as u32, Ordering::Relaxed);
        self.kept.load(Ordering::Acquire)
    }

    /// The loudest of the repeats since this was last asked, left and right:
    /// feed `wet`.
    #[must_use]
    pub fn wet(&self) -> [f32; 2] {
        if !self.want() {
            return [0.0; 2];
        }
        [0, 1].map(|ch| f32::from_bits(self.wet[ch].0.swap(0, Ordering::Relaxed)))
    }

    /// The repeats' spectrum, both sides together, dB (0 a full-scale sine):
    /// the loudest in each bin's share of the octaves around [`bin_hz`].
    /// Feed `spectrum_wet`. Works it out here, on the reader's thread.
    #[must_use]
    pub fn spectrum(&self) -> [f32; BINS] {
        if !self.want() {
            return [SILENT_DB; BINS];
        }
        let from = self.written.load(Ordering::Acquire);
        let mut samples: Vec<f32> = (0..WINDOW)
            .map(|i| {
                let hann = 1.0 - (core::f32::consts::TAU * i as f32 / WINDOW as f32).cos();
                self.window[(from + i) % WINDOW].get() * hann
            })
            .collect();
        let mut lines = self.transform.make_output_vec();
        if self.transform.process(&mut samples, &mut lines).is_err() {
            // The buffers are the transform's own sizes: it can't refuse them.
            return [SILENT_DB; BINS];
        }
        let power = |line: usize| f64::from(lines[line.min(lines.len() - 1)].norm_sqr()) * 4.0 / (WINDOW * WINDOW) as f64;
        let line_of = |hz: f64| hz * WINDOW as f64 / self.rate;
        let half = (bin_hz(1) / bin_hz(0)).sqrt();
        core::array::from_fn(|bin| {
            let middle = line_of(bin_hz(bin));
            let (first, last) = ((middle / half).ceil() as usize, (middle * half).floor() as usize);
            let loudest = if first <= last {
                (first..=last).map(power).fold(0.0, f64::max)
            } else {
                // Down low the lines are further apart than the bins.
                let below = middle.floor();
                power(below as usize) + (power(below as usize + 1) - power(below as usize)) * (middle - below)
            };
            (10.0 * loudest.max(1e-12).log10()) as f32
        })
    }

    /// How loud what went in was `ago_ms` ago, left and right: what lights
    /// the repeat that comes that long after it. Up to ten seconds.
    #[must_use]
    pub fn input_ago(&self, ago_ms: f64) -> [f32; 2] {
        if !self.want() {
            return [0.0; 2];
        }
        let back = (ago_ms / POINT_MS).round().max(0.0) as usize;
        if back >= POINTS - 1 {
            return [0.0; 2];
        }
        // The point being written is the newest.
        let at = (self.at.load(Ordering::Acquire) + POINTS - back) % POINTS;
        [0, 1].map(|ch| self.input[at][ch].get())
    }

    /// Start a block whose input is `left` and `right`. Real-time safe.
    pub(crate) fn begin(&self, left: &[f64], right: &[f64]) -> Block<'_> {
        let wanted = self.wanted.load(Ordering::Relaxed);
        let on = wanted > 0;
        if !on {
            self.kept.store(false, Ordering::Relaxed);
        }
        if on {
            if !self.kept.load(Ordering::Relaxed) {
                for level in self.wet.iter().chain(&self.window).chain(self.input.iter().flatten()) {
                    level.set(0.0);
                }
                self.kept.store(true, Ordering::Release);
            }
            self.wanted.store(wanted.saturating_sub(left.len() as u32), Ordering::Relaxed);
            self.blocks.fetch_add(1, Ordering::Relaxed);
            let per_point = (POINT_MS * 0.001 * self.rate) as usize;
            let (mut at, mut point) = (self.at.load(Ordering::Relaxed), self.point.load(Ordering::Relaxed));
            for (l, r) in left.iter().zip(right) {
                if point >= per_point {
                    point = 0;
                    at = (at + 1) % POINTS;
                    for level in &self.input[at] {
                        level.set(0.0);
                    }
                }
                point += 1;
                for (level, x) in self.input[at].iter().zip([l, r]) {
                    let x = x.abs() as f32;
                    if x > level.get() {
                        level.set(x);
                    }
                }
            }
            self.point.store(point, Ordering::Relaxed);
            self.at.store(at, Ordering::Release);
        }
        Block {
            meters: self,
            on,
            peak: [0.0; 2],
            written: self.written.load(Ordering::Relaxed),
        }
    }
}

/// The middle of spectrum bin `bin`, Hz.
#[must_use]
pub fn bin_hz(bin: usize) -> f64 {
    20.0 * 1000.0_f64.powf(bin as f64 / (BINS - 1) as f64)
}

/// One block of the repeats, being written.
pub(crate) struct Block<'a> {
    meters: &'a Meters,
    on: bool,
    peak: [f64; 2],
    written: usize,
}

impl Block<'_> {
    #[inline]
    pub(crate) fn wet(&mut self, wet: [f64; 2]) {
        if !self.on {
            return;
        }
        for (peak, x) in self.peak.iter_mut().zip(wet) {
            *peak = peak.max(x.abs());
        }
        self.meters.window[self.written].set(((wet[0] + wet[1]) * 0.5) as f32);
        self.written = (self.written + 1) % WINDOW;
    }

    pub(crate) fn end(self) {
        if self.on {
            self.meters.written.store(self.written, Ordering::Release);
            for (level, peak) in self.meters.wet.iter().zip(self.peak) {
                level.raise(peak as f32);
            }
        }
    }
}
