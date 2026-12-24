//! The message between the page and the worklet reads as it was written.

use item::{Item, ItemId};
use track::TrackId;

use super::*;

fn recording(media: &str) -> Recording {
    let item = audio_item::AudioItem::new(media.to_owned()).item(ItemId(7), TrackId(3), 1.5, 30.0);
    Recording {
        item,
        media: media.to_owned(),
    }
}

fn follow(references: Vec<Recording>) -> Follow {
    let item = Item {
        length: 8.0,
        ..recording("x").item
    };
    Follow {
        item,
        tempo: TempoMap::default(),
        references,
        count_in: Some((0.0, 2.0)),
        click: true,
        looped: Some((4.0, 8.0)),
    }
}

#[test]
fn a_follow_survives_its_json() {
    let sent = follow(vec![recording("Studio/Songs/Harbor Lights/Media/take.mp3")]);
    let json = serde_json::to_string(&sent).expect("it writes");
    let read: Follow = serde_json::from_str(&json).expect("it reads");
    assert_eq!(read, sent);
}

#[test]
fn each_recordings_media_is_named_once_in_the_order_met() {
    let sent = follow(vec![recording("b.mp3"), recording("a.wav"), recording("b.mp3")]);
    assert_eq!(sent.media(), ["b.mp3", "a.wav"]);
    assert!(follow(Vec::new()).media().is_empty(), "a chart with no recording names none");
}
