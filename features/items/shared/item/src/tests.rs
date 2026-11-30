extern crate std;
use std::{boxed::Box, string::ToString, vec};

use processor::{Inputs, Outputs, Port};
use time::Block;

use super::{ItemAction::*, *};

fn id(n: u64) -> ItemId {
    ItemId(n)
}

/// A 4 s item at 10 s on track 1, 2 s into its content, with 0.5 s fades.
fn faded() -> Item {
    Item {
        offset: 2.0,
        fade_in: Fade::linear(0.5),
        fade_out: Fade::linear(0.5),
        ..Item::new(id(1), TrackId(1), "audio", 10.0, 4.0)
    }
}

fn items() -> Items {
    Items::from_items([faded()])
}

fn after(action: ItemAction) -> Item {
    items().apply(&action).unwrap().get(id(1)).cloned().unwrap()
}

#[test]
fn add_puts_an_item_in_id_order() {
    let added = items()
        .apply(&AddItem {
            item: Item::new(id(0), TrackId(2), "midi", 0.0, 1.0),
        })
        .unwrap();
    assert_eq!(added.all().iter().map(|item| item.id.0).collect::<std::vec::Vec<_>>(), [0, 1]);
}

#[test]
fn add_is_refused_for_a_taken_id_or_an_item_off_the_timeline() {
    assert_eq!(items().apply(&AddItem { item: faded() }), Err(ItemError::ItemExists { id: id(1) }));
    for bad in [
        Item::new(id(2), TrackId(1), "audio", -1.0, 1.0),
        Item::new(id(2), TrackId(1), "audio", 0.0, 0.0),
        Item {
            rate: 0.0,
            ..Item::new(id(2), TrackId(1), "audio", 0.0, 1.0)
        },
        Item {
            fade_in: Fade::linear(2.0),
            ..Item::new(id(2), TrackId(1), "audio", 0.0, 1.0)
        },
    ] {
        assert_eq!(
            items().apply(&AddItem { item: bad }),
            Err(ItemError::NotOnTheTimeline { id: id(2) })
        );
    }
}

#[test]
fn remove_takes_an_item_out_or_is_refused_for_a_missing_one() {
    assert!(items().apply(&RemoveItem { id: id(1) }).unwrap().all().is_empty());
    assert_eq!(items().apply(&RemoveItem { id: id(9) }), Err(ItemError::NoSuchItem { id: id(9) }));
}

#[test]
fn move_changes_track_and_position_only() {
    let moved = after(MoveItem {
        id: id(1),
        track: TrackId(3),
        position: 20.0,
    });
    assert_eq!(
        (moved.track, moved.position, moved.length, moved.offset),
        (TrackId(3), 20.0, 4.0, 2.0)
    );
    assert_eq!(
        items().apply(&MoveItem {
            id: id(1),
            track: TrackId(1),
            position: -0.5
        }),
        Err(ItemError::NotOnTheTimeline { id: id(1) })
    );
    assert_eq!(
        items().apply(&MoveItem {
            id: id(9),
            track: TrackId(1),
            position: 0.0
        }),
        Err(ItemError::NoSuchItem { id: id(9) })
    );
}

#[test]
fn trim_moves_the_edges_and_keeps_the_content_where_it_was() {
    let trimmed = after(TrimItem {
        id: id(1),
        start: 11.0,
        end: 13.0,
    });
    assert_eq!((trimmed.position, trimmed.length, trimmed.offset), (11.0, 2.0, 3.0));
    let earlier = after(TrimItem {
        id: id(1),
        start: 9.0,
        end: 14.0,
    });
    assert_eq!(
        (earlier.position, earlier.offset),
        (9.0, 1.0),
        "uncovers a second of content before"
    );
}

#[test]
fn trim_is_refused_before_the_content_backwards_or_too_short_for_the_fades() {
    assert_eq!(
        items().apply(&TrimItem {
            id: id(1),
            start: 7.0,
            end: 14.0
        }),
        Err(ItemError::BeforeItsContent { id: id(1) })
    );
    assert_eq!(
        items().apply(&TrimItem {
            id: id(1),
            start: 12.0,
            end: 12.0
        }),
        Err(ItemError::NotOnTheTimeline { id: id(1) })
    );
    assert_eq!(
        items().apply(&TrimItem {
            id: id(1),
            start: 12.0,
            end: 12.5
        }),
        Err(ItemError::NotOnTheTimeline { id: id(1) }),
        "half a second can't hold a second of fades"
    );
}

