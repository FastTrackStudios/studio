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
fn actions_applied_together_leave_what_each_in_turn_does() {
    let song = Items::from_items((1..=6).map(|n| Item::new(id(n), TrackId(1), "audio", n as f64, 1.0)));
    let new = |n| Item::new(id(n), TrackId(1), "audio", 20.0, 1.0);
    let actions = [
        RemoveItem { id: id(2) },
        RemoveItem { id: id(5) },
        AddItem { item: new(9) },
        RemoveItem { id: id(1) },
        RemoveItem { id: id(9) },
        AddItem { item: new(2) },
    ];
    let one_by_one = actions.iter().fold(song.clone(), |items, action| items.apply(action).unwrap());
    let mut together = song.clone();
    together.apply_each(&actions).unwrap();
    assert_eq!(together, one_by_one);
    let twice = [RemoveItem { id: id(3) }, RemoveItem { id: id(3) }];
    assert_eq!(song.clone().apply_each(&twice), Err(ItemError::NoSuchItem { id: id(3) }));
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
    let (none, four, two) = (FadeFrames::linear(0), FadeFrames::linear(4), FadeFrames::linear(2));
    assert_eq!([0, 1, 2, 3, 4].map(|at| fade_level(at, 8, four, none)), [0.0, 0.25, 0.5, 0.75, 1.0]);
    assert_eq!([4, 5, 6, 7].map(|at| fade_level(at, 8, none, four)), [1.0, 0.75, 0.5, 0.25]);
    assert_eq!(fade_level(1, 2, two, two), 0.5 * 0.5, "overlapping fades multiply");
}

/// An item that doesn't start or end on a frame fades as REAPER fades it:
/// its fade in from its start between frames, its fade out to its length
/// rounded after its first frame. Each level is REAPER 7's, read from its
/// render of a constant signal through fast-start fades of 480 frames
/// (0.01 s at 48 kHz) on items starting 0.9, 0.3 and 0.48 of a frame
/// late, and lasting 24 000, 24 000.4 and 14 256 frames.
#[test]
fn an_item_between_frames_fades_as_reaper_fades_it() {
    let fade = FadeFrames {
        frames: 480,
        shape: FadeShape::FastStart,
        curve: 0.0,
    };
    let level = |start: f64, length: f64, at: i64| fade_level_placed(at, FadeEdges::placed(start, length), fade, fade);
    let near = |heard: f64, reapers: f64| (heard - reapers).abs() < 1e-7;
    // 48 000.9 for 24 000: its first frame 48 001; its fade out to 72 001.
    let a = |frame: i64| level(48_000.9, 24_000.0, frame - 48_001);
    assert!(near(a(48_001), 0.000_416_623_253_840_953_1), "{}", a(48_001));
    assert!(near(a(48_002), 0.004_578_081_425_279_379), "{}", a(48_002));
    assert!(near(a(71_999), 0.008_315_972_052_514_553) && near(a(72_000), 0.004_162_326_455_116_272));
    // 96 000.3 for 24 000.4: its first frame 96 000, silent before its
    // start; its fade out to 120 000, its last frame played silent.
    let b = |frame: i64| level(96_000.3, 24_000.4, frame - 96_000);
    assert_eq!(b(96_000), 0.0);
    assert!(near(b(96_001), 0.002_914_540_003_985_166_5) && near(b(96_002), 0.007_070_790_044_963_36));
    assert!(near(b(119_999), 0.004_162_326_455_116_272) && near(b(120_000), 0.0));
    // 167 388.48 for 14 256 (Here We Go's oh SL).
    let c = |frame: i64| level(167_388.48, 14_256.0, frame - 167_388);
    assert!(near(c(167_389), 0.002_165_493_089_705_705_6) && near(c(167_390), 0.006_323_305_424_302_816));
    // On frames, as before.
    assert_eq!(FadeEdges::placed(10.0, 8.0), FadeEdges::whole(8));
}

/// REAPER's levels at a tenth, a quarter, half, three quarters and nine
/// tenths of a one-second fade in on a constant signal, read from its
/// render (REAPER 7.0, Linux, curve 0).
#[test]
fn a_fades_shape_is_drawn_as_reaper_plays_it() {
    let measured = [
        (FadeShape::Linear, [0.1, 0.25, 0.5, 0.75, 0.9]),
        (FadeShape::FastStart, [0.19, 0.4375, 0.75, 0.9375, 0.99]),
        (FadeShape::FastEnd, [0.1, 0.25, 0.5, 0.75, 0.9]),
        (FadeShape::FastStartSteep, [0.1, 0.25, 0.5, 0.75, 0.9]),
        (FadeShape::FastEndSteep, [0.1, 0.25, 0.5, 0.75, 0.9]),
        (FadeShape::SlowStartEnd, [0.028, 0.15625, 0.5, 0.84375, 0.972]),
        (FadeShape::SlowStartEndSteep, [0.0008, 0.03125, 0.5, 0.96875, 0.9992]),
        (FadeShape::EqualPower, [0.15697, 0.38469, 0.70976, 0.92493, 0.98788]),
    ];
    for (shape, levels) in measured {
        for (x, reaper) in [0.1, 0.25, 0.5, 0.75, 0.9].into_iter().zip(levels) {
            assert!(
                (shape.level(x) - reaper).abs() < 1e-4,
                "{shape:?} at {x}: {} against REAPER's {reaper}",
                shape.level(x)
            );
        }
    }
}

