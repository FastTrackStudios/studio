//! The edit cursor: where the editor's keys write and select from, a time
//! and a pitch in one item. Each person's own, as the rest of the view is.

use item::ItemId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::MidiView;

/// Where the next note written by a key goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EditCursor {
    pub item: ItemId,
    /// The content tick it's at.
    pub at: i64,
    pub pitch: u8,
    /// Where selecting with it began: the notes from there to it are what
    /// extending it selects. None: it isn't selecting.
    #[serde(default)]
    pub anchor: Option<i64>,
}

impl EditCursor {
    /// Whether a note could be written there.
    pub(crate) fn is_somewhere(&self) -> bool {
        self.pitch <= 127 && self.at >= 0
    }
}

impl MidiView {
    /// The cursor, if it was put in `item`: another item's is no use here.
    #[must_use]
    pub fn cursor_on(&self, item: ItemId) -> Option<EditCursor> {
        self.cursor.filter(|cursor| cursor.item == item)
    }
}
