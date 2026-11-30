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
    assert_eq!(schema["oneOf"].as_array().unwrap().len(), 16, "every action is listed");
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

// ── lanes and takes ─────────────────────────────────────────────────────

fn lane(n: u64) -> LaneId {
    LaneId(n)
}

fn source(name: &str) -> KindData {
    [("source".to_string(), KindValue::Text(name.to_string()))].into_iter().collect()
}

/// `faded()` with a second take on lane 2 from 5 s into `b.wav`.
fn with_take() -> Items {
    items()
        .apply(&SetTake {
            id: id(1),
            take: Take::new(lane(2), 5.0, source("b.wav")),
        })
        .unwrap()
}

#[test]
fn content_time_counts_from_the_content_s_start() {
    let item = Item { rate: 2.0, ..faded() };
    assert_eq!((item.content_time(10.0), item.content_time(11.0)), (2.0, 4.0));
    assert_eq!(item.timeline_time(4.0), 11.0);
}

#[test]
fn set_item_lane_puts_an_item_on_a_lane_or_none() {
    assert_eq!(after(SetItemLane { id: id(1), lane: Some(lane(3)) }).lane, Some(lane(3)));
    assert_eq!(after(SetItemLane { id: id(1), lane: None }).lane, None);
    assert_eq!(items().apply(&SetItemLane { id: id(9), lane: None }), Err(ItemError::NoSuchItem { id: id(9) }));
}

#[test]
fn a_take_without_content_of_its_own_plays_the_item_s() {
    let items = with_take();
    let item = items.get(id(1)).unwrap();
    assert_eq!(item.content(lane(2)), (5.0, &source("b.wav")));
    assert_eq!(item.content(lane(1)), (2.0, &KindData::new()), "lane 1 has no take of its own");
}

#[test]
fn set_take_replaces_and_is_refused_before_its_content_or_for_a_missing_item() {
    let again = with_take()
        .apply(&SetTake {
            id: id(1),
            take: Take::new(lane(2), 1.0, source("c.wav")),
        })
        .unwrap();
    assert_eq!(again.get(id(1)).unwrap().takes, [Take::new(lane(2), 1.0, source("c.wav"))]);
    assert_eq!(
        items().apply(&SetTake {
            id: id(1),
            take: Take::new(lane(2), -1.0, KindData::new())
        }),
        Err(ItemError::BeforeItsContent { id: id(1) })
    );
    assert_eq!(
        items().apply(&SetTake {
            id: id(9),
            take: Take::new(lane(2), 0.0, KindData::new())
        }),
        Err(ItemError::NoSuchItem { id: id(9) })
    );
}

#[test]
fn clear_take_forgets_its_content() {
    let cleared = with_take().apply(&ClearTake { id: id(1), lane: lane(2) }).unwrap();
    assert!(cleared.get(id(1)).unwrap().takes.is_empty());
    assert_eq!(
        items().apply(&ClearTake { id: id(1), lane: lane(2) }),
        Err(ItemError::NoSuchTake { id: id(1), lane: lane(2) })
    );
}

#[test]
fn rate_a_take_even_one_playing_the_item_s_content() {
    let rated = items()
        .apply(&RateTake {
            id: id(1),
            lane: lane(1),
            rating: Some(Rating::Up(3)),
        })
        .unwrap();
    let take = rated.get(id(1)).unwrap().take(lane(1)).unwrap().clone();
    assert_eq!((take.rating, take.offset), (Some(Rating::Up(3)), 2.0), "made from the item's own content");
    assert_eq!(
        items().apply(&RateTake {
            id: id(1),
            lane: lane(1),
            rating: Some(Rating::Up(6))
        }),
        Err(ItemError::BadRating)
    );
}

#[test]
fn ratings_read_and_write_reaper_s_rank_markers() {
    for rating in [Rating::Up(1), Rating::Up(3), Rating::Up(5), Rating::Down] {
        assert_eq!(Rating::from_marker_name(&rating.to_marker_name()), Some(rating));
    }
    assert_eq!(Rating::from_marker_name(":)))))))"), Some(Rating::Up(5)));
    assert_eq!(Rating::from_marker_name("verse"), None);
}

#[test]
fn take_markers_are_added_moved_and_removed_in_content_order() {
    let marker = |n, at| TakeMarker {
        id: TakeMarkerId(n),
        at,
        name: "x".to_string(),
        color: None,
    };
    let marked = with_take()
        .apply(&AddTakeMarker {
            id: id(1),
            lane: lane(2),
            marker: marker(1, 6.0),
        })
        .unwrap()
        .apply(&AddTakeMarker {
            id: id(1),
            lane: lane(2),
            marker: marker(2, 5.5),
        })
        .unwrap();
    let at = |items: &Items| -> std::vec::Vec<u64> {
        items.get(id(1)).unwrap().take(lane(2)).unwrap().markers.iter().map(|mark| mark.id.0).collect()
    };
    assert_eq!(at(&marked), [2, 1]);
    let moved = marked
        .apply(&MoveTakeMarker {
            id: id(1),
            lane: lane(2),
            marker: TakeMarkerId(2),
            at: 7.0,
        })
        .unwrap();
    assert_eq!(at(&moved), [1, 2]);
    let removed = moved
        .apply(&RemoveTakeMarker {
            id: id(1),
            lane: lane(2),
            marker: TakeMarkerId(1),
        })
        .unwrap();
    assert_eq!(at(&removed), [2]);
    assert_eq!(
        marked.apply(&AddTakeMarker {
            id: id(1),
            lane: lane(2),
            marker: marker(1, 1.0)
        }),
        Err(ItemError::TakeMarkerExists { marker: TakeMarkerId(1) })
    );
    assert_eq!(
        marked.apply(&AddTakeMarker {
            id: id(1),
            lane: lane(2),
            marker: marker(3, -1.0)
        }),
        Err(ItemError::BadTakeMarker { at: -1.0 })
    );
    assert_eq!(
        marked.apply(&MoveTakeMarker {
            id: id(1),
            lane: lane(2),
            marker: TakeMarkerId(9),
            at: 1.0
        }),
        Err(ItemError::NoSuchTakeMarker { marker: TakeMarkerId(9) })
    );
    assert_eq!(
        marked.apply(&RemoveTakeMarker {
            id: id(1),
            lane: lane(7),
            marker: TakeMarkerId(1)
        }),
        Err(ItemError::NoSuchTake { id: id(1), lane: lane(7) })
    );
}

#[test]
fn a_trim_and_a_split_move_every_take_s_content_together() {
    let trimmed = with_take()
        .apply(&TrimItem {
            id: id(1),
            start: 11.0,
            end: 14.0,
        })
        .unwrap();
    let item = trimmed.get(id(1)).unwrap();
    assert_eq!((item.offset, item.take(lane(2)).unwrap().offset), (3.0, 6.0));
    let split = with_take()
        .apply(&SplitItem {
            id: id(1),
            at: 12.0,
            new_id: id(2),
        })
        .unwrap();
    let second = split.get(id(2)).unwrap();
    assert_eq!((second.offset, second.take(lane(2)).unwrap().offset), (4.0, 7.0));
    let too_early = items()
        .apply(&SetTake {
            id: id(1),
            take: Take::new(lane(2), 0.5, KindData::new()),
        })
        .unwrap();
    assert_eq!(
        too_early.apply(&TrimItem {
            id: id(1),
            start: 9.0,
            end: 14.0
        }),
        Err(ItemError::BeforeItsContent { id: id(1) }),
        "lane 2's take would start before its content"
    );
}
