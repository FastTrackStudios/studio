//! The video kind's document part, for the engine's [`item::ItemKinds`]:
//! like the audio kind's, all it says is which stored fields make one of
//! its items. A video item whose media hasn't been looked at yet is valid
//! (it's stored, edited and moved); what needs its frames says so itself.

use item::{KindData, KindDocument};

/// Reads video items from the document.
pub struct VideoItemDocument;

impl KindDocument for VideoItemDocument {
    fn kind(&self) -> &'static str {
        video_item::KIND
    }

    fn is_valid(&self, data: &KindData) -> bool {
        video_item::VideoItem::from_data(data).is_some()
    }
}

#[cfg(test)]
mod tests {
    use item::{ItemId, ItemKinds, KindValue};
    use track::TrackId;
    use video_item::VideoItem;

    use super::*;

    #[test]
    fn a_video_item_with_a_source_is_read_and_one_a_merge_broke_is_not() {
        let kinds = ItemKinds::default().with_document(VideoItemDocument);
        let mut item = VideoItem::new("take.mov").item(ItemId(1), TrackId(1), 0.0, 1.0);
        assert!(kinds.plays(&item), "not yet looked at, still a video item");
        item.data.insert("opacity".into(), KindValue::Text("half".into()));
        assert!(!kinds.plays(&item), "a merge left a field unreadable");
        item.data.clear();
        assert!(!kinds.plays(&item));
    }
}