#[test]
fn a_fade_out_is_its_shape_read_from_the_end() {
    // REAPER's fast start fading out: 0.99, 0.9375, 0.75, 0.4375, 0.19.
    let out = FadeFrames {
        frames: 100,
        shape: FadeShape::FastStart,
        curve: 0.0,
    };
    let levels = [10, 25, 50, 75, 90].map(|into| fade_level(100 + into, 200, FadeFrames::linear(0), out));
    for (level, reaper) in levels.into_iter().zip([0.99, 0.9375, 0.75, 0.4375, 0.19]) {
        assert!((level - reaper).abs() < 1e-9, "{level} against {reaper}");
    }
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
    // 9, comping's lane and take actions (7), the timebase and item gaps'
    // (16, its absolute slip named set_item_offset), video's slip_item (1),
    // a drag's place_item (1).
    assert_eq!(schema["oneOf"].as_array().unwrap().len(), 34, "every action is listed");
    assert!(
        item.preserve_pitch && !item.locked && item.timebase.is_none(),
        "the new fields have their defaults"
    );
}

/// A processor with one output, of media `M` (the test's own two below).
struct Silent(&'static [Port]);
impl Processor for Silent {
    fn name(&self) -> &'static str {
        "silent"
    }
    fn ports(&self) -> &[Port] {
        self.0
    }
    fn process(&mut self, _: &Block, _: &Inputs<'_>, _: &mut Outputs<'_>) {}
}

/// Two media, defined here so the registry is tested with plain values.
struct Sound;
struct Light;
macro_rules! media {
    ($media:ident, $name:literal) => {
        impl processor::Media for $media {
            const NAME: &'static str = $name;
            const FAN_IN: bool = true;
            type Buffer = ();
            type Delay = ();
            fn buffer(_: &processor::Format) {}
            fn clear(_: &mut (), _: u32) {}
            fn merge(_: &mut (), _: &(), _: u32) {}
            fn delay_line(_: u32, _: &processor::Format) {}
            fn delay(_: &mut (), _: &mut (), _: u32) {}
        }
    };
}
media!(Sound, "sound");
media!(Light, "light");
const SOUND: &[Port] = &[Port::output::<Sound>("out")];
const LIGHT: &[Port] = &[Port::output::<Light>("out")];

