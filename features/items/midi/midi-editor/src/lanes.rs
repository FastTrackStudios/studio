//! The lanes under the roll (#841): which show, in what order and how
//! tall, and what a drag over one draws.

use midi_item::{Dimension, Lane};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What a lane shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "of", rename_all = "snake_case")]
pub enum MidiLane {
    /// A channel's controller, bend, pressure or program.
    Channel { channel: u8, what: Lane },
    /// One dimension of the notes' own expression: the selected ones', or
    /// every note's while none is.
    Notes { dimension: Dimension },
}

/// How tall a lane is until it's dragged, and how short and tall it goes.
pub const LANE_HEIGHT: f64 = 72.0;
pub const LANE_HEIGHTS: (f64, f64) = (24.0, 320.0);

/// A lane in the stack.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ShownLane {
    pub lane: MidiLane,
    /// Pixels.
    #[serde(default = "height")]
    pub height: f64,
}

fn height() -> f64 {
    LANE_HEIGHT
}

impl ShownLane {
    #[must_use]
    pub const fn new(lane: MidiLane) -> ShownLane {
        ShownLane { lane, height: LANE_HEIGHT }
    }
}

/// `lanes` with `lane` at the end of them, or without it when it's there.
#[must_use]
pub fn toggled(lanes: &[ShownLane], lane: MidiLane) -> alloc::vec::Vec<ShownLane> {
    let mut next: alloc::vec::Vec<ShownLane> = lanes.iter().copied().filter(|shown| shown.lane != lane).collect();
    if next.len() == lanes.len() {
        next.push(ShownLane::new(lane));
    }
    next
}

/// What a drag over a lane draws ([`Dial::LaneDraw`](crate::Dial::LaneDraw)).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaneDraw {
    /// A press adds a point.
    Points,
    /// What the pointer draws.
    Freehand,
    /// From where it's pressed to where it's let go.
    Line,
    /// The same, eased.
    Curve,
    /// As many times round as [`Dial::LaneCycles`](crate::Dial::LaneCycles) says,
    /// between the height pressed and the height let go at.
    Sine,
    Triangle,
    Square,
    Saw,
    /// A value a grid cell, the same each time it's drawn.
    Random,
}

impl LaneDraw {
    pub const ALL: [LaneDraw; 9] = [
        LaneDraw::Points,
        LaneDraw::Freehand,
        LaneDraw::Line,
        LaneDraw::Curve,
        LaneDraw::Sine,
        LaneDraw::Triangle,
        LaneDraw::Square,
        LaneDraw::Saw,
        LaneDraw::Random,
    ];
}

/// [`LaneDraw::ALL`], as the dial says them.
pub(crate) const DRAWS: &[&str] = &["Points", "Freehand", "Line", "Curve", "Sine", "Triangle", "Square", "Saw", "Random"];

/// How a drawn point goes to the next, as the dial says it: as what's
/// drawn has it, or always one way.
pub(crate) const CURVES: &[&str] = &["As drawn", "Held", "Straight", "Smooth", "Fast start", "Fast end"];
