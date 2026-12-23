//! Levels beside the gain cell: where the wet signal and a dry one beside
//! it sit, the program level an automatic threshold follows, and what a
//! panel hears of the key. Each costs one test a frame while unused.

use super::db_gain;

/// The program level a threshold is set against, dBFS (mean square of the
/// louder channel): a program there plays the same with the automatic
/// threshold on or off.
pub const PROGRAM_DB: f64 = -18.0;
/// Quieter than this the program is a gap, and the average waits.
const GATE: f64 = 1e-6;
/// How long the program level looks back.
const PROGRAM_SECONDS: f64 = 3.0;
/// Frames between moves of the automatic threshold.
const EVERY: u32 = 32;

/// `pan` as two gains: the middle is unity on both, each end silences the
/// other side.
#[must_use]
pub fn balance(pan: f64) -> [f64; 2] {
    [1.0 - pan.clamp(0.0, 1.0), 1.0 + pan.clamp(-1.0, 0.0)]
}

/// Two gains on a stereo frame: on left and right, or on mid and side.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub gains: [f64; 2],
    pub mid_side: bool,
}

impl Place {
    #[inline]
    #[must_use]
    pub fn of(self, [left, right]: [f64; 2]) -> [f64; 2] {
        let [a, b] = self.gains;
        if self.mid_side {
            let (mid, side) = (0.5 * (left + right) * a, 0.5 * (left - right) * b);
            [mid + side, mid - side]
        } else {
            [left * a, right * b]
        }
    }
}

/// The wet signal's place, and a dry signal added to it before the mix.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Parallel {
    /// `-1.0..=1.0`, by [`balance`].
    pub wet_pan: f64,
    /// Linear; `0.0` adds nothing.
    pub dry_gain: f64,
    pub dry_pan: f64,
    /// The pans balance mid and side instead of left and right.
    pub mid_side: bool,
}

impl Parallel {
    /// The wet signal in the middle, alone.
    pub const NONE: Self = Self {
        wet_pan: 0.0,
        dry_gain: 0.0,
        dry_pan: 0.0,
        mid_side: false,
    };

    #[must_use]
    pub fn is_none(&self) -> bool {
        self.wet_pan == 0.0 && self.dry_gain == 0.0
    }

    pub(super) fn is_valid(&self) -> bool {
        [self.wet_pan, self.dry_pan].iter().all(|pan| (-1.0..=1.0).contains(pan)) && (0.0..=100.0).contains(&self.dry_gain)
    }

    fn gains(&self) -> [f64; 4] {
        let ([wet_a, wet_b], [dry_a, dry_b]) = (balance(self.wet_pan), balance(self.dry_pan));
        [wet_a, wet_b, dry_a * self.dry_gain, dry_b * self.dry_gain]
    }
}

/// A gain on its way to where it was set, over about 10 ms.
#[derive(Debug, Clone, Copy)]
pub struct Glide {
    now: f64,
    to: f64,
    coeff: f64,
}

impl Glide {
    #[must_use]
    pub fn at(gain: f64, rate: f64) -> Self {
        let mut glide = Self {
            now: gain,
            to: gain,
            coeff: 1.0,
        };
        glide.aim(gain, rate);
        glide
    }

    pub fn aim(&mut self, gain: f64, rate: f64) {
        self.to = gain;
        self.coeff = 1.0 - (-1.0 / (rate * 0.01).max(1.0)).exp();
    }

    pub fn snap(&mut self) {
        self.now = self.to;
    }

    /// Whether it stays at `gain`.
    #[must_use]
    pub fn rests_at(&self, gain: f64) -> bool {
        self.now == gain && self.to == gain
    }

    #[inline]
    pub fn step(&mut self) -> f64 {
        if self.now != self.to {
            self.now += (self.to - self.now) * self.coeff;
            if (self.now - self.to).abs() < 1e-7 {
                self.now = self.to;
            }
        }
        self.now
    }
}

/// [`Parallel`], playing.
#[derive(Debug, Clone)]
pub(super) struct ParallelMix {
    gains: [Glide; 4],
    mid_side: bool,
    idle: bool,
}

const ALONE: [f64; 4] = [1.0, 1.0, 0.0, 0.0];

impl ParallelMix {
    pub(super) fn new(parallel: Parallel, rate: f64) -> Self {
        let mut mix = Self {
            gains: parallel.gains().map(|gain| Glide::at(gain, rate)),
            mid_side: parallel.mid_side,
            idle: true,
        };
        mix.settle();
        mix
    }

