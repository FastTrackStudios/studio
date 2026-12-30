//! Every point gesture as a pure function: where the pointer is (seconds
//! along, height 0 to 1 up the lane) and what it does, in, an action out.

use automation::{AutomationAction, Envelope, PointId, PointSet};
use curve::Point;

use crate::Scale;

/// What a pointer gesture is in a lane: its view and its rules.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    /// Seconds a pixel.
    pub per_pixel: f64,
    /// The lane's height in pixels.
    pub height: f64,
    /// The grid's spacing in seconds, when snapping.
    pub grid: Option<f64>,
}

/// How near the pointer must be to a point to take it: 6 pixels.
pub const REACH: f64 = 6.0;

/// The point under the pointer at `at` seconds and `height` (0 to 1), the
/// nearest within [`REACH`] pixels.
#[must_use]
pub fn point_at(envelope: &Envelope, view: &View, at: f64, height: f64) -> Option<PointId> {
    let scale = Scale::of(&envelope.target);
    envelope
        .identified()
        .map(|(id, point)| {
            let dx = (point.at - at) / view.per_pixel;
            let dy = (scale.height(point.value) - height) * view.height;
            (id, dx.hypot(dy))
        })
        .filter(|(_, distance)| *distance <= REACH)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(id, _)| id)
}

/// `at` on the grid when there is one (and `fine` isn't held).
fn snapped(at: f64, view: &View, fine: bool) -> f64 {
    match view.grid.filter(|grid| *grid > 0.0 && !fine) {
        Some(grid) => (at / grid).round() * grid,
        None => at,
    }
    .max(0.0)
}

/// The value at `height`, on the parameter's steps when it has them (a
/// mute, a choice): `steps` positions across the range.
fn stepped(envelope: &Envelope, height: f64, steps: Option<u32>) -> f64 {
    let value = Scale::of(&envelope.target).value(height);
    match steps.filter(|steps| *steps > 1) {
        Some(steps) => {
            let (low, high) = automation::range(&envelope.target);
            let last = f64::from(steps - 1);
            low + ((value - low) / (high - low) * last).round() / last * (high - low)
        }
        None => value,
    }
}

/// A click on the lane: a point added there (on the grid, the curve's
/// default shape).
#[must_use]
pub fn add(envelope: &Envelope, view: &View, at: f64, height: f64, steps: Option<u32>, fine: bool) -> AutomationAction {
    let point = Point {
        shape: envelope.default_shape,
        ..Point::new(snapped(at, view, fine), stepped(envelope, height, steps))
    };
    AutomationAction::AddPoint { id: envelope.id, point }
}

/// A point dragged to `at` and `height`: moved by its id, its shape and
/// tension kept; `None` when it didn't move.
#[must_use]
pub fn drag(
    envelope: &Envelope,
    view: &View,
    point: PointId,
    at: f64,
    height: f64,
    steps: Option<u32>,
    fine: bool,
) -> Option<AutomationAction> {
    let index = envelope.index_of(point)?;
    let old = envelope.points[index];
    // Back at its own height, the value is its own (not a round trip's
    // last bit through the lane's scale).
    let same = (Scale::of(&envelope.target).height(old.value) - height).abs() < 1e-9;
    let value = if same { old.value } else { stepped(envelope, height, steps) };
    let to = Point {
        at: snapped(at, view, fine),
        value,
        ..old
    };
    (to != old).then_some(AutomationAction::MovePoint {
        id: envelope.id,
        point,
        to,
    })
}

/// An alt-click on a point: it's deleted.
#[must_use]
pub fn delete(envelope: &Envelope, point: PointId) -> Option<AutomationAction> {
    envelope
        .index_of(point)
        .map(|_| AutomationAction::DeletePoint { id: envelope.id, point })
}

/// A marquee from `(at, height)` to `(to, to_height)`: the points inside.
#[must_use]
pub fn marquee(envelope: &Envelope, (at, height): (f64, f64), (to, to_height): (f64, f64)) -> Vec<PointId> {
    let scale = Scale::of(&envelope.target);
    let (t0, t1) = (at.min(to), at.max(to));
    let (h0, h1) = (height.min(to_height), height.max(to_height));
    envelope
        .identified()
        .filter(|(_, point)| (t0..=t1).contains(&point.at) && (h0..=h1).contains(&scale.height(point.value)))
        .map(|(id, _)| id)
        .collect()
}

/// A selection dragged by `seconds` and `heights` (of the lane): one
/// move of them all, its value change in the parameter's space at the
/// height of the first selected point.
#[must_use]
pub fn drag_selection(envelope: &Envelope, selected: &[PointId], seconds: f64, heights: f64) -> Option<AutomationAction> {
    let first = selected.iter().find_map(|id| envelope.index_of(*id))?;
    let scale = Scale::of(&envelope.target);
    let from = envelope.points[first].value;
    let to = scale.value(scale.height(from) + heights);
    let by_value = automation::edits::to_space(&envelope.target, to) - automation::edits::to_space(&envelope.target, from);
    let set = PointSet {
        envelope: envelope.id,
        ids: selected.to_vec(),
    };
    Some(AutomationAction::MovePoints {
        set,
        by_time: seconds,
        by_value,
    })
}

/// The pencil: the path drawn (`(seconds, height)`, in the order drawn),
/// written over its span, thinned to within `tolerance` (in the
/// parameter's space: dB on a gain) by `curve::thin`.
#[must_use]
pub fn pencil(envelope: &Envelope, path: &[(f64, f64)], tolerance: f64) -> Option<AutomationAction> {
    let scale = Scale::of(&envelope.target);
    let mut points: Vec<Point> = path
        .iter()
        .map(|&(at, height)| Point::new(at.max(0.0), scale.value(height)))
        .collect();
    points.sort_by(|a, b| a.at.total_cmp(&b.at));
    pencil_values(envelope, points, Some(tolerance))
}

/// A host with its own taper and clock has already converted the samples.
/// Preserve every grid line when snapped. Free strokes are thinned against
/// the envelope's playback interpolation.
pub fn pencil_values(envelope: &Envelope, points: Vec<Point>, tolerance: Option<f64>) -> Option<AutomationAction> {
    if points.is_empty() {
        return None;
    }
    let Some(tolerance) = tolerance else {
        return Some(AutomationAction::WritePoints { id: envelope.id, points });
    };
    let keep = automation::edits::thinned(envelope, &points, tolerance);
    let points = points
        .into_iter()
        .zip(keep)
        .filter(|(_, kept)| *kept)
        .map(|(point, _)| point)
        .collect();
    Some(AutomationAction::WritePoints { id: envelope.id, points })
}
