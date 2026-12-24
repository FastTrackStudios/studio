//! A fade's shape by hand: its curve dragged, and the shapes stepped
//! through. A curve here is as it sounds, below 0 holding the fade up and
//! above 0 pulling it down; a fade out keeps it the other way round.

use item::{Fade, FadeEnd, FadeShape, Item, ItemAction};

use super::ItemEdge;

/// The shapes a click steps through, each sounding unlike the others.
const STEPS: [(FadeShape, f64); 8] = [
    (FadeShape::Linear, 0.0),
    (FadeShape::FastStart, 0.0),
    (FadeShape::FastEnd, 1.0),
    (FadeShape::FastStartSteep, -1.0),
    (FadeShape::FastEndSteep, 1.0),
    (FadeShape::SlowStartEnd, 0.0),
    (FadeShape::SlowStartEndSteep, 0.0),
    (FadeShape::EqualPower, 0.0),
];

/// `item`'s fade at `edge`.
#[must_use]
pub fn at(item: &Item, edge: ItemEdge) -> Fade {
    match edge {
        ItemEdge::Start => item.fade_in,
        ItemEdge::End => item.fade_out,
    }
}

/// A curve as it's kept from as it sounds, or back.
#[must_use]
pub fn turned(edge: ItemEdge, curve: f64) -> f64 {
    match edge {
        ItemEdge::Start => curve,
        ItemEdge::End => -curve,
    }
}

/// The shape and curve a drag to `curve` gives: a shape that doesn't bend
/// that way becomes the straight one, which does.
#[must_use]
pub fn curved(shape: FadeShape, curve: f64) -> (FadeShape, f64) {
    let curve = curve.clamp(-1.0, 1.0);
    (if shape.bends(curve) { shape } else { FadeShape::Linear }, curve)
}

/// The shape after `shape`.
#[must_use]
pub fn next(shape: FadeShape) -> (FadeShape, f64) {
    let now = STEPS.iter().position(|(listed, _)| *listed == shape).unwrap_or(0);
    STEPS[(now + 1) % STEPS.len()]
}

/// `item`'s fade at `edge` given `shape` and `curve` (as it sounds), when
/// that changes it.
#[must_use]
pub fn set(item: &Item, edge: ItemEdge, (shape, curve): (FadeShape, f64)) -> Option<ItemAction> {
    let (was, curve) = (at(item, edge), turned(edge, curve));
    let end = match edge {
        ItemEdge::Start => FadeEnd::In,
        ItemEdge::End => FadeEnd::Out,
    };
    ((was.shape, was.curve) != (shape, curve)).then_some(ItemAction::SetFadeShape {
        id: item.id,
        end,
        shape,
        curve,
    })
}