/// A kind whose player declares `declared` and makes a processor with `made`.
struct Kind(&'static str, &'static [Port], &'static [Port]);
impl Kind {
    const fn whole(name: &'static str) -> Kind {
        Kind(name, SOUND, SOUND)
    }
}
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
    fn outputs(&self) -> &'static [Port] {
        self.1
    }
    fn player(&self) -> (Box<dyn Processor>, Box<dyn ItemPlayer>) {
        (Box::new(Silent(self.2)), Box::new(Kind::whole(self.0)))
    }
}
impl ItemPlayer for Kind {
    fn follow(&self, _: &[&Item], _: &Song<'_>) {}
}

#[test]
fn a_kind_missing_a_part_is_named() {
    let whole = ItemKinds::default()
        .with_document(Kind::whole("audio"))
        .with_player(Kind::whole("audio"));
    assert!(whole.missing_parts().is_empty());
    let half = whole.with_document(Kind::whole("cue")).with_player(Kind::whole("video"));
    assert_eq!(
        half.missing_parts(),
        vec![
            "the cue kind has a document part but no player".to_string(),
            "the video kind has a player but no document part".to_string()
        ]
    );
}

#[test]
fn a_player_that_doesnt_make_the_outputs_it_declares_is_named() {
    let lying = ItemKinds::default()
        .with_document(Kind::whole("cue"))
        .with_player(Kind("cue", LIGHT, SOUND));
    assert_eq!(
        lying.missing_parts(),
        ["the cue kind's player declares outputs its processor doesn't have".to_string()]
    );
    let none = ItemKinds::default()
        .with_document(Kind::whole("cue"))
        .with_player(Kind("cue", &[], SOUND));
    assert_eq!(
        none.missing_parts().len(),
        1,
        "an output it makes and doesn't declare is never routed"
    );
    let light = ItemKinds::default()
        .with_document(Kind::whole("cue"))
        .with_player(Kind("cue", LIGHT, LIGHT));
    assert!(light.missing_parts().is_empty(), "a kind may produce any media");
}

#[test]
fn a_song_places_an_item_by_its_own_timebase_else_its_tracks_else_the_projects() {
    let tempo = tempo_map::TempoMap::default();
    let tracks = track::Tracks::from_tracks([track::Track::new(TrackId(1), "one")]);
    let timebases = Timebases::from_parts(Timebase::Beats, [(TrackId(1), Timebase::BeatsPosition)], &tracks);
    let song = Song::new(&tempo, &timebases);
    let mut item = Item::new(ItemId(1), TrackId(1), "cue", 1.0, 1.0);
    assert_eq!(song.placed(&item).timebase, Timebase::BeatsPosition, "its track's");
    item.timebase = Some(Timebase::Time);
    assert_eq!(song.placed(&item).timebase, Timebase::Time, "its own");
    item.track = TrackId(2);
    item.timebase = None;
    assert_eq!(song.placed(&item).timebase, Timebase::Beats, "a track with none: the project's");
}

#[test]
fn an_item_plays_when_its_kind_is_known_and_its_fields_are_valid() {
    let kinds = ItemKinds::default().with_document(Kind::whole("audio"));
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
    assert_eq!(
        after(SetItemLane {
            id: id(1),
            lane: Some(lane(3))
        })
        .lane,
        Some(lane(3))
    );
    assert_eq!(after(SetItemLane { id: id(1), lane: None }).lane, None);
    assert_eq!(
        items().apply(&SetItemLane { id: id(9), lane: None }),
        Err(ItemError::NoSuchItem { id: id(9) })
    );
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
    assert_eq!(
        (take.rating, take.offset),
        (Some(Rating::Up(3)), 2.0),
        "made from the item's own content"
    );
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
        length: None,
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
        items
            .get(id(1))
            .unwrap()
            .take(lane(2))
            .unwrap()
            .markers
            .iter()
            .map(|mark| mark.id.0)
            .collect()
    };
    assert_eq!(at(&marked), [2, 1]);
    assert_eq!(
        marked.apply(&AddTakeMarker {
            id: id(1),
            lane: lane(2),
            marker: TakeMarker {
                length: Some(-0.5),
                ..marker(3, 5.0)
            },
        }),
        Err(ItemError::BadTakeMarker { at: -0.5 })
    );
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

// ── the fields beyond place, length, rate and fades ─────────────────────

#[test]
fn each_new_action_sets_its_field() {
    let shaped = after(SetFadeShape {
        id: id(1),
        end: FadeEnd::Out,
        shape: FadeShape::SlowStartEnd,
        curve: -0.5,
    });
    assert_eq!(
        (shaped.fade_out.shape, shaped.fade_out.curve, shaped.fade_in.shape),
        (FadeShape::SlowStartEnd, -0.5, FadeShape::Linear)
    );
    assert_eq!(after(SetItemOffset { id: id(1), offset: 3.0 }).offset, 3.0);
    assert_eq!(
        (
            after(SetItemOffset { id: id(1), offset: 3.0 }).position,
            after(SetItemOffset { id: id(1), offset: 3.0 }).length
        ),
        (10.0, 4.0),
        "the item stays"
    );
    assert_eq!(
        after(SetItemTimebase {
            id: id(1),
            timebase: Some(Timebase::Beats)
        })
        .timebase,
        Some(Timebase::Beats)
    );
    let own = Ruler::Own {
        bpm: 90.0,
        signature: tempo_map::TimeSignature::COMMON,
    };
    assert_eq!(after(SetItemRuler { id: id(1), ruler: own }).ruler, own);
    assert_eq!(after(SetSnapOffset { id: id(1), seconds: 1.5 }).snap_offset, 1.5);
    assert!(after(SetItemLock { id: id(1), locked: true }).locked);
    assert_eq!(after(SetItemGroup { id: id(1), group: Some(4) }).group, Some(4));
    assert!(after(SetLoopSource { id: id(1), looped: true }).loop_source);
    assert!(after(SetReverse { id: id(1), reversed: true }).reversed);
    assert_eq!(
        after(SetPitch {
            id: id(1),
            semitones: -12.5
        })
        .pitch,
        -12.5
    );
    assert!(
        !after(SetPreservePitch {
            id: id(1),
            preserve: false
        })
        .preserve_pitch
    );
    assert_eq!(
        after(SetItemColor {
            id: id(1),
            color: Some(0x7c3aed)
        })
        .color,
        Some(0x7c3aed)
    );
    assert_eq!(
        after(SetItemNotes {
            id: id(1),
            notes: "take 3".to_string()
        })
        .notes,
        "take 3"
    );
}

#[test]
fn a_new_fade_length_keeps_its_shape() {
    let items = items()
        .apply(&SetFadeShape {
            id: id(1),
            end: FadeEnd::In,
            shape: FadeShape::FastStart,
            curve: 0.0,
        })
        .unwrap()
        .apply(&SetFades {
            id: id(1),
            fade_in: 1.0,
            fade_out: 0.0,
        })
        .unwrap();
    assert_eq!(
        items.get(id(1)).unwrap().fade_in,
        Fade {
            seconds: 1.0,
            shape: FadeShape::FastStart,
            curve: 0.0
        }
    );
}

#[test]
fn reapers_fade_shape_numbers_read_and_write_back() {
    for n in [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 1.1] {
        assert_eq!(FadeShape::from_reaper(n).to_reaper(), n);
    }
    assert_eq!(FadeShape::from_reaper(1.0), FadeShape::FastStart);
    assert_eq!(FadeShape::from_reaper(99.0), FadeShape::Linear);
    // REAPER's renders: 5.1 plays as 6, the other tenths as their whole number.
    assert_eq!(FadeShape::from_reaper(5.1), FadeShape::SlowStartEndSteep);
    assert_eq!(FadeShape::from_reaper(3.1), FadeShape::FastStartSteep);
    assert_eq!(FadeShape::from_reaper(0.1), FadeShape::Linear);
}

#[test]
fn the_new_actions_refuse_what_they_cant_hold() {
    let refused = |action: ItemAction| items().apply(&action).unwrap_err();
    assert_eq!(
        refused(SetFadeShape {
            id: id(1),
            end: FadeEnd::In,
            shape: FadeShape::Linear,
            curve: 2.0
        }),
        ItemError::CurveOutOfRange { curve: 2.0 }
    );
    assert_eq!(
        refused(SetItemOffset { id: id(1), offset: -1.0 }),
        ItemError::BeforeItsContent { id: id(1) }
    );
    assert_eq!(
        refused(SetItemRuler {
            id: id(1),
            ruler: Ruler::Own {
                bpm: 0.0,
                signature: tempo_map::TimeSignature::COMMON
            }
        }),
        ItemError::BadRuler
    );
    assert_eq!(
        refused(SetSnapOffset { id: id(1), seconds: 5.0 }),
        ItemError::SnapOutside { id: id(1), seconds: 5.0 }
    );
    assert_eq!(
        refused(SetPitch {
            id: id(1),
            semitones: 49.0
        }),
        ItemError::PitchOutOfRange { semitones: 49.0 }
    );
    assert_eq!(
        refused(SetItemColor {
            id: id(1),
            color: Some(0x100_0000)
        }),
        ItemError::NotAColor { color: 0x100_0000 }
    );
    assert_eq!(
        refused(RemoveStretchMarker { id: id(1), index: 0 }),
        ItemError::NoSuchStretchMarker { id: id(1), index: 0 }
    );
    assert_eq!(
        refused(SetStretchMarker {
            id: id(1),
            index: 0,
            marker: StretchMarker::new(0.0, 0.0)
        }),
        ItemError::NoSuchStretchMarker { id: id(1), index: 0 }
    );
    assert_eq!(
        refused(SetItemNotes {
            id: id(9),
            notes: String::new()
        }),
        ItemError::NoSuchItem { id: id(9) }
    );
}

#[test]
fn a_locked_item_cant_be_moved_reshaped_or_retimed_but_can_be_muted_coloured_and_removed() {
    let locked = items().apply(&SetItemLock { id: id(1), locked: true }).unwrap();
    for action in [
        MoveItem {
            id: id(1),
            track: TrackId(1),
            position: 0.0,
        },
        TrimItem {
            id: id(1),
            start: 11.0,
            end: 12.0,
        },
        SplitItem {
            id: id(1),
            at: 12.0,
            new_id: id(2),
        },
        SetRate { id: id(1), rate: 2.0 },
        SetFades {
            id: id(1),
            fade_in: 0.0,
            fade_out: 0.0,
        },
        SetItemOffset { id: id(1), offset: 0.0 },
        SetItemTimebase { id: id(1), timebase: None },
        AddStretchMarker {
            id: id(1),
            marker: StretchMarker::new(1.0, 3.0),
        },
    ] {
        assert_eq!(locked.apply(&action), Err(ItemError::Locked { id: id(1) }), "{action:?}");
    }
    for action in [
        SetItemMute { id: id(1), muted: true },
        SetItemColor { id: id(1), color: None },
        SetItemLock { id: id(1), locked: false },
        RemoveItem { id: id(1) },
    ] {
        assert!(locked.apply(&action).is_ok(), "{action:?}");
    }
}

#[test]
fn stretch_markers_stay_in_order_and_follow_trims_splits_and_slips() {
    let with = items()
        .apply(&AddStretchMarker {
            id: id(1),
            marker: StretchMarker::new(3.0, 5.5),
        })
        .unwrap()
        .apply(&AddStretchMarker {
            id: id(1),
            marker: StretchMarker::new(1.0, 3.0),
        })
        .unwrap();
    let markers = |items: &Items, n: u64| items.get(id(n)).unwrap().stretch_markers.clone();
    assert_eq!(
        markers(&with, 1),
        [StretchMarker::new(1.0, 3.0), StretchMarker::new(3.0, 5.5)],
        "kept in order"
    );
    assert_eq!(
        with.apply(&AddStretchMarker {
            id: id(1),
            marker: StretchMarker::new(2.0, 6.0)
        }),
        Err(ItemError::StretchMarkersOutOfOrder { id: id(1) }),
        "a source behind a later marker's"
    );
    assert_eq!(
        with.apply(&SetStretchMarker {
            id: id(1),
            index: 0,
            marker: StretchMarker {
                slope: 2.0,
                ..StretchMarker::new(1.0, 3.0)
            }
        }),
        Err(ItemError::StretchMarkersOutOfOrder { id: id(1) })
    );
    let moved = with
        .apply(&SetStretchMarker {
            id: id(1),
            index: 0,
            marker: StretchMarker::new(1.5, 3.0),
        })
        .unwrap();
    assert_eq!(markers(&moved, 1)[0].position, 1.5);
    assert_eq!(
        markers(&with.apply(&RemoveStretchMarker { id: id(1), index: 0 }).unwrap(), 1).len(),
        1
    );
    // Trimming the start 1 s later: each marker stays at its place in the song.
    let trimmed = with
        .apply(&TrimItem {
            id: id(1),
            start: 11.0,
            end: 14.0,
        })
        .unwrap();
    assert_eq!(markers(&trimmed, 1)[1].position, 2.0);
    let split = with
        .apply(&SplitItem {
            id: id(1),
            at: 12.0,
            new_id: id(2),
        })
        .unwrap();
    assert_eq!(markers(&split, 2)[1].position, 1.0);
    // Slipping moves the content under the item, markers with it.
    let slipped = with.apply(&SetItemOffset { id: id(1), offset: 2.5 }).unwrap();
    assert_eq!(markers(&slipped, 1)[0].source, 3.5);
}

#[test]
fn a_snap_offset_stays_inside_its_item_after_a_trim_or_a_split() {
    let snapped = items().apply(&SetSnapOffset { id: id(1), seconds: 3.0 }).unwrap();
    let trimmed = snapped
        .apply(&TrimItem {
            id: id(1),
            start: 11.0,
            end: 12.0,
        })
        .unwrap();
    assert_eq!(trimmed.get(id(1)).unwrap().snap_offset, 1.0);
    let split = snapped
        .apply(&SplitItem {
            id: id(1),
            at: 12.0,
            new_id: id(2),
        })
        .unwrap();
    assert_eq!(
        (split.get(id(1)).unwrap().snap_offset, split.get(id(2)).unwrap().snap_offset),
        (2.0, 0.0)
    );
}

#[test]
fn a_merged_item_with_a_bad_new_field_is_left_out() {
    for bad in [
        Item { pitch: 100.0, ..faded() },
        Item {
            snap_offset: -1.0,
            ..faded()
        },
        Item {
            stretch_markers: vec![StretchMarker::new(2.0, 1.0), StretchMarker::new(1.0, 2.0)],
            ..faded()
        },
        Item {
            ruler: Ruler::Own {
                bpm: 5000.0,
                signature: tempo_map::TimeSignature::COMMON,
            },
            ..faded()
        },
        Item {
            fade_in: Fade {
                curve: 3.0,
                ..Fade::linear(0.5)
            },
            ..faded()
        },
    ] {
        assert!(Items::from_items([bad]).all().is_empty());
    }
}

#[test]
fn slip_moves_the_content_under_the_edges_or_is_refused_before_it() {
    let slipped = after(SlipItem { id: id(1), by: 0.5 });
    assert_eq!((slipped.position, slipped.length, slipped.offset), (10.0, 4.0, 2.5));
    let faster = Items::from_items([Item { rate: 2.0, ..faded() }]);
    let slipped = faster.apply(&SlipItem { id: id(1), by: -1.0 }).unwrap();
    assert_eq!(
        slipped.get(id(1)).unwrap().offset,
        0.0,
        "a second of timeline is two of content at rate 2"
    );
    assert_eq!(
        items().apply(&SlipItem { id: id(1), by: -2.5 }),
        Err(ItemError::BeforeItsContent { id: id(1) })
    );
    assert_eq!(
        items().apply(&SlipItem { id: id(1), by: f64::NAN }),
        Err(ItemError::BeforeItsContent { id: id(1) })
    );
    assert_eq!(
        items().apply(&SlipItem { id: id(9), by: 0.0 }),
        Err(ItemError::NoSuchItem { id: id(9) })
    );
}

#[test]
fn takes_are_kept_in_lane_order_however_they_are_made() {
    use comping::LaneId;
    let items = Items::from_items([faded()]);
    // Rated first on lane 7, then set on lane 3, then a marker on lane 5.
    let items = items
        .apply(&RateTake {
            id: id(1),
            lane: LaneId(7),
            rating: Some(Rating::Up(2)),
        })
        .unwrap();
    let items = items
        .apply(&SetTake {
            id: id(1),
            take: Take::new(LaneId(3), 0.0, KindData::new()),
        })
        .unwrap();
    let items = items
        .apply(&AddTakeMarker {
            id: id(1),
            lane: LaneId(5),
            marker: TakeMarker {
                length: None,
                id: TakeMarkerId(1),
                at: 0.5,
                name: "x".into(),
                color: None,
            },
        })
        .unwrap();
    let lanes: Vec<u64> = items.get(id(1)).unwrap().takes.iter().map(|take| take.lane.0).collect();
    assert_eq!(lanes, [3, 5, 7]);
    // And whatever a merge leaves, read back in that order, each lane once.
    let mut merged = faded();
    merged.takes = vec![
        Take::new(LaneId(9), 0.0, KindData::new()),
        Take::new(LaneId(2), 0.0, KindData::new()),
        Take::new(LaneId(9), 1.0, KindData::new()),
    ];
    let lanes: Vec<u64> = Items::from_items([merged]).all()[0].takes.iter().map(|take| take.lane.0).collect();
    assert_eq!(lanes, [2, 9]);
}

#[test]
fn a_rating_is_valid_from_one_to_five_stars_or_down() {
    assert!(Rating::Up(1).is_valid() && Rating::Up(5).is_valid() && Rating::Down.is_valid());
    assert!(!Rating::Up(0).is_valid() && !Rating::Up(6).is_valid());
}

/// Items added out of id order are kept in id order (a lookup is a binary
/// search), and an update that changes nothing leaves them as they were.
#[test]
fn items_stay_in_id_order_and_an_update_changes_only_what_it_returns() {
    let mut items = Items::default();
    for id in [30, 10, 20] {
        items
            .apply_in_place(&ItemAction::AddItem {
                item: Item::new(ItemId(id), TrackId(1), "audio", 0.0, 1.0),
            })
            .unwrap();
    }
    assert_eq!(items.all().iter().map(|item| item.id.0).collect::<Vec<_>>(), [10, 20, 30]);
    assert_eq!(items.get(ItemId(20)).map(|item| item.id), Some(ItemId(20)));
    assert_eq!(items.get(ItemId(25)), None);
    let before = items.clone();
    items.update(|_| None);
    assert_eq!(items, before);
    items.update(|item| {
        (item.id == ItemId(20)).then(|| Item {
            muted: true,
            ..item.clone()
        })
    });
    assert_eq!(items.all().iter().map(|item| item.muted).collect::<Vec<_>>(), [false, true, false]);
    assert_eq!(
        before.all().iter().filter(|item| item.muted).count(),
        0,
        "a copy taken before is its own"
    );
    assert_eq!(
        items.apply_in_place(&ItemAction::AddItem {
            item: Item::new(ItemId(10), TrackId(1), "audio", 0.0, 1.0)
        }),
        Err(ItemError::ItemExists { id: ItemId(10) })
    );
}

#[test]
fn placing_an_item_moves_it_and_crossfades_it_with_what_it_overlaps() {
    let track = TrackId(1);
    let items = Items::default()
        .apply(&AddItem {
            item: Item::new(ItemId(1), track, "audio", 2.0, 4.0),
        })
        .and_then(|items| {
            items.apply(&AddItem {
                item: Item::new(ItemId(2), track, "audio", 7.0, 2.0),
            })
        })
        .expect("two items");
    // The first, 2 s to 6 s, put at 4 s: 4 s to 8 s, over the second (7 s to 9 s) by 1 s.
    let place = ItemAction::PlaceItem {
        id: ItemId(1),
        track,
        position: 4.0,
        copy: None,
    };
    assert_eq!(
        items.placing(&place).expect("a placing"),
        [
            ItemAction::MoveItem {
                id: ItemId(1),
                track,
                position: 4.0
            },
            ItemAction::SetFades {
                id: ItemId(1),
                fade_in: 0.0,
                fade_out: 1.0
            },
            ItemAction::SetFades {
                id: ItemId(2),
                fade_in: 1.0,
                fade_out: 0.0
            },
        ]
    );
    let after = items.apply(&place).expect("placed");
    assert_eq!(
        after.get(ItemId(1)).map(|item| (item.position, item.fade_out.seconds)),
        Some((4.0, 1.0))
    );
    // A copy goes there instead, the original staying.
    let copied = items
        .apply(&ItemAction::PlaceItem {
            id: ItemId(1),
            track,
            position: 10.0,
            copy: Some(ItemId(3)),
        })
        .expect("copied");
    assert_eq!(copied.get(ItemId(3)).map(|item| item.position), Some(10.0));
    assert_eq!(copied.get(ItemId(1)).map(|item| item.position), Some(2.0));
    // Refused as a move is: nothing to place.
    assert_eq!(
        items.apply(&ItemAction::PlaceItem {
            id: ItemId(9),
            track,
            position: 0.0,
            copy: None
        }),
        Err(ItemError::NoSuchItem { id: ItemId(9) })
    );
}

#[test]
fn an_item_put_inside_a_longer_one_keeps_its_own_fades_and_so_does_the_longer() {
    let track = TrackId(1);
    let long = Item::new(ItemId(1), track, "audio", 0.0, 60.0);
    let short = Item::new(ItemId(2), track, "audio", 70.0, 4.0);
    let items = [long, short]
        .into_iter()
        .try_fold(Items::default(), |items, item| items.apply(&AddItem { item }))
        .expect("two items");
    let fades = |items: &Items, id| items.get(ItemId(id)).map(|item| (item.fade_in.seconds, item.fade_out.seconds));
    let place = |id, position| ItemAction::PlaceItem {
        id: ItemId(id),
        track,
        position,
        copy: None,
    };
    // The short one into the long one, or to its start; the long one over the
    // short one, or to its start.
    for placed in [place(2, 20.0), place(2, 0.0), place(1, 30.0), place(1, 70.0)] {
        let after = items.apply(&placed).expect("placed");
        assert_eq!(
            (fades(&after, 1), fades(&after, 2)),
            (Some((0.0, 0.0)), Some((0.0, 0.0))),
            "{placed:?}"
        );
    }
}

#[test]
fn a_fades_curve_bends_it_as_reaper_does() {
    // REAPER 7's renders of a constant signal, a 1 s fade in at 48 kHz, at
    // x = 0.1, 0.25, 0.5, 0.75 and 0.9 of the way (fades/renders).
    let measured: [(FadeShape, f64, [f64; 5]); 6] = [
        (FadeShape::Linear, 0.5, [0.05005, 0.12695, 0.28125, 0.53320, 0.77805]),
        (FadeShape::Linear, -1.0, [0.34390, 0.68359, 0.93750, 0.99609, 0.99990]),
        (FadeShape::FastEnd, 0.25, [0.07750, 0.20312, 0.43750, 0.70312, 0.87750]),
        (FadeShape::FastEnd, -0.5, [0.14500, 0.34375, 0.62500, 0.84375, 0.94500]),
        (FadeShape::FastStartSteep, -0.25, [0.16097, 0.35840, 0.60938, 0.81152, 0.92497]),
        (FadeShape::FastStart, 0.5, [0.09505, 0.22070, 0.40625, 0.62695, 0.82305]),
    ];
    for (shape, curve, levels) in measured {
        for (x, reaper) in [0.1, 0.25, 0.5, 0.75, 0.9].into_iter().zip(levels) {
            let level = shape.bent(x, curve);
            assert!(
                (level - reaper).abs() < 1e-5,
                "{shape:?} at curve {curve}, {x}: {level} against REAPER's {reaper}"
            );
        }
    }
    assert_eq!(
        FadeShape::SlowStartEnd.bent(0.5, 0.5),
        FadeShape::SlowStartEnd.level(0.5),
        "not measured: played at curve 0"
    );
    assert!(!FadeShape::FastStart.bends(-0.5) && FadeShape::FastStart.bends(0.5));
}

/// What `item` plays at `t`, by where each of its stretch markers and its
/// content's start are: as a player reads it, backwards from its end.
fn media_at(item: &Item, offset: f64, t: f64) -> f64 {
    let into = if item.reversed { item.end() - t } else { t - item.position };
    offset + into * item.rate
}

#[test]
fn a_cut_leaves_what_it_plays_where_it_was_whichever_way_it_plays() {
    for reversed in [false, true] {
        let whole = Item {
            reversed,
            rate: 2.0,
            takes: vec![Take::new(LaneId(2), 7.0, KindData::new())],
            stretch_markers: vec![StretchMarker::new(1.0, 3.0), StretchMarker::new(5.0, 7.5)],
            snap_offset: 1.5,
            fade_in: Fade::NONE,
            fade_out: Fade::NONE,
            ..faded()
        };
        let all = Items::from_items([whole.clone()]);
        let trim = |start, end| all.apply(&TrimItem { id: id(1), start, end }).expect("trims");
        let cuts = [
            trim(11.0, 14.0),
            trim(10.0, 12.5),
            trim(10.5, 13.5),
            all.apply(&SplitItem {
                id: id(1),
                at: 11.25,
                new_id: id(2),
            })
            .expect("splits"),
        ];
        for piece in cuts.iter().flat_map(|cut| cut.all()) {
            for t in [piece.position, (piece.position + piece.end()) / 2.0, piece.end()] {
                let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-9, "reversed {reversed}, at {t}: {a}, was {b}");
                near(media_at(piece, piece.offset, t), media_at(&whole, whole.offset, t));
                near(media_at(piece, piece.takes[0].offset, t), media_at(&whole, 7.0, t));
                // A marker is as far from what plays at `t` as it was.
                let played = |item: &Item| media_at(item, 0.0, t) - item.stretch_markers[1].position;
                near(played(piece), played(&whole));
                near(piece.content_time(t), media_at(piece, piece.offset, t));
                near(piece.timeline_time(piece.content_time(t)), t);
            }
        }
        // Where it snaps is a place in the song.
        assert_eq!(cuts[0].all()[0].snap_offset, 0.5);
        assert_eq!(cuts[1].all()[0].snap_offset, 1.5);
    }
}

