//! Evaluating a curve along time without searching it every frame: a
//! [`Cursor`] remembers where in the points the last time asked fell, and
//! moves forward from there. What the engine plays and the lane draws
//! ("what is drawn is what is heard"); [`value_at`] stays the definition
//! both are tested against, bit for bit.

use crate::Point;

/// Where in a point list the last evaluation was: the index of the first
/// point after it. Moving forward is a step or two; a jump back (a loop's
/// wrap, a locate) finds its place again by a search, so a cursor is never
/// wrong, only sometimes slower. Real-time safe: no allocation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cursor {
    after: usize,
}

impl Cursor {
    /// A cursor at the curve's start.
    #[must_use]
    pub const fn new() -> Cursor {
        Cursor { after: 0 }
    }

    /// Resume from a saved [segment](Self::segment). As with a seek, the
    /// next read checks the hint against the points and the time.
    #[must_use]
    pub const fn from_segment(after: usize) -> Cursor {
        Cursor { after }
    }

    /// The index of the first point after the time last asked: which
    /// segment it was on (0 before the first point, the number of points
    /// after the last).
    #[must_use]
    pub const fn segment(&self) -> usize {
        self.after
    }

    /// Back to the start (new points, or a jump the caller knows of).
    pub fn reset(&mut self) {
        self.after = 0;
    }

    /// What `points` give at `at`: exactly [`value_at`]'s answer.
    pub fn value(&mut self, points: &[Point], at: f64) -> Option<f64> {
        self.value_in_blocks(points, at, 0.0)
    }

    /// What `points` give at `at` drawn in blocks `block` seconds long
    /// (0: exactly): exactly [`crate::value_at_in_blocks`]'s answer.
    pub fn value_in_blocks(&mut self, points: &[Point], at: f64, block: f64) -> Option<f64> {
        let mut after = self.after.min(points.len());
        if after > 0 && points[after - 1].at > at {
            // Back in time: find the place again.
            after = points.partition_point(|point| point.at <= at);
        } else {
            while after < points.len() && points[after].at <= at {
                after += 1;
            }
        }
        self.after = after;
        let before = after.checked_sub(1).map(|n| &points[n]);
        match (before, points.get(after)) {
            (None, next) => next.map(|point| point.value),
            (Some(point), None) => Some(point.value),
            (Some(a), Some(b)) => Some(crate::on_segment_in_blocks(a, b, at, block)),
        }
    }
}

/// `out[n]` set to what `points` give at `from + n * step`, through
/// `cursor`; `fallback` where there are no points. What a lane draws a
/// row of pixels with, and a player fills a block with.
pub fn fill(points: &[Point], cursor: &mut Cursor, from: f64, step: f64, fallback: f64, out: &mut [f64]) {
    for (n, value) in out.iter_mut().enumerate() {
        *value = cursor.value(points, from + n as f64 * step).unwrap_or(fallback);
    }
}
