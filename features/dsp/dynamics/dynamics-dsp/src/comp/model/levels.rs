//! Levels beside the gain cell: where the wet signal and a dry one beside
//! it sit, the program level an automatic threshold follows, and what a
//! panel hears of the key. Each costs one test a frame while unused.

use super::db_gain;

/// The program level a threshold is set against, dBFS (mean square of the
/// louder channel): a program there plays the same with the automatic
/// threshold on or off.
pub const PROGRAM_DB: f64 = -18.0;
/// Quieter than this the program is a gap, and the average waits. Louder
/// than the other, it is no sound at all (nor is what isn't a number), and
/// would never be averaged away.
const HEARD: core::ops::Range<f64> = 1e-6..1e6;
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

    /// The wet signal's and the dry one's.
    fn gains(&self) -> [[f64; 2]; 2] {
        [balance(self.wet_pan), balance(self.dry_pan).map(|gain| gain * self.dry_gain)]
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
    /// Stays at `gain` until it's aimed.
    #[must_use]
    pub const fn resting_at(gain: f64) -> Self {
        Self {
            now: gain,
            to: gain,
            coeff: 1.0,
        }
    }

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
    #[inline]
    #[must_use]
    pub fn rests_at(&self, gain: f64) -> bool {
        self.now == gain && self.to == gain
    }

    #[inline]
    #[must_use]
    pub fn is_moving(&self) -> bool {
        self.now != self.to
    }

    #[inline]
    #[must_use]
    pub const fn now(&self) -> f64 {
        self.now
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

/// Two gains on a stereo frame, on left and right or on mid and side, each
/// on its way to where it was set. Kept as what each side gives itself and
/// the other, so going from one pair to the other glides like a gain does.
#[derive(Debug, Clone, Copy)]
pub struct Pan {
    left: Glide,
    right: Glide,
    /// From each side to the other: nothing on left and right.
    cross: Glide,
}

impl Pan {
    #[must_use]
    pub fn at(gains: [f64; 2], mid_side: bool, rate: f64) -> Self {
        let [left, right, cross] = Self::matrix(gains, mid_side).map(|gain| Glide::at(gain, rate));
        Self { left, right, cross }
    }

    fn matrix([a, b]: [f64; 2], mid_side: bool) -> [f64; 3] {
        if mid_side {
            let own = f64::midpoint(a, b);
            [own, own, 0.5 * (a - b)]
        } else {
            [a, b, 0.0]
        }
    }

    pub fn aim(&mut self, gains: [f64; 2], mid_side: bool, rate: f64) {
        let [left, right, cross] = Self::matrix(gains, mid_side);
        self.left.aim(left, rate);
        self.right.aim(right, rate);
        self.cross.aim(cross, rate);
    }

    pub fn snap(&mut self) {
        self.left.snap();
        self.right.snap();
        self.cross.snap();
    }

    /// Whether it stays at one gain, the same for both sides.
    #[must_use]
    pub fn rests_at(&self, gain: f64) -> bool {
        self.left.rests_at(gain) && self.right.rests_at(gain) && self.cross.rests_at(0.0)
    }

    #[inline]
    pub fn step(&mut self, [left, right]: [f64; 2]) -> [f64; 2] {
        let (own_left, own_right, cross) = (self.left.step(), self.right.step(), self.cross.step());
        [left * own_left + right * cross, right * own_right + left * cross]
    }
}

/// [`Parallel`], playing.
#[derive(Debug, Clone)]
pub(super) struct ParallelMix {
    wet: Pan,
    dry: Pan,
    idle: bool,
}

impl ParallelMix {
    pub(super) fn new(parallel: Parallel, rate: f64) -> Self {
        let [wet, dry] = parallel.gains().map(|gains| Pan::at(gains, parallel.mid_side, rate));
        let mut mix = Self { wet, dry, idle: true };
        mix.settle();
        mix
    }

    fn settle(&mut self) {
        self.idle = self.wet.rests_at(1.0) && self.dry.rests_at(0.0);
    }

    pub(super) fn aim(&mut self, parallel: Parallel, rate: f64) {
        let [wet, dry] = parallel.gains();
        self.wet.aim(wet, parallel.mid_side, rate);
        self.dry.aim(dry, parallel.mid_side, rate);
        self.settle();
    }

    pub(super) fn snap(&mut self) {
        self.wet.snap();
        self.dry.snap();
        self.settle();
    }

    #[inline]
    pub(super) const fn is_idle(&self) -> bool {
        self.idle
    }

    #[inline(always)]
    pub(super) fn mix(&mut self, wet: [f64; 2], dry: [f64; 2]) -> [f64; 2] {
        if self.idle { wet } else { self.placed(wet, dry) }
    }

    #[inline(never)]
    fn placed(&mut self, wet: [f64; 2], dry: [f64; 2]) -> [f64; 2] {
        let (wet, dry) = (self.wet.step(wet), self.dry.step(dry));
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
        if on && HEARD.contains(&square) {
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
            if !on && self.offset_db == 0.0 {
                // Switched on again, it follows what plays then.
                self.reset();
                return 0.0;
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