#[test]
fn split_makes_two_items_that_play_the_same_content() {
    let split = items()
        .apply(&SplitItem {
            id: id(1),
            at: 11.5,
            new_id: id(2),
        })
        .unwrap();
    let (first, second) = (split.get(id(1)).unwrap(), split.get(id(2)).unwrap());
    assert_eq!((first.position, first.length, first.offset), (10.0, 1.5, 2.0));
    assert_eq!((first.fade_in, first.fade_out), (Fade::linear(0.5), Fade::NONE));
    assert_eq!((second.position, second.length, second.offset), (11.5, 2.5, 3.5));
    assert_eq!((second.fade_in, second.fade_out), (Fade::NONE, Fade::linear(0.5)));
}

#[test]
fn split_is_refused_outside_the_item_inside_a_fade_or_onto_a_taken_id() {
    let split = |at, new_id| {
        items().apply(&SplitItem {
            id: id(1),
            at,
            new_id: ItemId(new_id),
        })
    };
    assert_eq!(split(10.0, 2), Err(ItemError::NotInsideItem { id: id(1), at: 10.0 }));
    assert_eq!(split(14.5, 2), Err(ItemError::NotInsideItem { id: id(1), at: 14.5 }));
    assert_eq!(split(10.25, 2), Err(ItemError::InsideAFade { id: id(1), at: 10.25 }));
    assert_eq!(split(13.75, 2), Err(ItemError::InsideAFade { id: id(1), at: 13.75 }));
    assert_eq!(split(12.0, 1), Err(ItemError::ItemExists { id: id(1) }));
    assert_eq!(
        items().apply(&SplitItem {
            id: id(9),
            at: 1.0,
            new_id: id(2)
        }),
        Err(ItemError::NoSuchItem { id: id(9) })
    );
}

#[test]
fn a_new_rate_keeps_the_content_and_changes_the_length() {
    let faster = after(SetRate { id: id(1), rate: 2.0 });
    assert_eq!((faster.rate, faster.length, faster.fade_in.seconds), (2.0, 2.0, 0.25));
    for rate in [0.0, -1.0, f64::NAN, 1_000.0] {
        assert!(matches!(
            items().apply(&SetRate { id: id(1), rate }),
            Err(ItemError::RateOutOfRange { .. })
        ));
    }
}

#[test]
fn fades_are_set_together_and_must_fit() {
    let set = after(SetFades {
        id: id(1),
        fade_in: 1.0,
        fade_out: 3.0,
    });
    assert_eq!((set.fade_in.seconds, set.fade_out.seconds), (1.0, 3.0));
    assert_eq!(
        items().apply(&SetFades {
            id: id(1),
            fade_in: 2.0,
            fade_out: 2.5
        }),
        Err(ItemError::FadesDontFit { id: id(1) })
    );
    assert_eq!(
        items().apply(&SetFades {
            id: id(1),
            fade_in: -1.0,
            fade_out: 0.0
        }),
        Err(ItemError::FadesDontFit { id: id(1) })
    );
}

#[test]
fn mute_and_data_set_their_field_or_are_refused_for_a_missing_item() {
    assert!(after(SetItemMute { id: id(1), muted: true }).muted);
    let data = KindData::from([("gain".to_string(), KindValue::Number(0.5))]);
    assert_eq!(
        after(SetItemData {
            id: id(1),
            data: data.clone()
        })
        .data,
        data
    );
    let missing = Err(ItemError::NoSuchItem { id: id(9) });
    assert_eq!(items().apply(&SetItemMute { id: id(9), muted: true }), missing);
    assert_eq!(items().apply(&SetItemData { id: id(9), data }), missing);
    assert_eq!(
        items().apply(&SetFades {
            id: id(9),
            fade_in: 0.0,
            fade_out: 0.0
        }),
        missing
    );
    assert_eq!(items().apply(&SetRate { id: id(9), rate: 1.0 }), missing);
    assert_eq!(
        items().apply(&TrimItem {
            id: id(9),
            start: 0.0,
            end: 1.0
        }),
        missing
    );
}

#[test]
fn a_fade_rises_from_nothing_and_falls_towards_it() {
    assert_eq!([0, 1, 2, 3, 4].map(|at| fade_level(at, 8, 4, 0)), [0.0, 0.25, 0.5, 0.75, 1.0]);
    assert_eq!([4, 5, 6, 7].map(|at| fade_level(at, 8, 0, 4)), [1.0, 0.75, 0.5, 0.25]);
    assert_eq!(fade_level(1, 2, 2, 2), 0.5 * 0.5, "overlapping fades multiply");
}

