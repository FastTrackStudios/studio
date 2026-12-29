//! Thinning: which points a curve can lose and still pass within a
//! tolerance of every point it had. Ramer-Douglas-Peucker on the values the
//! caller gives (already in the parameter's own space, so a tolerance of
//! 0.5 on a volume is 0.5 dB), keeping the first and last point and every
//! point whose shape isn't linear (a bend or a step is the writer's on
//! purpose). What the writer thins a pass with (automation 07) and
//! `automation.thin_points` does.

use alloc::{vec, vec::Vec};

use crate::{Point, Shape};

/// Which of `points` (in time order, values in the space the tolerance is
/// in) to keep: `true` for each kept. Between two kept points, the
/// straight line between them is within `tolerance` of every point
/// dropped there, at its time. A tolerance of 0 or less keeps everything.
#[must_use]
pub fn thin(points: &[Point], tolerance: f64) -> Vec<bool> {
    thin_by(points, tolerance, |from, to, point| {
        let span = to.at - from.at;
        let line = if span <= 0.0 {
            to.value
        } else {
            from.value + (to.value - from.value) * (point.at - from.at) / span
        };
        (point.value - line).abs()
    })
}

/// As [`thin`], where the curve isn't straight in the space the tolerance
/// is in: `off(from, to, point)` says how far `point` is from the curve
/// that joins `from` and `to`.
#[must_use]
pub fn thin_by(points: &[Point], tolerance: f64, off: impl Fn(&Point, &Point, &Point) -> f64) -> Vec<bool> {
    let mut keep = vec![tolerance <= 0.0; points.len()];
    if points.len() <= 2 || tolerance <= 0.0 {
        return vec![true; points.len()];
    }
    keep[0] = true;
    keep[points.len() - 1] = true;
    for (n, point) in points.iter().enumerate() {
        if point.shape != Shape::Linear && n + 1 < points.len() {
            // A shaped segment starts here and ends at the next: both stay.
            keep[n] = true;
            keep[n + 1] = true;
        }
    }
    // Every stretch between two points already kept is thinned on its own.
    let anchors: Vec<usize> = (0..points.len()).filter(|n| keep[*n]).collect();
    let mut stack: Vec<(usize, usize)> = anchors.windows(2).map(|pair| (pair[0], pair[1])).collect();
    while let Some((first, last)) = stack.pop() {
        if last <= first + 1 {
            continue;
        }
        let (a, b) = (&points[first], &points[last]);
        let (mut far, mut distance) = (first, 0.0);
        for (n, point) in points.iter().enumerate().take(last).skip(first + 1) {
            let away = off(a, b, point);
            if away > distance {
                (far, distance) = (n, away);
            }
        }
        if distance > tolerance {
            keep[far] = true;
            stack.push((first, far));
            stack.push((far, last));
        }
    }
    keep
}