    fn settle(&mut self) {
        self.idle = self.gains.iter().zip(ALONE).all(|(glide, rest)| glide.rests_at(rest));
    }

    pub(super) fn aim(&mut self, parallel: Parallel, rate: f64) {
        for (glide, gain) in self.gains.iter_mut().zip(parallel.gains()) {
            glide.aim(gain, rate);
        }
        self.mid_side = parallel.mid_side;
        self.settle();
    }

    pub(super) fn snap(&mut self) {
        for glide in &mut self.gains {
            glide.snap();
        }
        self.settle();
    }

    #[inline]
    pub(super) const fn is_idle(&self) -> bool {
        self.idle
    }

    #[inline]
    pub(super) fn mix(&mut self, wet: [f64; 2], dry: [f64; 2]) -> [f64; 2] {
        if self.idle {
            return wet;
        }
        let [wet_a, wet_b, dry_a, dry_b] = self.gains.each_mut().map(Glide::step);
        let place = |gains, frame| {
            Place {
                gains,
                mid_side: self.mid_side,
            }
            .of(frame)
        };
        let (wet, dry) = (place([wet_a, wet_b], wet), place([dry_a, dry_b], dry));
        self.settle();
        [wet[0] + dry[0], wet[1] + dry[1]]
    }
}

/// The program's long-term level, and the threshold's move that follows it.
#[derive(Debug, Clone)]
pub(super) struct Program {
    rate: f64,
    square: f64,
    /// Frames heard, up to the window: the average is young until then.
    heard: f64,
    wait: u32,
    offset_db: f64,
}

impl Program {
    pub(super) fn new(rate: f64) -> Self {
        let mut program = Self {
            rate,
            square: 0.0,
            heard: 0.0,
            wait: 0,
            offset_db: 0.0,
        };
        program.reset();
        program
    }

    pub(super) fn set_rate(&mut self, rate: f64) {
        if self.rate != rate {
            self.heard *= rate / self.rate;
            self.rate = rate;
        }
    }

    pub(super) fn reset(&mut self) {
        self.square = db_gain(2.0 * PROGRAM_DB);
        // As if the reference had played for a moment: no lurch at the start.
        self.heard = 0.1 * self.rate;
        self.wait = 0;
        self.offset_db = 0.0;
    }

    pub(super) const fn current_db(&self) -> f64 {
        self.offset_db
    }

    /// The threshold's move after one more frame with its key at `level`.
    #[inline]
    pub(super) fn offset_db(&mut self, on: bool, level: f64) -> f64 {
        if !on && self.offset_db == 0.0 {
            return 0.0;
        }
        let square = level * level;
        if on && square > GATE {
            self.heard = (self.heard + 1.0).min(PROGRAM_SECONDS * self.rate);
            self.square += (square - self.square) / self.heard;
        }
        if self.wait == 0 {
            self.wait = EVERY;
            let to = if on { 10.0 * self.square.log10() - PROGRAM_DB } else { 0.0 };
            // 30 ms, in steps of `EVERY` frames.
            self.offset_db += (to - self.offset_db) * (f64::from(EVERY) / (0.03 * self.rate)).min(1.0);
            if (self.offset_db - to).abs() < 1e-3 {
                self.offset_db = to;
            }
        }
        self.wait -= 1;
        self.offset_db
    }
}

/// The key, kept for a panel while one looks.
#[derive(Debug, Clone)]
pub(super) struct KeyTap {
    on: bool,
    kept: Vec<f32>,
    every: usize,
    count: usize,
}

impl KeyTap {
    pub(super) fn new(max_frames: usize) -> Self {
        Self {
            on: false,
            kept: Vec::with_capacity(max_frames),
            every: 1,
            count: 0,
        }
    }

    pub(super) fn listen(&mut self, on: bool, every: usize) {
        self.on = on;
        self.kept.clear();
        self.every = every.max(1);
        self.count = 0;
    }

    pub(super) fn heard(&self) -> &[f32] {
        &self.kept
    }

    #[inline]
    pub(super) fn hear(&mut self, [left, right]: [f64; 2]) {
        if !self.on {
            return;
        }
        self.count += 1;
        if self.count >= self.every {
            self.count = 0;
            // Within what was reserved: a longer block keeps its start.
            if self.kept.len() < self.kept.capacity() {
                self.kept.push(f64::midpoint(left, right) as f32);
            }
        }
    }
}
