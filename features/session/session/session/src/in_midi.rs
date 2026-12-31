//! What someone is doing in a MIDI item's editor: the tool in their hand,
//! the notes they're in the middle of drawing or moving, and what their roll
//! shows. Part of their [`crate::Presence`]: sent live, drawn in their
//! colour in everyone else's editor of the same item, never saved.

use alloc::{string::String, vec::Vec};

use item::ItemId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// As many of a gesture's notes as are said: a whole part being moved is
/// seen by its first ones, and arrives whole when it's let go of.
pub const DRAFTS: usize = 64;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct InMidi {
    /// The item in front in their editor.
    pub item: ItemId,
    /// The tool in their hand, as their tool bar calls it.
    pub tool: String,
    /// The pitch their pointer is over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitch: Option<u8>,
    /// What their roll shows; none where the item is edited in the
    /// arrangement, which [`crate::follow::Looking`] says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub looks: Option<Looks>,
    /// The notes as letting go now would leave them, [`DRAFTS`] at most.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub drafts: Vec<Draft>,
}

/// The part of a roll someone sees, in the item's units: the same notes on
/// a phone and on a wide screen, each at its own zoom.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Looks {
    /// Ticks of the item at the left and right edges.
    pub from: f64,
    pub to: f64,
    /// The line at the top edge (128: over the highest pitch), and how many
    /// rows there are under it.
    pub top: f64,
    pub rows: f64,
}

impl Looks {
    /// Whether a roll can be put there.
    #[must_use]
    pub fn is_somewhere(&self) -> bool {
        [self.from, self.to, self.top, self.rows].iter().all(|n| n.is_finite()) && self.to > self.from && self.rows > 0.0
    }
}

/// A note not yet written, in ticks of the item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Draft {
    pub start: i64,
    pub length: i64,
    pub pitch: u8,
}