#[test]
fn an_item_is_pulled_out_as_far_as_its_content_starts_at_its_end_when_backwards() {
    // 2 s of content before what it plays.
    assert_eq!(faded().room(), (2.0, f64::INFINITY));
    let backwards = Item { reversed: true, ..faded() };
    assert_eq!(backwards.room(), (f64::INFINITY, 2.0));
    let all = Items::from_items([backwards]);
    let trim = |start, end| all.apply(&TrimItem { id: id(1), start, end });
    assert_eq!(trim(10.0, 16.0).expect("to its content's start").all()[0].offset, 0.0);
    assert_eq!(trim(10.0, 16.5), Err(ItemError::BeforeItsContent { id: id(1) }));
    assert_eq!(trim(5.0, 14.0).expect("no start there").all()[0].offset, 2.0);
}

#[test]
fn notes_and_pictures_are_cut_forwards_whatever_they_say() {
    let notes = Item {
        kind: "midi".to_string(),
        reversed: true,
        ..faded()
    };
    assert!(!notes.backwards());
    let all = Items::from_items([notes]);
    let split = all
        .apply(&SplitItem {
            id: id(1),
            at: 11.0,
            new_id: id(2),
        })
        .expect("splits");
    assert_eq!([split.all()[0].offset, split.all()[1].offset], [2.0, 3.0]);
}

