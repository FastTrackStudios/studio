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
mod wave;

pub use self::cursor::{Cursor, fill};
pub use self::scaling::{Scaling, fader_gain, gain_fader};
pub use self::thin::{thin, thin_by};
pub use self::wave::Wave;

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
    /// Bent by the point's tension: a fast start below 0, a fast end above
    /// (see [`bezier`]).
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
            Shape::Bezier => bezier(f, tension),
        }
    }
}

/// How many straight pieces REAPER draws a bezier segment with: evenly
/// spaced along the curve's own parameter.
pub const BEZIER_PIECES: u32 = 256;

impl Shape {
    /// Whether a strip's fader draws this shape in blocks
    /// ([`value_at_in_blocks`]): slow start/end, fast start and fast end.
    /// Linear and square are straight already; a bezier is its own pieces.
    #[must_use]
    pub fn drawn_in_blocks(self) -> bool {
        matches!(self, Shape::SlowStartEnd | Shape::FastStart | Shape::FastEnd)
    }
}

/// The segment from `a` to `b` at `at`, exactly.
fn on_segment(a: &Point, b: &Point, at: f64) -> f64 {
    let span = b.at - a.at;
    if span <= 0.0 {
        return b.value;
    }
    a.value + (b.value - a.value) * a.shape.ease((at - a.at) / span, a.tension)
}

/// How long before a square segment's end a strip's fader ramps to the next
/// point's value, seconds: REAPER 7 draws the step as a straight line over
/// the 192 frames before it at 48 kHz (volume and pan, on the 512-frame grid,
/// to 4e-8). A step between two frames is ramped to its exact time here;
/// REAPER's lands within a frame of it (3.8e-4 apart inside the ramp).
pub const STEP_RAMP_SECONDS: f64 = 0.004;

/// The segment from `a` to `b` at `at`, as a strip's fader plays it with
/// blocks `block` seconds long (0: exactly, and no ramp into a square's
/// step): a shape [`drawn_in_blocks`](Shape::drawn_in_blocks)
/// is a straight line through each block, from its value where the block
/// (or the segment) starts to its value where the block (or the segment)
/// ends, blocks counted from time 0. REAPER 7 plays a track's envelopes so:
/// exact at every 512th frame from the start, straight between (measured on
/// a slow start/end, a fast start and a fast end over 1 s, 3 s, and from
/// 0.3 s). Every other shape, and `block` 0, exactly.
fn on_segment_in_blocks(a: &Point, b: &Point, at: f64, block: f64) -> f64 {
    // A square's step, ramped into over the frames before it.
    if block > 0.0 && a.shape == Shape::Square && b.at > a.at {
        let ramp = STEP_RAMP_SECONDS.min(b.at - a.at);
        let from = b.at - ramp;
        if at > from {
            return a.value + (b.value - a.value) * (at - from) / ramp;
        }
        return a.value;
    }
    if block <= 0.0 || !a.shape.drawn_in_blocks() || b.at <= a.at {
        return on_segment(a, b, at);
    }
    let q = at / block;
    // Flooring with no `floor` (no_std): truncate, then step back below 0.
    let whole = q as i64 as f64;
    let n = if whole > q { whole - 1.0 } else { whole };
    let (lo, hi) = ((n * block).max(a.at), ((n + 1.0) * block).min(b.at));
    if hi <= lo {
        return on_segment(a, b, at);
    }
    let (from, to) = (on_segment(a, b, lo), on_segment(a, b, hi));
    from + (to - from) * (at - lo) / (hi - lo)
}

/// [`value_at`], each segment drawn as a strip's fader draws it in blocks
/// `block` seconds long ([`on_segment_in_blocks`]).
pub fn value_at_in_blocks(points: &[Point], at: f64, block: f64) -> Option<f64> {
    let after = points.partition_point(|point| point.at <= at);
    let before = after.checked_sub(1).map(|n| &points[n]);
    match (before, points.get(after)) {
        (None, next) => next.map(|point| point.value),
        (Some(point), None) => Some(point.value),
        (Some(a), Some(b)) => Some(on_segment_in_blocks(a, b, at, block)),
    }
}

/// A bezier segment's progress `f` of the way along it, as REAPER 7 plays
/// it: the cubic from (0, 0) to (1, 1), time along x, whose control points
/// the tension `t` places at (¼ + ¾t, ⅛(1 − t)) and (¾ + ¼t, ⅞(1 − t)) for
/// a tension of 0 or more, and mirrored for less, (¼(1 + t), ⅛ − ⅞t) and
/// (¾(1 + t), ⅞ − ⅛t); drawn as [`BEZIER_PIECES`] straight pieces between
/// points evenly spaced along the curve. Measured from REAPER's renders of
/// a pan envelope at eleven tensions from −1 to 1 and other values and
/// directions (the progress is the tension's alone): within 1e-6 at
/// tensions up to ±0.5, its renders' own precision.
pub fn bezier(f: f64, tension: f64) -> f64 {
    let t = if tension.is_nan() { 0.0 } else { tension.clamp(-1.0, 1.0) };
    let (x1, y1, x2, y2) = if t >= 0.0 {
        (0.25 + 0.75 * t, 0.125 * (1.0 - t), 0.75 + 0.25 * t, 0.875 * (1.0 - t))
    } else {
        (0.25 * (1.0 + t), 0.125 - 0.875 * t, 0.75 * (1.0 + t), 0.875 - 0.125 * t)
    };
    let cubic = |s: f64, c1: f64, c2: f64| {
        let r = 1.0 - s;
        3.0 * r * r * s * c1 + 3.0 * r * s * s * c2 + s * s * s
    };
    let f = f.clamp(0.0, 1.0);
    let pieces = f64::from(BEZIER_PIECES);
    let at = |k: u32| cubic(f64::from(k) / pieces, x1, x2);
    // The piece holding `f`: x rises along the curve, so a bisection over
    // its points finds it.
    let (mut lo, mut hi) = (0_u32, BEZIER_PIECES);
    while hi - lo > 1 {
        let mid = (lo + hi) / 2;
        if at(mid) <= f { lo = mid } else { hi = mid }
    }
    let (xa, xb) = (at(lo), at(hi));
    let (ya, yb) = (cubic(f64::from(lo) / pieces, y1, y2), cubic(f64::from(hi) / pieces, y1, y2));
    if xb <= xa {
        return yb;
    }
    ya + (yb - ya) * (f - xa) / (xb - xa)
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