#[test]
fn a_merged_list_leaves_out_invalid_items() {
    let merged = Items::from_items([
        faded(),
        Item {
            length: -1.0,
            ..Item::new(id(2), TrackId(1), "audio", 0.0, 1.0)
        },
        faded(),
    ]);
    assert_eq!(merged.all(), [faded()]);
    assert_eq!(merged.on(TrackId(1)).count(), 1);
    assert_eq!(merged.on(TrackId(2)).count(), 0);
}

#[test]
fn an_item_reads_as_json_with_its_kinds_fields() {
    let json = r#"{"action": "add_item", "item": {"id": 3, "track": 1, "kind": "audio", "position": 1.5, "length": 2,
        "data": {"source": "kick.wav", "gain": 0.5, "reversed": false}}}"#;
    let AddItem { item } = serde_json::from_str::<ItemAction>(json).unwrap() else {
        panic!("an add")
    };
    assert_eq!((item.rate, item.offset, item.fade_in), (1.0, 0.0, Fade::NONE));
    assert_eq!(item.data["source"], KindValue::Text("kick.wav".to_string()));
    assert_eq!(item.data["gain"], KindValue::Number(0.5));
    assert_eq!(item.data["reversed"], KindValue::Flag(false));
    let schema = serde_json::to_value(action_schema()).unwrap();
    assert_eq!(schema["oneOf"].as_array().unwrap().len(), 10, "every action is listed");
}

struct Silent;
impl Processor for Silent {
    fn name(&self) -> &'static str {
        "silent"
    }
    fn ports(&self) -> &[Port] {
        &[]
    }
    fn process(&mut self, _: &Block, _: &Inputs<'_>, _: &mut Outputs<'_>) {}
}
struct Kind(&'static str);
impl KindDocument for Kind {
    fn kind(&self) -> &'static str {
        self.0
    }
    fn is_valid(&self, data: &KindData) -> bool {
        data.contains_key("source")
    }
}
impl KindPlayer for Kind {
    fn kind(&self) -> &'static str {
        self.0
    }
    fn player(&self) -> (Box<dyn Processor>, Box<dyn ItemPlayer>) {
        (Box::new(Silent), Box::new(Kind(self.0)))
    }
}
impl ItemPlayer for Kind {
    fn follow(&self, _: &[&Item]) {}
}

#[test]
fn a_kind_missing_a_part_is_named() {
    let whole = ItemKinds::default().with_document(Kind("audio")).with_player(Kind("audio"));
    assert!(whole.missing_parts().is_empty());
    let half = whole.with_document(Kind("cue")).with_player(Kind("video"));
    assert_eq!(
        half.missing_parts(),
        vec![
            "the cue kind has a document part but no player".to_string(),
            "the video kind has a player but no document part".to_string()
        ]
    );
}

#[test]
fn an_item_plays_when_its_kind_is_known_and_its_fields_are_valid() {
    let kinds = ItemKinds::default().with_document(Kind("audio"));
    let mut item = faded();
    assert!(!kinds.plays(&item), "no source");
    item.data.insert("source".to_string(), KindValue::Text("a.wav".to_string()));
    assert!(kinds.plays(&item));
    item.kind = "hologram".to_string();
    assert!(!kinds.plays(&item), "an unknown kind");
}

#[test]
fn slip_moves_the_content_under_the_edges_or_is_refused_before_it() {
    let slipped = after(SlipItem { id: id(1), by: 0.5 });
    assert_eq!((slipped.position, slipped.length, slipped.offset), (10.0, 4.0, 2.5));
    let faster = Items::from_items([Item { rate: 2.0, ..faded() }]);
    let slipped = faster.apply(&SlipItem { id: id(1), by: -1.0 }).unwrap();
    assert_eq!(slipped.get(id(1)).unwrap().offset, 0.0, "a second of timeline is two of content at rate 2");
    assert_eq!(items().apply(&SlipItem { id: id(1), by: -2.5 }), Err(ItemError::BeforeItsContent { id: id(1) }));
    assert_eq!(items().apply(&SlipItem { id: id(1), by: f64::NAN }), Err(ItemError::BeforeItsContent { id: id(1) }));
    assert_eq!(items().apply(&SlipItem { id: id(9), by: 0.0 }), Err(ItemError::NoSuchItem { id: id(9) }));
}