#[test]
fn a_slice_cut_right_where_a_fade_ends_is_there_when_the_song_opens_again() {
    let mut cuts = 0;
    for step in 0..400 {
        let position = 100.0 + f64::from(step) * 0.317_3;
        let (fade, length) = (0.002 + f64::from(step % 7) * 0.001_3, 0.21 + f64::from(step % 11) * 0.013);
        let item = Item {
            offset: position,
            fade_in: Fade::linear(fade),
            fade_out: Fade::linear(fade),
            ..Item::new(id(1), TrackId(1), "audio", position, length)
        };
        for at in [position + fade, item.end() - fade] {
            let action = SplitItem {
                id: id(1),
                at,
                new_id: id(2),
            };
            let Ok(split) = Items::from_items([item.clone()]).apply(&action) else {
                continue;
            };
            cuts += 1;
            assert!(split.all().iter().all(Item::is_valid), "cut at {at}: {split:?}");
            assert_eq!(Items::from_items(split.all().iter().cloned()), split, "cut at {at}, opened again");
        }
    }
    assert!(cuts > 500, "{cuts} cuts made");
}

#[test]
fn an_item_one_person_shortens_while_another_draws_its_fade_out_is_kept() {
    let merged = Item {
        fade_in: Fade::linear(1.0),
        fade_out: Fade::linear(3.0),
        snap_offset: 3.0,
        ..Item::new(id(1), TrackId(1), "audio", 10.0, 2.0)
    };
    let kept = Items::from_items([merged]).get(id(1)).cloned().expect("the item");
    assert!(kept.is_valid());
    assert_eq!((kept.fade_in.seconds, kept.fade_out.seconds, kept.snap_offset), (0.5, 1.5, 2.0));
}

#[test]
fn a_new_rate_keeps_the_snap_point_on_its_place_in_the_content() {
    let snapping = items().apply(&SetSnapOffset { id: id(1), seconds: 3.0 }).unwrap();
    let faster = snapping.apply(&SetRate { id: id(1), rate: 2.0 }).unwrap();
    assert_eq!(faster.get(id(1)).unwrap().snap_offset, 1.5);
}

#[test]
fn overlapping_fades_survive_an_import_and_rebuild_only_when_requested() {
    let mut clip = Item::new(id(1), TrackId(1), "audio", 1.0, 0.002);
    clip.fade_in = Fade::linear(0.01);
    clip.fade_out = Fade::linear(0.001);
    assert!(!clip.is_valid());
    clip.keep_overlapping_fades();
    assert!(clip.is_valid());
    assert_eq!(Items::from_items([clip.clone()]).get(id(1)), Some(&clip));
    clip.fade_in.seconds = f64::INFINITY;
    assert!(!clip.is_valid());
}
