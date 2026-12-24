//! The simple picture edits, and where the picture lands in the frame.
//!
//! The order they're applied in, every player alike: crop (in the source's
//! own pixels), then turn and flip, then fit into the frame, centred; then
//! opacity and the fades ([`levels`]).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::VideoInfo;

/// What an item's fades fade to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FadeTo {
    /// The picture darkens; what's underneath doesn't show.
    #[default]
    Black,
    /// The picture becomes see-through; what's underneath shows.
    Transparent,
}

impl FadeTo {
    pub(crate) fn name(self) -> &'static str {
        match self {
            FadeTo::Black => "black",
            FadeTo::Transparent => "transparent",
        }
    }

    pub(crate) fn named(name: &str) -> Option<FadeTo> {
        [FadeTo::Black, FadeTo::Transparent].into_iter().find(|to| to.name() == name)
    }
}

/// How a picture whose shape isn't the frame's goes into it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    /// All of it shows, as large as fits; bars where the shapes differ.
    #[default]
    Fit,
    /// The frame is covered; what overhangs is cut off.
    Fill,
    /// Stretched to the frame's shape.
    Stretch,
}

impl Fit {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Fit::Fit => "fit",
            Fit::Fill => "fill",
            Fit::Stretch => "stretch",
        }
    }

    pub(crate) fn named(name: &str) -> Option<Fit> {
        [Fit::Fit, Fit::Fill, Fit::Stretch].into_iter().find(|fit| fit.name() == name)
    }
}

/// What's cut off each side, as a share of the source's width or height.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Crop {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

impl Crop {
    pub const NONE: Crop = Crop {
        left: 0.0,
        top: 0.0,
        right: 0.0,
        bottom: 0.0,
    };

    /// Each side 0 or more, and something left in each direction.
    pub fn is_valid(&self) -> bool {
        [self.left, self.top, self.right, self.bottom].iter().all(|side| *side >= 0.0)
            && self.left + self.right < 1.0
            && self.top + self.bottom < 1.0
    }
}

/// Flips, and turns clockwise by quarters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Orientation {
    pub flip_horizontal: bool,
    pub flip_vertical: bool,
    /// 0 to 3 quarter turns, clockwise, after flipping.
    pub quarter_turns: u8,
}

impl Orientation {
    pub const UPRIGHT: Orientation = Orientation {
        flip_horizontal: false,
        flip_vertical: false,
        quarter_turns: 0,
    };

    pub fn is_valid(&self) -> bool {
        self.quarter_turns < 4
    }
}

/// A rectangle in the frame's pixels: from its top left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Where a picture lands in a frame `width` × `height`: cropped, turned,
/// then fitted and centred. Can overhang the frame (fill).
pub fn placement(info: &VideoInfo, crop: Crop, orientation: Orientation, fit: Fit, width: f64, height: f64) -> Rect {
    // The source as shown: square pixels, what's left after the crop.
    let mut shown = (
        f64::from(info.width) * info.pixel_aspect * (1.0 - crop.left - crop.right),
        f64::from(info.height) * (1.0 - crop.top - crop.bottom),
    );
    if orientation.quarter_turns % 2 == 1 {
        shown = (shown.1, shown.0);
    }
    let (across, down) = (width / shown.0, height / shown.1);
    let (w, h) = match fit {
        Fit::Fit => (shown.0 * across.min(down), shown.1 * across.min(down)),
        Fit::Fill => (shown.0 * across.max(down), shown.1 * across.max(down)),
        Fit::Stretch => (width, height),
    };
    Rect {
        x: (width - w) / 2.0,
        y: (height - h) / 2.0,
        width: w,
        height: h,
    }
}

/// How a picture is drawn at a point of its fades: (opacity, brightness),
/// each 0 to 1. `fade` is [`item::fade_level`] there: fading to black
/// darkens it, fading to transparent lets what's underneath through.
pub fn levels(opacity: f64, fade_to: FadeTo, fade: f64) -> (f64, f64) {
    match fade_to {
        FadeTo::Black => (opacity, fade),
        FadeTo::Transparent => (opacity * fade, 1.0),
    }
}
