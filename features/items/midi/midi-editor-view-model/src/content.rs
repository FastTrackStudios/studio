//! Where a MIDI item's content comes from, and what it would take.
//!
//! The editor edits an [`ExpressionDoc`]: notes (each a pitch row with its
//! own pitch, pressure and timbre curves), controller lanes, the time base,
//! markers, bars. Old Studio filled it from the engine (`daw_control`'s
//! take MIDI, `editor::daw`); on rewrite no contract holds a MIDI item's
//! content yet, so every item reads [`MidiContent::Unavailable`] and the
//! editor only edits a document it's handed (a test's, a demo's).
//!
//! # The content API the MIDI editor needs (the next contracts task)
//!
//! A `midi-item` contract, beside `audio-item` (`features/items/midi`):
//!
//! 1. **Values**: a MIDI item's notes (`id`, `start`/`end` in the item's
//!    ticks or quarter notes, `pitch` 0–127, `channel`, `velocity`,
//!    `off_velocity`, `muted`, optional text, articulation and
//!    guitar `string`), its per-note expression (pitch bend in semitones,
//!    pressure, CC74 timbre, each a curve of `(t, value, shape, tension)`
//!    points, `shape` one of [`CurveShape`]), its controller lanes (CC
//!    number, points, plus pitch bend, channel and poly pressure, program
//!    change), sysex and text events, its PPQ and the item's bend range.
//! 2. **Actions**, each with its rule and refusals: add, remove, move,
//!    resize, transpose, set velocity, mute notes (by id, in batches: one
//!    undo step per gesture); set a note's expression curve; add, move,
//!    remove and reshape controller points; quantize (grid, swing,
//!    strength); legato and split; replace the item's content (an import
//!    or a recording).
//! 3. **Reads**: the notes and controllers in a time range, in seconds
//!    through the tempo map (`tempo-map`), for the arrangement's
//!    thumbnails (`timeline_view_model::NotePreview`) as well as the
//!    editor.
//! 4. **The ruler's marks**: the editor's markers, regions and bar lines
//!    come from `marker` and `tempo-map` already; it needs no more there.
//!
//! Also wanted by the editor, outside that contract: takes and comping
//! (old `TakeHandle`, `editor::model::tracks`'s takes), audio-to-MIDI
//! analysis (an audio item's f0 contour and peaks for the Melodyne-style
//! mode: `ExpressionDoc::contour`, `peaks`, `unvoiced`), and the
//! `FTS_EDITOR_*` action lists for the key bindings.

use item::{Item, ItemId};

#[allow(unused_imports)] // named by the docs above
use crate::doc::{CurveShape, ExpressionDoc};

/// What the editor can open for an item.
#[derive(Debug, Clone, PartialEq)]
pub enum MidiContent {
    /// No contract holds MIDI content yet: the editor has nothing to
    /// open, and says so.
    Unavailable { item: ItemId },
}

/// The content of `item`, for the editor. **Unavailable** for every item
/// until a `midi-item` contract exists.
pub fn content(item: &Item) -> MidiContent {
    MidiContent::Unavailable { item: item.id }
}

/// What the editor shows in place of a MIDI item's content it can't read.
pub fn unavailable_message(content: &MidiContent) -> String {
    match content {
        MidiContent::Unavailable { item } => format!("Item {}'s notes can't be opened yet: no contract holds MIDI content", item.0),
    }
}

#[cfg(test)]
mod tests {
    use item::{Item, ItemId};
    use track::TrackId;

    use super::*;

    #[test]
    fn every_items_content_is_unavailable_and_says_so() {
        let item = Item::new(ItemId(7), TrackId(1), "midi", 0.0, 4.0);
        let content = content(&item);
        assert_eq!(content, MidiContent::Unavailable { item: ItemId(7) });
        assert!(unavailable_message(&content).contains("Item 7"));
    }
}
