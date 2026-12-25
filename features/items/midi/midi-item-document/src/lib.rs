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
        assert!(kinds.plays(&item), "expression on a note deleted as it was drawn is no note's");
    }

    /// One person deletes a note as another writes notation and expression
    /// on it: the item still plays, and is edited, without them. The note
    /// back, so are they.
    #[test]
    fn a_note_deleted_under_anothers_notation_leaves_the_rest_playing() {
        let kinds = ItemKinds::default().with_document(MidiItemDocument);
        let (gone, stays) = (NoteId(1), NoteId(2));
        let mut whole = MidiItem::new();
        whole.notes.insert(gone, Note::new(0, 960, 60, 100));
        whole.notes.insert(stays, Note::new(960, 960, 62, 100));
        let mut item = whole.item(ItemId(1), TrackId(1), 0.0, 1.0);
        item.data.insert("event:1".into(), KindValue::Text("0 expression 1 1 0.5".into()));
        item.data.insert("notation:1".into(), KindValue::Text("articulation accent".into()));
        let noted = MidiItem::of(&item).expect("reads");
        assert_eq!((noted.events.len(), noted.notation.len()), (1, 1));

        let mut merged = item.clone();
        merged.data.remove("note:1");
        assert!(kinds.plays(&merged));
        let left = MidiItem::of(&merged).expect("reads");
        assert_eq!((left.notes.len(), left.events.len(), left.notation.len()), (1, 0, 0));
        assert_eq!(
            noted.reread(&item.data, &merged.data).expect("reads").0,
            left,
            "read by what changed"
        );
        let edited = left.apply(&midi_item::MidiItemAction::SetVelocity {
            id: ItemId(1),
            notes: vec![stays].into(),
            velocity: 80,
        });
        assert_eq!(edited.expect("edits").notes[&stays].velocity, 80);
        assert_eq!(
            left.reread(&merged.data, &item.data).expect("reads").0,
            noted,
            "undone: the note with all it had"
        );
    }
}
