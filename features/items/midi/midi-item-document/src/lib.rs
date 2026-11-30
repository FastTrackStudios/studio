//! The MIDI kind's document part, registered in the engine's
//! [`item::ItemKinds`]. The project document stores every kind's fields the
//! same way (one field per fact, written by diffing): a MIDI item's are one
//! field per note and per event, so two people editing two notes both keep
//! their change. What's left to say here is which stored fields make a MIDI
//! item: one whose fields a merge left unreadable stays in the document and
//! isn't played, and a person fixes it with an ordinary action.

use item::{KindData, KindDocument};
use midi_item::MidiItem;

/// Reads MIDI items from the document.
pub struct MidiItemDocument;

impl KindDocument for MidiItemDocument {
    fn kind(&self) -> &'static str {
        midi_item::KIND
    }

    fn is_valid(&self, data: &KindData) -> bool {
        MidiItem::from_data(data).is_some_and(|content| content.check().is_ok())
    }
}

#[cfg(test)]
mod tests {
    use item::{ItemId, ItemKinds, KindValue};
    use midi_item::{Note, NoteId};
    use track::TrackId;

    use super::*;

    #[test]
    fn a_midi_item_with_readable_notes_plays_and_one_without_doesnt() {
        let kinds = ItemKinds::default().with_document(MidiItemDocument);
        let mut content = MidiItem::new();
        content.notes.insert(NoteId(1), Note::new(0, 960, 60, 100));
        let mut item = content.item(ItemId(1), TrackId(1), 0.0, 1.0);
        assert!(kinds.plays(&item));
        item.data.insert("note:2".into(), KindValue::Text("not a note".into()));
        assert!(!kinds.plays(&item), "a merge left a note unreadable");
        item.data.clear();
        assert!(kinds.plays(&item), "an empty MIDI item is still one");
        item.data.insert("event:1".into(), KindValue::Text("0 expression 9 1 0.5".into()));
        assert!(!kinds.plays(&item), "expression on a note that isn't there");
    }
}
