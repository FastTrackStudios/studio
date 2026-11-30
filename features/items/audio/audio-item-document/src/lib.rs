//! The audio kind's document part, registered in the engine's
//! [`item::ItemKinds`]. The project document stores every kind's fields
//! the same way (one field per fact, written by diffing), so what's left
//! for a kind to say is which stored fields make one of its items: an item
//! whose fields a merge left unreadable stays in the document and isn't
//! played, and a person fixes it with an ordinary action.

use item::{KindData, KindDocument};

/// Reads audio items from the document.
pub struct AudioItemDocument;

impl KindDocument for AudioItemDocument {
    fn kind(&self) -> &'static str {
        audio_item::KIND
    }

    fn is_valid(&self, data: &KindData) -> bool {
        audio_item::AudioItem::from_data(data).is_some()
    }
}

#[cfg(test)]
mod tests {
    use audio_item::AudioItem;
    use item::{ItemId, ItemKinds, KindValue};
    use track::TrackId;

    use super::*;

    #[test]
    fn an_audio_item_with_a_source_plays_and_one_without_doesnt() {
        let kinds = ItemKinds::default().with_document(AudioItemDocument);
        let mut item = AudioItem::new("kick.wav").item(ItemId(1), TrackId(1), 0.0, 1.0);
        assert!(kinds.plays(&item));
        item.data.insert("gain".into(), KindValue::Text("loud".into()));
        assert!(!kinds.plays(&item), "a merge left a field unreadable");
        item.data.clear();
        assert!(!kinds.plays(&item));
    }
}
