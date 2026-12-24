//! The gate after the tail: the reverb sounds while something plays and for
//! a hold after it stops, then shuts.
//!
//! It needs no threshold. Something plays while the input is within 12 dB of
//! its own recent peak (which falls 20 dB a second) and above −60 dBFS, so a
//! quiet passage opens it as a loud one does, and a drum's own ring doesn't
//! hold it open.

use dsp_core::num;

/// Under this nothing plays.
const FLOOR: f64 = 1e-3;
/// How far under the recent peak still counts as playing (−12 dB).
const UNDER_PEAK: f64 = 0.25;
/// How fast the peak falls, s for 60 dB.
const PEAK_FALLS_S: f64 = 3.0;
/// How long the level takes to fall 60 dB after a sound: it rides over a
/// low note's zero crossings.
const LEVEL_FALLS_S: f64 = 0.1;
/// The gain's time constants, opening and shutting, s.
const OPENS_S: f64 = 0.001;
const SHUTS_S: f64 = 0.015;

pub struct Gate {
    on: bool,
    /// How long it stays open after the last sound, frames.
    hold: usize,
    level: f64,
    peak: f64,
    /// Frames it stays open for.
    left: usize,
    gain: f64,
    level_falls: f64,
    peak_falls: f64,
    opens: f64,
    shuts: f64,
}

impl Default for Gate {
    fn default() -> Self {
        Self::new()
    }
}

impl Gate {
    #[must_use]
    pub fn new() -> Self {
        let mut gate = Self {
            on: false,
            hold: 0,
            level: 0.0,
            peak: 0.0,
            left: 0,
            gain: 1.0,
            level_falls: 0.0,
            peak_falls: 0.0,
            opens: 0.0,
            shuts: 0.0,
        };
        gate.set_sample_rate(48_000.0);
        gate
    }

    pub fn set_sample_rate(&mut self, sample_rate: f64) {
        let falls_60_db = |s: f64| 10.0_f64.powf(-3.0 / (s * sample_rate));
        let one_pole = |s: f64| (-1.0 / (s * sample_rate)).exp();
        self.level_falls = falls_60_db(LEVEL_FALLS_S);
        self.peak_falls = falls_60_db(PEAK_FALLS_S);
        self.opens = one_pole(OPENS_S);
        self.shuts = one_pole(SHUTS_S);
    }

    /// Whether it gates, and how long it holds after the last sound, s.
    pub fn set(&mut self, on: bool, hold_s: f64, sample_rate: f64) {
        self.on = on;
        self.hold = num::f64_to_index((hold_s * sample_rate).max(1.0));
        self.left = self.left.min(self.hold);
    }

    pub const fn reset(&mut self) {
        self.level = 0.0;
        self.peak = 0.0;
        self.left = 0;
        self.gain = if self.on { 0.0 } else { 1.0 };
    }

    /// The reverb's gain now, the dry input at `level`.
    #[inline]
    pub fn tick(&mut self, level: f64) -> f64 {
        if !self.on && self.gain >= 1.0 {
            return 1.0;
        }
        self.follow(level)
    }

    fn follow(&mut self, level: f64) -> f64 {
        self.level = level.max(self.level * self.level_falls);
        self.peak = self.level.max(self.peak * self.peak_falls);
        if self.level > FLOOR && self.level > self.peak * UNDER_PEAK {
            self.left = self.hold;
        } else {
            self.left = self.left.saturating_sub(1);
        }
        let (goal, pole) = if !self.on || self.left > 0 {
            (1.0, self.opens)
        } else {
            (0.0, self.shuts)
        };
        self.gain = pole.mul_add(self.gain - goal, goal);
        // Land, so it is really shut and really open.
        if (self.gain - goal).abs() < 1e-5 {
            self.gain = goal;
        }
        self.gain
    }
}
