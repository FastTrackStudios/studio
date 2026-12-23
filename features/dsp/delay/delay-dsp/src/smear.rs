//! The smear of the delay's own diffusion control: eight all-pass filters in
//! a row, each `(z^-d - g) / (1 - g z^-d)`, so it moves a repeat about in
//! time and leaves the level of every frequency alone. That lets it sit in
//! the loop at any feedback. (The chain's older [`crate::modulation::Diffuser`]
//! boosts what it smears, and keeps that sound.)
//!
//! Its lengths are whole samples: reading between them would dull it. A
//! new size is crossfaded to, so a dragged one doesn't step. What the
//! lines held before it was last let go ([`Smear::forget`]) is never heard.
//! Allocates only when made or when the rate changes.

use dsp_core::audio::delay_line::DelayLine;
use dsp_core::num;

const STAGES: usize = 8;
const G: f64 = 0.6;
/// The stages' lengths at size 1, ms, each side its own.
const LENGTHS_MS: [[f64; STAGES]; 2] = [
    [132.4, 114.7, 93.0, 78.0, 58.7, 46.0, 33.6, 23.1],
    [132.1, 114.5, 92.8, 77.7, 58.5, 45.8, 33.3, 22.9],
];
/// How long a new size, and a sound arriving, fade in for, ms.
const FADE_MS: f64 = 20.0;
/// As good as written forever: the lines are clear.
const CLEAR: f64 = 1e15;

pub struct Smear {
    lines: [DelayLine; STAGES],
    /// The stages' lengths at size 1, samples.
    lengths: [f64; STAGES],
    /// The size faded from, the one faded to, and the one asked for.
    from: f64,
    to: f64,
    wanted: f64,
    /// How far from one to the other, and one sample's share.
    fade: f64,
    step: f64,
    /// Samples written since the lines held something old.
    written: f64,
}

/// A size's share of the longest: a tenth at 0.
fn share(size: f64) -> f64 {
    0.9_f64.mul_add(size.clamp(0.0, 1.0), 0.1)
}

impl Smear {
    #[must_use]
    pub fn new(right: bool, rate: f64) -> Smear {
        let lengths = LENGTHS_MS[usize::from(right)].map(|ms| ms * 0.001 * rate);
        Smear {
            lines: lengths.map(|length| DelayLine::new(num::f64_to_index(length).saturating_add(8))),
            lengths,
            from: 0.5,
            to: 0.5,
            wanted: 0.5,
            fade: 1.0,
            step: 1.0 / (FADE_MS * 0.001 * rate),
            written: CLEAR,
        }
    }

    /// Fade to `size` (0 to 1), or be there at once if nothing sounds.
    pub fn set_size(&mut self, size: f64, sounding: bool) {
        self.wanted = size;
        if !sounding {
            self.jump();
        }
    }

    fn jump(&mut self) {
        (self.from, self.to, self.fade) = (self.wanted, self.wanted, 1.0);
    }

    #[inline]
    pub fn tick(&mut self, x: f64) -> f64 {
        if self.fade < 1.0 {
            self.fade = (self.fade + self.step).min(1.0);
        } else if self.wanted != self.to {
            (self.from, self.to, self.fade) = (self.to, self.wanted, 0.0);
        }
        let (from, to, fade, written) = (share(self.from), share(self.to), self.fade, self.written);
        let read = |line: &DelayLine, at: f64| {
            let at = at.round().max(1.0);
            if at > written { 0.0 } else { line.read(num::f64_to_index(at)) }
        };
        // A tone that's already sounding fades in, or its start would click
        // as it comes out of each stage.
        let mut y = x * (written * self.step).min(1.0);
        for (line, length) in self.lines.iter_mut().zip(self.lengths) {
            let mut late = read(line, length * to);
            if fade < 1.0 {
                let old = read(line, length * from);
                late = fade.mul_add(late - old, old);
            }
            let out = (-G).mul_add(y, late);
            line.write(G.mul_add(out, y));
            y = out;
        }
        self.written += 1.0;
        y
    }

    /// What the lines hold isn't to be heard again.
    pub fn forget(&mut self) {
        self.written = 0.0;
        self.jump();
    }

    pub fn reset(&mut self) {
        for line in &mut self.lines {
            line.clear();
        }
        self.written = CLEAR;
        self.jump();
    }
}
