//! The lighting kind's document part, registered in the engine's
//! [`item::ItemKinds`]. The project document stores every kind's fields
//! the same way (one field per fact, written by diffing), so what's left
//! for a kind to say is which stored fields make one of its items: a
//! lighting item whose fields a merge left unreadable (a clip on a lane
//! that's gone, a speed that's text) stays in the document and isn't
//! played, and a person fixes it with an ordinary action.

use item::{KindData, KindDocument};

/// Reads lighting items from the document.
pub struct LightingItemDocument;

impl KindDocument for LightingItemDocument {
    fn kind(&self) -> &'static str {
        lighting_item::KIND
    }

    fn is_valid(&self, data: &KindData) -> bool {
        lighting_item::LightingItem::from_data(data).is_some()
    }
}

#[cfg(test)]
mod tests {
    use item::{ItemId, ItemKinds, KindValue};
    use lighting_item::{Clip, ClipContent, ClipId, Lane, LaneId, LightingItem};
    use track::TrackId;

    use super::*;

    fn one_clip() -> LightingItem {
        let lane = LaneId(1);
        LightingItem {
            lanes: vec![Lane::new(lane, "Wash")],
            clips: [(
                ClipId(1),
                Clip::new(ClipId(1), lane, 0.0, 4.0, ClipContent::Look { look: "warm".into() }),
            )]
            .into(),
        }
    }

    #[test]
    fn a_lighting_item_with_readable_fields_plays_and_one_without_doesnt() {
        let kinds = ItemKinds::default().with_document(LightingItemDocument);
        let mut item = one_clip().item(ItemId(1), TrackId(1), 0.0, 2.0);
        assert!(kinds.plays(&item));
        item.data.insert("clip.1.speed".into(), KindValue::Text("fast".into()));
        assert!(!kinds.plays(&item), "a merge left a field unreadable");
        item.data.insert("clip.1.speed".into(), KindValue::Number(1.0));
        item.data.retain(|key, _| !key.starts_with("lane."));
        assert!(!kinds.plays(&item), "a clip on a lane that's gone");
        item.data.clear();
        assert!(kinds.plays(&item), "an empty lighting item is a valid one");
    }
}
