//! What someone is in the middle of in the arrangement: a marquee being
//! drawn, a razor area being drawn, time being selected, an item on its way
//! somewhere. Presence, like the pointer: sent live while it lasts, shown
//! to everyone (and to the person doing it, by the same theme page), never
//! saved, never undone, gone when they let go. In the document's units,
//! never pixels: everyone's window is a different size (daw-lite's `Drag`
//! and `Marquee`).
//!
//! What letting go does is still the actions it sends; a gesture only says
//! where it would land if they let go now.

use alloc::vec::Vec;
use item::ItemId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

use crate::Range;

/// A place in the arrangement: a time, the track it's over (none: the
/// ruler, or past the last track), and how far down that track's row,
/// 0 at the top to 1 at the foot (a fraction, so the same on every screen).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Spot {
    pub seconds: f64,
    #[serde(default)]
    pub track: Option<TrackId>,
    #[serde(default)]
    pub down: f64,
}

/// What an item being dragged is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Reshape {
    /// Moved: it would land at the gesture's `track` and `start`.
    Move,
    /// Copied there; the original stays.
    Copy,
    /// An edge trimmed: it would span `start` to `end`.
    Trim,
    /// A fade's length dragged.
    Fade,
    /// Its content slipped under it, `start` and `end` unchanged.
    Slip,
    /// Its content played faster or slower, to span `start` to `end`.
    Stretch,
    /// Its own gain dragged, where it is.
    Gain,
    /// Its edge moved with the item's it meets there: a crossfade or an
    /// edit point.
    Roll,
}

/// What someone is in the middle of.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Gesture {
    /// A marquee from one corner to the other: what's inside is selected
    /// when they let go.
    Marquee { from: Spot, to: Spot },
    /// A razor area being drawn, corner to corner (every track between).
    Razor { from: Spot, to: Spot },
    /// Time being selected.
    Time { range: Range },
    /// An item being dragged: where it would be.
    Item {
        item: ItemId,
        how: Reshape,
        track: TrackId,
        start: f64,
        end: f64,
        /// Its fades' lengths, as they would be.
        #[serde(default)]
        fade_in: f64,
        #[serde(default)]
        fade_out: f64,
    },
    /// Their razor areas, and what's in them, dragged `by` seconds.
    MoveRazor { by: f64, copy: bool },
    /// A stretch of a take lane being swiped into the comp.
    Swipe { track: TrackId, range: Range },
    /// Tracks dragged in the track panel (those in folders among them
    /// going with them): where they'd land, after `after`'s row (none:
    /// before the first) and inside `parent` (none: at the top).
    Tracks {
        tracks: Vec<TrackId>,
        #[serde(default)]
        after: Option<TrackId>,
        #[serde(default)]
        parent: Option<TrackId>,
    },
}

/// What a pointer over the tracks would do if pressed now: daw-lite's
/// tools, and REAPER's, which the place under it and the keys held choose.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Tool {
    #[default]
    Pointer,
    /// Cuts an item in two where it's clicked.
    Razor,
    /// Dragging the selected items.
    Move,
    /// Over an item's edge: dragging trims it.
    Trim,
    /// Over an item's fade handle: dragging sets the fade.
    Fade,
    /// Over an item's content with the slip keys held.
    Slip,
    /// Over empty lane: dragging draws a marquee.
    Marquee,
    /// Dragging selects time.
    Time,
    /// Over a take lane: dragging swipes into the comp.
    Swipe,
}
