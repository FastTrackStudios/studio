//! How much of the movement a window shows, and on what scale.

use modulation::profiles::Circuit;
use modulation::{EffectType, EngineType, WahSource};

use super::Picture;
use crate::profiles::Settings;

/// Beats in a bar: the tremolo's accent counts four too.
const BAR: f64 = 4.0;
/// Where the crest stands in a free window at the slowest rate, and how far
/// left of there at the fastest, as shares of the width. The rate's knob
/// moves it evenly between them, so a hand on the crest is a hand on the knob.
const CREST: (f64, f64) = (0.735, 0.59);
/// How many cycles in a free window's crest is.
const CREST_CYCLES: f64 = 1.25;

/// The stretch of cycles shown: `from` at the left edge, `cycles` of them.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Window {
    pub from: f64,
    pub cycles: f64,
    /// Whole bars of the song, when a note value times it.
    pub bars: Option<u32>,
    /// Where the crest the hand takes is, 0 to 1 across: the longest delay,
    /// the sharpest pitch, the quietest or the brightest moment.
    pub crest: f64,
}

impl Window {
    pub(super) fn of(picture: &Picture, rate: f64) -> Self {
        let crest = crest(picture);
        if let Some(quarters) = picture.settings.clock.quarters() {
            // As many bars as the movement comes round in: a dotted note's
            // does in three. In fewer the lines would differ each time, and
            // the light run beside them.
            let whole = |bars: u32| (f64::from(bars) * BAR / quarters + 1.0e-6).fract() < 1.0e-5;
            let bars = if quarters >= 2.6 && whole(4) {
                4
            } else if quarters > 0.9 && whole(2) {
                2
            } else if whole(1) {
                1
            } else {
                3
            };
            let cycles = f64::from(bars) * BAR / quarters;
            // Feel moves the whole pattern along the bars.
            let from = picture.ahead / quarters;
            let crest = (crest - from).rem_euclid(1.0);
            // The crest nearest to a little right of the middle.
            let mut at = (0.6f64.mul_add(cycles, -crest)).round() + crest;
            if at > cycles - 0.15 {
                at -= 1.0;
            }
            if at < 0.0 {
                at += 1.0;
            }
            return Self {
                from,
                cycles,
                bars: Some(bars),
                crest: at / cycles,
            };
        }
        let at = CREST.1.mul_add(-rate.clamp(0.0, 1.0), CREST.0);
        Self {
            from: crest - CREST_CYCLES,
            cycles: CREST_CYCLES / at,
            bars: None,
            crest: at,
        }
    }

    /// How many cycles in the place `x` (0 to 1) across the window is.
    #[must_use]
    pub fn cycles_at(&self, x: f64) -> f64 {
        x.mul_add(self.cycles, self.from)
    }

    /// The light in the window: up to two places `(x, brightness)` where the
    /// movement is at now, `cycles` into it.
    ///
    /// Whole bars come round as they are, and have one. A free window hardly
    /// ever holds whole cycles, so where one light leaves on
    /// the right and the next comes on the left, both are there for a while
    /// and trade brightness.
    #[must_use]
    pub fn lights(&self, cycles: f64) -> [(f64, f64); 2] {
        if self.bars.is_some() {
            return [(((cycles - self.from) / self.cycles).rem_euclid(1.0), 1.0), (0.0, 0.0)];
        }
        let whole = self.cycles.floor().max(1.0);
        let first = (cycles - self.from).rem_euclid(whole);
        let trade = (self.cycles - whole).max(0.12);
        let bright = |at: f64| {
            let near = if at < trade { at / trade } else { (self.cycles - at) / trade };
            near.clamp(0.0, 1.0).powf(1.5)
        };
        let second = first + whole;
        [
            (first / self.cycles, bright(first)),
            if second < self.cycles {
                (second / self.cycles, bright(second))
            } else {
                (0.0, 0.0)
            },
        ]
    }
}

/// Where in a cycle the crest is, 0 to 1.
fn crest(picture: &Picture) -> f64 {
    const STEPS: u32 = 400;
    let up = !matches!(picture.settings.circuit, Circuit::Tremolo { .. });
    let mut best = (f64::MIN, 0.0);
    for step in 0..STEPS {
        let phase = f64::from(step) / f64::from(STEPS);
        let value = match picture.settings.circuit {
            // Its teeth crowd where the delay is longest: the lowest tooth
            // is the one that moves farthest, so the shortest delay.
            Circuit::Delay { .. } | Circuit::Phaser => picture.value(0, phase, 0.0),
            // Before the accent, which differs from beat to beat.
            Circuit::Tremolo { .. } => Some(picture.gains(phase)[0]),
            Circuit::Wah { .. } => Some(picture.wah_position(phase)),
        };
        let value = value.unwrap_or(0.0) * if up { 1.0 } else { -1.0 };
        if value > best.0 + 1.0e-9 {
            best = (value, phase);
        }
    }
    best.1
}

/// What the picture's height measures.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Scale {
    /// Delay, 0 at the foot to this many ms at the top.
    Milliseconds(f64),
    /// Pitch, this many cents either way of the middle.
    Cents(f64),
    /// Gain, silence at the foot and the sound as it came at the top.
    Gain,
    /// Hz, evenly in octaves from the first to the second.
    Hertz(f64, f64),
}

impl Scale {
    pub(super) fn of(s: &Settings) -> Self {
        match s.circuit {
            Circuit::Delay {
                effect: EffectType::Chorus,
                engine,
            } => Self::Milliseconds(match engine {
                EngineType::Juno => 5.0,
                EngineType::Dimension => 8.0,
                EngineType::Ce2 => 12.0,
                EngineType::Clone => 14.0,
                EngineType::TriChorus => 15.0,
                EngineType::Scf if s.colour > 0.75 => 36.0,
                EngineType::Scf => 16.0,
                EngineType::Julia if s.colour > 0.7 => 24.0,
                EngineType::Julia => 12.0,
                EngineType::Cubic | EngineType::Bbd | EngineType::Tape | EngineType::Orbit => 20.0,
            }),
            Circuit::Delay {
                effect: EffectType::Flanger,
                ..
            } => Self::Hertz(150.0, 18_000.0),
            Circuit::Delay {
                effect: EffectType::Vibrato,
                ..
            } => Self::Cents(120.0),
            Circuit::Tremolo { .. } => Self::Gain,
            Circuit::Wah {
                source: WahSource::Envelope | WahSource::Pattern | WahSource::Both,
                ..
            } => Self::Hertz(100.0, 8_000.0),
            Circuit::Phaser => Self::Hertz(60.0, 16_000.0),
        }
    }

    /// How high `value` is, 0 at the foot and 1 at the top.
    #[must_use]
    pub fn height(self, value: f64) -> f64 {
        match self {
            Self::Milliseconds(top) => value / top,
            Self::Cents(reach) => (value / reach).mul_add(0.5, 0.5),
            Self::Gain => value,
            Self::Hertz(low, high) => (value.max(1.0) / low).ln() / (high / low).ln(),
        }
    }

    /// The value at `height`.
    #[must_use]
    pub fn at(self, height: f64) -> f64 {
        match self {
            Self::Milliseconds(top) => height * top,
            Self::Cents(reach) => (height - 0.5) * 2.0 * reach,
            Self::Gain => height,
            Self::Hertz(low, high) => low * (high / low).powf(height),
        }
    }
}
