//! A curve over time: an envelope's points, how each segment goes to the
//! next ([`Shape`], REAPER's six), and the value they give at any time
//! ([`value_at`]), and [`thin`]: which points a curve can lose and stay
//! within a tolerance. Values and pure functions, so an envelope plays the
//! same wherever it's played (a strip's fader, an item's player) and is
//! drawn as it plays.
//!
//! Its own contract, under `automation` (which re-exports it): an item's
//! player applies the item's envelopes with these, and `automation` depends
//! on `item` (an envelope's target names an item), so `item` couldn't
//! depend on `automation` for them.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod cursor;
mod maths;
mod scaling;
mod thin;

pub use self::cursor::{Cursor, fill};
pub use self::scaling::{Scaling, fader_gain, gain_fader};
pub use self::thin::thin;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// How a segment goes from a point to the next: REAPER's six.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    #[default]
    Linear,
    /// Holds the point's value to the next point.
    Square,
    /// An S: eases out and in.
    SlowStartEnd,
    /// Most of the move early.
    FastStart,
    /// Most of the move late.
    FastEnd,
    /// Bent by the point's tension: a fast start below 0, a fast end above.
    Bezier,
}

impl Shape {
    /// REAPER's point shape number (0 linear … 5 bezier).
    pub fn from_reaper(shape: i32) -> Shape {
        match shape {
            1 => Shape::Square,
            2 => Shape::SlowStartEnd,
            3 => Shape::FastStart,
            4 => Shape::FastEnd,
            5 => Shape::Bezier,
            _ => Shape::Linear,
        }
    }

    pub fn to_reaper(self) -> i32 {
        match self {
            Shape::Linear => 0,
            Shape::Square => 1,
            Shape::SlowStartEnd => 2,
            Shape::FastStart => 3,
            Shape::FastEnd => 4,
            Shape::Bezier => 5,
        }
    }

    /// How far a segment has come from its first value toward its next,
    /// `f` of the way along it (`0..=1`), bent by this shape
    /// (`EnvelopeShape::ease`).
    pub fn ease(self, f: f64, tension: f64) -> f64 {
        let f = f.clamp(0.0, 1.0);
        match self {
            Shape::Linear => f,
            Shape::Square => 0.0,
            Shape::SlowStartEnd => f * f * (3.0 - 2.0 * f),
            Shape::FastStart => 1.0 - (1.0 - f) * (1.0 - f) * (1.0 - f),
            Shape::FastEnd => f * f * f,
            Shape::Bezier => maths::powf(f, maths::powf(4.0, tension.clamp(-1.0, 1.0))),
        }
    }
}

/// One point of an envelope.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Point {
    /// Where, in seconds (an item's envelope: from the item's start).
    pub at: f64,
    pub value: f64,
    /// How the segment from here to the next goes.
    #[serde(default)]
    pub shape: Shape,
    /// For a bezier: −1 to 1.
    #[serde(default)]
    pub tension: f64,
}

impl Point {
    pub fn new(at: f64, value: f64) -> Point {
        Point {
            at,
            value,
            shape: Shape::Linear,
            tension: 0.0,
        }
    }
}

/// The value `points` (in time order) give at `at`: the first point's
/// before it, the last's after it, and between two points the first's
/// shape. Where two points share a time the later holds from there on.
/// `None` with no points (old Studio's `play.rs`, `value_at`).
pub fn value_at(points: &[Point], at: f64) -> Option<f64> {
    let after = points.partition_point(|point| point.at <= at);
    let before = after.checked_sub(1).map(|n| &points[n]);
    match (before, points.get(after)) {
        (None, next) => next.map(|point| point.value),
        (Some(point), None) => Some(point.value),
        (Some(a), Some(b)) => {
            let span = b.at - a.at;
            if span <= 0.0 {
                return Some(b.value);
            }
            let f = a.shape.ease((at - a.at) / span, a.tension);
            Some(a.value + (b.value - a.value) * f)
        }
    }
}


#[cfg(test)]
mod tests;
