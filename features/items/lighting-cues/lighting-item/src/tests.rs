extern crate std;

use alloc::{string::ToString, vec};

use item::{Item, ItemAction, ItemId, Items};
use show::{Cue, CueId, CueList, CueListId};
use tempo_map::{TempoMap, TimeSignature};
use time::Seconds;
use track::TrackId;

use super::{Edit::*, *};

const WASH: LaneId = LaneId(1);
const MOVERS: LaneId = LaneId(2);
const HITS: LaneId = LaneId(3);
const SHOW: CueListId = CueListId(1);

fn tempo() -> TempoMap {
    TempoMap::constant(120.0, TimeSignature::default())
}

fn effect(name: &str) -> ClipContent {
    ClipContent::Effect {
        effect: name.into(),
        bars: Some(1.0),
        params: BTreeMap::from([("depth".to_string(), 0.5)]),
        tricks: None,
        trick_preset: None,
        timing: TimingOverride::default(),
    }
}

/// The worked example. At 120 bpm in 4/4 (a beat is half a second):
///
/// - lane **Wash**, on group "Washers": cue "Verse" for bars 1–4 (beats
///   0–16) fading in over 2 beats, then cue "Chorus" for bars 5–8 fading in
///   over 1;
/// - lane **Movers**, on role "Movers": the "circle" effect, one bar
///   (4 beats) a cycle, looped, beats 8–24 at 80 %, fading out over its
///   last 4 beats;
/// - lane **Hits**: a white colour preset for the last beat of bar 4,
///   highest-wins, priority 3, over everything.
fn example() -> LightingItem {
    let mut item = LightingItem {
        lanes: vec![
            Lane {
                target: Some(Target::Group("Washers".into())),
                ..Lane::new(WASH, "Wash")
            },
            Lane {
                target: Some(Target::Role("Movers".into())),
                ..Lane::new(MOVERS, "Movers")
            },
            Lane::new(HITS, "Hits"),
        ],
        clips: BTreeMap::new(),
    };
    let clips = [
        Clip {
            fade_in: 2.0,
            ..Clip::new(ClipId(1), WASH, 0.0, 16.0, ClipContent::Cue { list: SHOW, cue: CueId(1) })
        },
        Clip {
            fade_in: 1.0,
            ..Clip::new(ClipId(2), WASH, 16.0, 16.0, ClipContent::Cue { list: SHOW, cue: CueId(2) })
        },
        Clip {
            looped: true,
            intensity: 0.8,
            fade_out: 4.0,
            ..Clip::new(ClipId(3), MOVERS, 8.0, 16.0, effect("circle"))
        },
        Clip {
            blend: Blend::Htp,
            priority: 3,
            ..Clip::new(
                ClipId(4),
                HITS,
                15.0,
                1.0,
                ClipContent::Preset {
                    kind: PresetKind::Colour,
                    name: "White".into(),
                    palettes: Palettes::default(),
                },
            )
        },
    ];
    for clip in clips {
        item = item.apply(&AddClip { clip }).unwrap();
    }
    item
}

fn items() -> Items {
    Items::from_items([
        example().item(ItemId(1), TrackId(1), 0.0, 16.0),
        LightingItem::default().item(ItemId(2), TrackId(1), 20.0, 4.0),
        Item::new(ItemId(3), TrackId(1), "audio", 0.0, 1.0),
    ])
}

fn nested_none(_: ItemId) -> Option<LightingItem> {
    None
}

/// `(clip, at, level)` of each contribution, rounded to 1/1000.
fn summary(contributions: &[Contribution]) -> Vec<(u32, f64, f64)> {
    let round = |x: f64| (x * 1000.0).round() / 1000.0;
    contributions.iter().map(|c| (c.path[0].0, round(c.at), round(c.level))).collect()
}

#[test]
fn the_worked_example_at_three_times() {
    let item = example().item(ItemId(1), TrackId(1), 0.0, 16.0);
    let lighting = LightingItem::from_data(&item.data).unwrap();
    let at = |seconds| lighting.contributions(&item, Seconds(seconds), &tempo(), &nested_none);

    // 1 s, beat 2: the verse cue, its 2-beat fade just done.
    let one = at(1.0);
    assert_eq!(summary(&one), [(1, 2.0, 1.0)]);
    assert_eq!(one[0].target, Some(Target::Group("Washers".into())));

    // 7.75 s, beat 15.5: the verse; the circle 3.5 beats into its fourth
    // cycle at 80 %; the white hit on top (priority 3 comes last).
    let two = at(7.75);
    assert_eq!(summary(&two), [(1, 15.5, 1.0), (3, 3.5, 0.8), (4, 0.5, 1.0)]);
    assert_eq!(two[1].target, Some(Target::Role("Movers".into())));
    assert_eq!((two[2].blend, two[2].priority), (Blend::Htp, 3));

    // 11.5 s, beat 23: the chorus 7 beats in; the circle fading out, one
    // beat of its four left: 0.8 × 0.25.
    let three = at(11.5);
    assert_eq!(summary(&three), [(2, 7.0, 1.0), (3, 3.0, 0.2)]);
    assert_eq!(three[0].content, ClipContent::Cue { list: SHOW, cue: CueId(2) });

    // Outside the item, nothing.
    assert!(at(16.0).is_empty() && at(-1.0).is_empty());
}

#[test]
fn a_tempo_change_moves_every_clip_with_the_music() {
    let item = example().item(ItemId(1), TrackId(1), 0.0, 32.0);
    let lighting = example();
    let slow = TempoMap::constant(60.0, TimeSignature::default());
    // At 60 bpm beat 15.5 is at 15.5 s: the same three clips as at 7.75 s at 120.
    let contributions = lighting.contributions(&item, Seconds(15.5), &slow, &nested_none);
    assert_eq!(summary(&contributions).iter().map(|c| c.0).collect::<Vec<_>>(), [1, 3, 4]);
}

#[test]
fn the_items_position_offset_rate_mute_and_fades_apply() {
    let mut item = example().item(ItemId(1), TrackId(1), 10.0, 16.0);
    let lighting = example();
    let at = |item: &Item, seconds| lighting.contributions(item, Seconds(seconds), &tempo(), &nested_none);
    assert_eq!(summary(&at(&item, 11.0)), [(1, 2.0, 1.0)], "1 s into the item is beat 2");
    item.offset = 4.0;
    assert_eq!(summary(&at(&item, 10.0))[0].1, 8.0, "4 s of content skipped is 8 beats");
    item.offset = 0.0;
    item.rate = 2.0;
    assert_eq!(summary(&at(&item, 11.0))[0].1, 4.0, "twice as fast");
    item.rate = 1.0;
    item.fade_in = item::Fade {
        seconds: 2.0,
        ..item::Fade::default()
    };
    assert_eq!(summary(&at(&item, 11.0))[0].2, 0.5, "half way through the item's fade in");
    item.muted = true;
    assert!(at(&item, 11.0).is_empty());
}

#[test]
fn muted_lanes_and_clips_play_nothing() {
    let quiet = example().apply(&SetLaneMuted { lane: MOVERS, muted: true }).unwrap();
    assert_eq!(summary(&quiet.contributions_at(15.5, &nested_none)).len(), 2);
    let quiet = example()
        .apply(&SetClipMuted {
            clip: ClipId(4),
            muted: true,
        })
        .unwrap();
    assert_eq!(summary(&quiet.contributions_at(15.5, &nested_none)).len(), 2);
}

#[test]
fn a_nested_item_is_opened_with_its_clips_levels_and_the_lanes_target() {
    // A two-clip item (an 8-beat chase), looped inside the movers lane at
    // half intensity.
    let mut inner = LightingItem {
        lanes: vec![Lane::new(LaneId(1), "inner")],
        clips: BTreeMap::new(),
    };
    for (id, start) in [(1, 0.0), (2, 4.0)] {
        inner = inner
            .apply(&AddClip {
                clip: Clip::new(ClipId(id), LaneId(1), start, 4.0, ClipContent::Look { look: "a".into() }),
            })
            .unwrap();
    }
    let outer = LightingItem {
        lanes: vec![Lane {
            target: Some(Target::Group("Movers".into())),
            ..Lane::new(MOVERS, "Movers")
        }],
        clips: BTreeMap::from([(
            ClipId(9),
            Clip {
                looped: true,
                intensity: 0.5,
                ..Clip::new(ClipId(9), MOVERS, 0.0, 32.0, ClipContent::Item { item: ItemId(7) })
            },
        )]),
    };
    let lookup = |id: ItemId| (id == ItemId(7)).then(|| inner.clone());
    let at_13 = outer.contributions_at(13.0, &lookup);
    assert_eq!(at_13.len(), 1);
    assert_eq!(
        at_13[0].path,
        [ClipId(9), ClipId(2)],
        "13 beats is 5 into the second loop: the second clip"
    );
    assert_eq!((at_13[0].at, at_13[0].level), (1.0, 0.5));
    assert_eq!(at_13[0].target, Some(Target::Group("Movers".into())));
}

#[test]
fn data_round_trips_one_field_per_fact() {
    let data = example().to_data();
    assert_eq!(LightingItem::from_data(&data), Some(example()));
    assert_eq!(data.get("clip.3.speed"), Some(&item::KindValue::Number(1.0)));
    assert_eq!(data.get("clip.3.param.depth"), Some(&item::KindValue::Number(0.5)));
    assert_eq!(data.get("lane.2.target"), Some(&item::KindValue::Text("role:Movers".into())));
    // Two people changing two fields of one clip both keep their change:
    // the fields are separate entries a merge keeps side by side.
    let mut merged = data.clone();
    merged.insert("clip.3.speed".into(), item::KindValue::Number(2.0));
    merged.insert("clip.3.intensity".into(), item::KindValue::Number(0.4));
    let both = LightingItem::from_data(&merged).unwrap();
    assert_eq!(
        (both.clip(ClipId(3)).unwrap().speed, both.clip(ClipId(3)).unwrap().intensity),
        (2.0, 0.4)
    );
    // A field a merge left unreadable makes the item unplayable, not wrong.
    merged.insert("clip.3.speed".into(), item::KindValue::Text("fast".into()));
    assert_eq!(LightingItem::from_data(&merged), None);
    merged.insert("clip.3.speed".into(), item::KindValue::Number(1.0));
    merged.remove("lane.2.name");
    assert_eq!(LightingItem::from_data(&merged), None);
    assert_eq!(LightingItem::from_data(&item::KindData::new()), Some(LightingItem::default()));
}

#[test]
fn lanes_are_added_renamed_targeted_moved_locked_and_removed() {
    let item = example()
        .apply(&AddLane {
            lane: LaneId(4),
            name: "Strobes".into(),
            index: 0,
        })
        .unwrap();
    assert_eq!(item.lanes[0].id, LaneId(4));
    let item = item
        .apply(&RenameLane {
            lane: LaneId(4),
            name: "Blinders".into(),
        })
        .unwrap();
    let item = item
        .apply(&SetLaneTarget {
            lane: LaneId(4),
            target: Some(Target::Fixtures(vec![5, 6])),
        })
        .unwrap();
    let item = item.apply(&MoveLane { lane: LaneId(4), index: 9 }).unwrap();
    assert_eq!(
        item.lanes.last().map(|l| (l.name.as_str(), l.target.clone())),
        Some(("Blinders", Some(Target::Fixtures(vec![5, 6]))))
    );
    let item = item.apply(&SetLaneLocked { lane: WASH, locked: true }).unwrap();
    assert_eq!(
        item.apply(&DeleteClip { clip: ClipId(1) }),
        Err(LightingItemError::LaneLocked { lane: WASH })
    );
    assert_eq!(
        item.apply(&RemoveLane { lane: WASH }),
        Err(LightingItemError::LaneLocked { lane: WASH })
    );
    let item = item.apply(&RemoveLane { lane: MOVERS }).unwrap();
    assert!(item.clip(ClipId(3)).is_none(), "a lane goes with its clips");
    assert_eq!(
        example().apply(&AddLane {
            lane: WASH,
            name: "x".into(),
            index: 0
        }),
        Err(LightingItemError::LaneTaken { lane: WASH })
    );
    assert_eq!(
        example().apply(&RenameLane {
            lane: LaneId(9),
            name: "x".into()
        }),
        Err(LightingItemError::NoSuchLane { lane: LaneId(9) })
    );
}

#[test]
fn clips_are_moved_resized_split_duplicated_and_deleted() {
    let moved = example()
        .apply(&MoveClip {
            clip: ClipId(4),
            lane: HITS,
            start: 31.0,
        })
        .unwrap();
    assert_eq!(moved.clip(ClipId(4)).unwrap().start, 31.0);

    let resized = example()
        .apply(&ResizeClip {
            clip: ClipId(3),
            start: 10.0,
            end: 24.0,
        })
        .unwrap();
    let clip = resized.clip(ClipId(3)).unwrap();
    assert_eq!(
        (clip.start, clip.length, clip.offset),
        (10.0, 14.0, 2.0),
        "the content stays where it was"
    );

    let split = example()
        .apply(&SplitClip {
            clip: ClipId(3),
            at: 12.0,
            new_id: ClipId(5),
        })
        .unwrap();
    let (left, right) = (split.clip(ClipId(3)).unwrap(), split.clip(ClipId(5)).unwrap());
    assert_eq!((left.length, left.fade_out), (4.0, 0.0));
    assert_eq!((right.start, right.length, right.offset, right.fade_out), (12.0, 12.0, 4.0, 4.0));
    let same = |item: &LightingItem, beat| summary(&item.contributions_at(beat, &nested_none));
    for beat in [9.0, 13.0, 22.0] {
        let (a, b) = (same(&example(), beat), same(&split, beat));
        assert_eq!(
            a.iter().map(|c| (c.1, c.2)).collect::<Vec<_>>(),
            b.iter().map(|c| (c.1, c.2)).collect::<Vec<_>>(),
            "a split plays the same at {beat}"
        );
    }

    let copied = example()
        .apply(&DuplicateClip {
            clip: ClipId(4),
            new_id: ClipId(6),
            lane: HITS,
            start: 31.0,
        })
        .unwrap();
    assert_eq!(copied.clip(ClipId(6)).unwrap().content, example().clip(ClipId(4)).unwrap().content);
    let deleted = example().apply(&DeleteClip { clip: ClipId(4) }).unwrap();
    assert!(deleted.clip(ClipId(4)).is_none());
}

#[test]
fn a_clips_content_fades_speed_intensity_blend_loop_and_params_are_set() {
    let mut item = example();
    for edit in [
        SetClipContent {
            clip: ClipId(4),
            content: ClipContent::Look { look: "blinder".into() },
        },
        SetClipFades {
            clip: ClipId(3),
            fade_in: 1.0,
            fade_out: 2.0,
        },
        SetClipSpeed {
            clip: ClipId(3),
            speed: 2.0,
            phase: 0.25,
        },
        SetClipIntensity {
            clip: ClipId(3),
            intensity: 0.3,
        },
        SetClipBlend {
            clip: ClipId(3),
            blend: Blend::Add,
            priority: 1,
        },
        SetClipLoop {
            clip: ClipId(3),
            looped: true,
            loop_beats: Some(2.0),
        },
        SetEffectParam {
            clip: ClipId(3),
            name: "duty".into(),
            value: 0.1,
        },
    ] {
        item = item.apply(&edit).unwrap();
    }
    let clip = item.clip(ClipId(3)).unwrap();
    assert_eq!(
        (clip.fade_in, clip.fade_out, clip.speed, clip.phase, clip.intensity),
        (1.0, 2.0, 2.0, 0.25, 0.3)
    );
    assert_eq!((clip.blend, clip.priority, clip.loop_beats), (Blend::Add, 1, Some(2.0)));
    let ClipContent::Effect { params, .. } = &clip.content else {
        panic!("an effect")
    };
    assert_eq!(params.get("duty"), Some(&0.1));
    assert_eq!(item.clip(ClipId(4)).unwrap().content, ClipContent::Look { look: "blinder".into() });
    // Two beats in at twice the speed is 4 beats of content, which a
    // 2-beat loop brings back to 0.
    let at = item.contributions_at(10.0, &nested_none);
    assert_eq!(at.iter().find(|c| c.path[0] == ClipId(3)).map(|c| c.at), Some(0.0));
}

/// A clip at three times the speed inside one at half, on an item played
/// twice as fast: its content runs at all three together.
#[test]
fn how_fast_content_runs_is_every_speed_it_came_through() {
    let one = |id, speed, content| LightingItem {
        lanes: vec![Lane::new(HITS, "Hits")],
        clips: BTreeMap::from([(
            ClipId(id),
            Clip {
                speed,
                ..Clip::new(ClipId(id), HITS, 0.0, 32.0, content)
            },
        )]),
    };
    let inner = one(1, 3.0, effect("circle"));
    let outer = one(2, 0.5, ClipContent::Item { item: ItemId(7) });
    let lookup = |id: ItemId| (id == ItemId(7)).then(|| inner.clone());
    let speeds = |found: Vec<Contribution>| found.iter().map(|c| c.speed).collect::<Vec<_>>();
    assert_eq!(speeds(outer.contributions_at(1.0, &lookup)), [1.5]);
    let item = Item {
        rate: 2.0,
        ..outer.item(ItemId(8), TrackId(1), 0.0, 8.0)
    };
    assert_eq!(speeds(outer.contributions(&item, Seconds(1.0), &tempo(), &lookup)), [3.0]);
}

#[test]
fn each_refusal_says_why() {
    let refused = |edit: Edit| example().apply(&edit).unwrap_err();
    let clip = |start, length| Clip::new(ClipId(9), HITS, start, length, ClipContent::Look { look: "x".into() });
    assert_eq!(
        refused(AddClip { clip: clip(15.5, 1.0) }),
        LightingItemError::ClipsOverlap {
            clip: ClipId(9),
            with: ClipId(4)
        }
    );
    assert_eq!(
        refused(AddClip {
            clip: Clip {
                id: ClipId(4),
                ..clip(20.0, 1.0)
            }
        }),
        LightingItemError::ClipTaken { clip: ClipId(4) }
    );
    assert_eq!(
        refused(AddClip { clip: clip(-1.0, 1.0) }),
        LightingItemError::BeforeTheStart { clip: ClipId(9) }
    );
    assert_eq!(
        refused(AddClip { clip: clip(20.0, 0.0) }),
        LightingItemError::Empty { clip: ClipId(9) }
    );
    assert_eq!(
        refused(AddClip {
            clip: clip(20.0, f64::NAN)
        }),
        LightingItemError::NotFinite { clip: ClipId(9) }
    );
    assert_eq!(
        refused(AddClip {
            clip: Clip {
                lane: LaneId(8),
                ..clip(20.0, 1.0)
            }
        }),
        LightingItemError::NoSuchLane { lane: LaneId(8) }
    );
    assert_eq!(
        refused(AddClip {
            clip: Clip {
                content: ClipContent::Look { look: " ".into() },
                ..clip(20.0, 1.0)
            }
        }),
        LightingItemError::NoName
    );
    assert_eq!(
        refused(SetClipFades {
            clip: ClipId(4),
            fade_in: 1.0,
            fade_out: 0.5
        }),
        LightingItemError::FadesDontFit { clip: ClipId(4) }
    );
    assert_eq!(
        refused(SetClipSpeed {
            clip: ClipId(4),
            speed: 0.0,
            phase: 0.0
        }),
        LightingItemError::SpeedOutOfRange { speed: 0.0 }
    );
    assert_eq!(
        refused(SetClipSpeed {
            clip: ClipId(4),
            speed: 1.0,
            phase: 1.5
        }),
        LightingItemError::PhaseOutOfRange { phase: 1.5 }
    );
    assert_eq!(
        refused(SetClipIntensity {
            clip: ClipId(4),
            intensity: 2.0
        }),
        LightingItemError::IntensityOutOfRange { intensity: 2.0 }
    );
    assert_eq!(
        refused(SplitClip {
            clip: ClipId(1),
            at: 1.0,
            new_id: ClipId(9)
        }),
        LightingItemError::NotInsideClip { clip: ClipId(1), at: 1.0 }
    );
    assert_eq!(
        refused(SplitClip {
            clip: ClipId(1),
            at: 8.0,
            new_id: ClipId(2)
        }),
        LightingItemError::ClipTaken { clip: ClipId(2) }
    );
    assert_eq!(
        refused(SetEffectParam {
            clip: ClipId(4),
            name: "depth".into(),
            value: 1.0
        }),
        LightingItemError::NotAnEffect { clip: ClipId(4) }
    );
    assert_eq!(
        refused(MoveClip {
            clip: ClipId(9),
            lane: HITS,
            start: 0.0
        }),
        LightingItemError::NoSuchClip { clip: ClipId(9) }
    );
    assert_eq!(
        refused(SetLaneTarget {
            lane: WASH,
            target: Some(Target::Group("".into()))
        }),
        LightingItemError::NoName
    );
}

#[test]
fn an_action_comes_down_to_item_actions() {
    let action = LightingItemAction::EditLighting {
        id: ItemId(1),
        edit: SetClipIntensity {
            clip: ClipId(3),
            intensity: 0.5,
        },
    };
    let actions = action.to_item_actions(&items()).unwrap();
    let [ItemAction::SetItemData { id, data }] = actions.as_slice() else {
        panic!("one change of data")
    };
    assert_eq!(*id, ItemId(1));
    assert_eq!(LightingItem::from_data(data).unwrap().clip(ClipId(3)).unwrap().intensity, 0.5);
    let edit = |id| LightingItemAction::EditLighting {
        id,
        edit: RemoveLane { lane: WASH },
    };
    assert_eq!(
        edit(ItemId(9)).to_item_actions(&items()),
        Err(LightingItemError::NoSuchItem { id: ItemId(9) })
    );
    assert_eq!(
        edit(ItemId(3)).to_item_actions(&items()),
        Err(LightingItemError::NotLighting { id: ItemId(3) })
    );
}

#[test]
fn an_item_never_plays_itself() {
    let play = |item, inside| LightingItemAction::EditLighting {
        id: inside,
        edit: AddClip {
            clip: Clip::new(ClipId(9), HITS, 40.0, 4.0, ClipContent::Item { item }),
        },
    };
    assert_eq!(
        play(ItemId(1), ItemId(1)).to_item_actions(&items()),
        Err(LightingItemError::PlaysItself { id: ItemId(1) })
    );
    assert_eq!(
        play(ItemId(3), ItemId(1)).to_item_actions(&items()),
        Err(LightingItemError::NotLighting { id: ItemId(3) })
    );
    // 2 inside 1 is fine; then 1 inside 2 would be a loop.
    let actions = play(ItemId(2), ItemId(1)).to_item_actions(&items()).unwrap();
    let [ItemAction::SetItemData { data, .. }] = actions.as_slice() else {
        panic!("one change")
    };
    let mut with_two = items().all().to_vec();
    with_two[0].data = data.clone();
    let items = Items::from_items(with_two);
    let back = LightingItemAction::EditLighting {
        id: ItemId(2),
        edit: AddLane {
            lane: HITS,
            name: "h".into(),
            index: 0,
        },
    };
    let back = back.to_item_actions(&items).unwrap();
    let [ItemAction::SetItemData { data, .. }] = back.as_slice() else {
        panic!("one change")
    };
    let mut looped = items.all().to_vec();
    looped[1].data = data.clone();
    let looped = Items::from_items(looped);
    assert_eq!(
        play(ItemId(1), ItemId(2)).to_item_actions(&looped),
        Err(LightingItemError::PlaysItself { id: ItemId(2) })
    );
}

#[test]
fn grouping_clips_makes_a_nested_item_that_plays_the_same() {
    let action = LightingItemAction::GroupClips {
        id: ItemId(1),
        clips: vec![ClipId(1), ClipId(2)],
        new_item: ItemId(5),
        new_clip: ClipId(10),
        lane: WASH,
    };
    let actions = action.to_item_actions(&items()).unwrap();
    let [ItemAction::AddItem { item: inner }, ItemAction::SetItemData { data, .. }] = actions.as_slice() else {
        panic!("add, then change")
    };
    let (inner, outer) = (
        LightingItem::from_data(&inner.data).unwrap(),
        LightingItem::from_data(data).unwrap(),
    );
    assert_eq!(outer.clip(ClipId(10)).unwrap().content, ClipContent::Item { item: ItemId(5) });
    assert_eq!(inner.clips.len(), 2);
    let lookup = |id: ItemId| (id == ItemId(5)).then(|| inner.clone());
    for beat in [1.0, 15.5, 23.0] {
        let before = summary(&example().contributions_at(beat, &nested_none));
        let after = summary(&outer.contributions_at(beat, &lookup));
        let strip = |s: Vec<(u32, f64, f64)>| s.into_iter().map(|c| (c.1, c.2)).collect::<Vec<_>>();
        assert_eq!(strip(before), strip(after), "the same at beat {beat}");
    }
    assert_eq!(
        LightingItemAction::GroupClips {
            id: ItemId(1),
            clips: vec![],
            new_item: ItemId(5),
            new_clip: ClipId(10),
            lane: WASH
        }
        .to_item_actions(&items()),
        Err(LightingItemError::NothingToGroup)
    );
    assert_eq!(
        LightingItemAction::GroupClips {
            id: ItemId(1),
            clips: vec![ClipId(1)],
            new_item: ItemId(2),
            new_clip: ClipId(10),
            lane: WASH
        }
        .to_item_actions(&items()),
        Err(LightingItemError::ItemTaken { id: ItemId(2) })
    );
}

fn song() -> CueList {
    let at = |id, name: &str, bar, fade| Cue {
        at: Some(show::Position::Absolute(show::Bars::bar(bar))),
        resolved: Some(show::Bars::bar(bar)),
        fade_secs: fade,
        ..Cue::new(CueId(id), name)
    };
    CueList {
        cues: vec![at(1, "Verse", 1, 1.0), at(2, "Chorus", 5, 0.5), Cue::new(CueId(3), "Blackout")],
        ..CueList::new(SHOW, "Song")
    }
}

#[test]
fn a_cue_list_becomes_a_lane_of_cue_clips() {
    let (item, unplaced) = convert::from_cue_list(&song(), &tempo(), WASH, "Cues", 32.0);
    assert_eq!(unplaced, [CueId(3)], "taken by GO only: no place on a timeline");
    let clips: Vec<(f64, f64, f64)> = item.clips_on(WASH).map(|c| (c.start, c.length, c.fade_in)).collect();
    assert_eq!(
        clips,
        [(0.0, 16.0, 2.0), (16.0, 16.0, 1.0)],
        "fades of 1 s and 0.5 s are 2 and 1 beats at 120"
    );
}

#[test]
fn a_lane_becomes_cue_list_actions() {
    let (actions, not_cues) = convert::to_cue_list(&example(), WASH, SHOW, &tempo(), 100);
    assert!(not_cues.clips.is_empty());
    assert_eq!(
        actions[0],
        show::ShowAction::SetPosition {
            list: SHOW,
            cue: CueId(1),
            at: Some(show::Position::Absolute(show::Bars::bar(1)))
        }
    );
    assert!(matches!(actions[1], show::ShowAction::SetTiming { fade_secs, .. } if fade_secs == 1.0));
    let (movers, _) = convert::to_cue_list(&example(), MOVERS, SHOW, &tempo(), 100);
    let [show::ShowAction::AddCue { cue, .. }] = movers.as_slice() else {
        panic!("one new cue")
    };
    assert_eq!((cue.id, cue.name.as_str()), (CueId(100), "circle"));
    assert_eq!(cue.at, Some(show::Position::Absolute(show::Bars::bar(3))), "beat 8 is bar 3");
    let (_, hits) = convert::to_cue_list(&example(), HITS, SHOW, &tempo(), 100);
    assert_eq!(hits.clips, [ClipId(4)], "a preset has no cue form");
    // And the actions apply to the show.
    let doc = show::ShowDocument {
        lists: vec![song()],
        ..show::ShowDocument::default()
    };
    let doc = movers.iter().chain(&actions).try_fold(doc, |doc, a| doc.apply(a)).unwrap();
    assert_eq!(doc.list(SHOW).unwrap().cues.len(), 4);
}

#[test]
fn every_action_is_in_the_schema() {
    let schema = serde_json::to_string(&action_schema()).unwrap();
    for name in [
        "edit_lighting",
        "group_clips",
        "add_clip",
        "split_clip",
        "set_clip_loop",
        "set_lane_target",
    ] {
        assert!(schema.contains(name), "{name}");
    }
}

fn set(palettes: Palettes) -> ClipContent {
    ClipContent::Preset {
        kind: PresetKind::Set,
        name: "Chorus".into(),
        palettes,
    }
}

fn hit(effect: &str) -> ClipContent {
    ClipContent::effect(effect, None)
}

fn palettes() -> ClipContent {
    set(Palettes {
        colour: Some("Primary".into()),
        position: Some("Audience".into()),
        beam: None,
        level: Some(0.72),
        direction: None,
        // A nod down and toward the audience, over the focus point.
        nudge: Some(patch::Vec3 { x: 0.0, y: -0.5, z: 0.25 }),
        effects: vec![EffectRef {
            effect: "sway".into(),
            bars: Some(2.0),
            params: BTreeMap::from([("depth".to_string(), 0.5)]),
            ..EffectRef::default()
        }],
    })
}

fn left_wash_and_audience() -> Target {
    Target::Union(vec![
        Target::Half {
            of: alloc::boxed::Box::new(Target::Role("Wash".into())),
            axis: patch::Axis::X,
            cmp: patch::Cmp::Lt,
            at: 0.0,
        },
        Target::Tag("Audience Lamps".into()),
    ])
}

#[test]
fn sets_effects_and_clip_targets_round_trip_through_item_data() {
    let mut item = example();
    item.clips.insert(ClipId(10), Clip::new(ClipId(10), WASH, 16.0, 8.0, palettes()));
    item.clips.insert(
        ClipId(11),
        Clip {
            target: Some(left_wash_and_audience()),
            ..Clip::new(ClipId(11), HITS, 20.0, 1.8, hit("bump 95%"))
        },
    );
    let data = item.to_data();
    assert_eq!(
        data.get("clip.11.target"),
        Some(&item::KindValue::Text("union(half(x<0;role:Wash)|tag:Audience Lamps)".into()))
    );
    assert_eq!(data.get("clip.10.fx.0.param.depth"), Some(&item::KindValue::Number(0.5)));
    assert_eq!(LightingItem::from_data(&data), Some(item));
}

#[test]
fn every_half_plane_reads_back() {
    for cmp in [patch::Cmp::Lt, patch::Cmp::Le, patch::Cmp::Gt, patch::Cmp::Ge] {
        for axis in [patch::Axis::X, patch::Axis::Y, patch::Axis::Z] {
            let mut item = example();
            let target = Target::Half {
                of: alloc::boxed::Box::new(Target::Group("Towers".into())),
                axis,
                cmp,
                at: -1.25,
            };
            item.lanes[0].target = Some(target);
            assert_eq!(LightingItem::from_data(&item.to_data()), Some(item));
        }
    }
}

#[test]
fn a_clip_takes_a_target_over_its_lanes() {
    let item = example();
    let next = item
        .apply(&SetClipTarget {
            clip: ClipId(1),
            target: Some(left_wash_and_audience()),
        })
        .unwrap();
    assert_eq!(next.clip(ClipId(1)).unwrap().target, Some(left_wash_and_audience()));
    let back = next
        .apply(&SetClipTarget {
            clip: ClipId(1),
            target: None,
        })
        .unwrap();
    assert_eq!(back, item);
    assert_eq!(
        Target::Half {
            of: alloc::boxed::Box::new(Target::Role("Wash".into())),
            axis: patch::Axis::X,
            cmp: patch::Cmp::Gt,
            at: 0.0
        }
        .selection(),
        patch::Selection::Where {
            of: alloc::boxed::Box::new(patch::Selection::Role("Wash".into())),
            filter: patch::Where::Half {
                axis: patch::Axis::X,
                cmp: patch::Cmp::Gt,
                at: 0.0
            }
        }
    );
}

#[test]
fn sets_and_targets_are_refused_when_they_say_nothing() {
    let item = example();
    let add = |content: ClipContent| {
        item.apply(&AddClip {
            clip: Clip::new(ClipId(20), WASH, 40.0, 4.0, content),
        })
    };
    // A set of no palettes of its own names the library's scene.
    assert!(add(set(Palettes::default())).is_ok());
    let level = |level| {
        set(Palettes {
            level: Some(level),
            ..Palettes::default()
        })
    };
    assert_eq!(add(level(1.5)), Err(LightingItemError::IntensityOutOfRange { intensity: 1.5 }));
    assert!(add(level(1.0)).is_ok());
    assert_eq!(
        add(set(Palettes {
            colour: Some(" ".into()),
            ..Palettes::default()
        })),
        Err(LightingItemError::NoName)
    );
    assert_eq!(
        add(set(Palettes {
            effects: vec![EffectRef {
                effect: "chase".into(),
                bars: Some(0.0),
                ..EffectRef::default()
            }],
            ..Palettes::default()
        })),
        Err(LightingItemError::BadParameter)
    );
    assert_eq!(
        add(ClipContent::Preset {
            kind: PresetKind::Colour,
            name: "Red".into(),
            palettes: Palettes {
                level: Some(1.0),
                ..Palettes::default()
            }
        }),
        Err(LightingItemError::PalettesOnASinglePreset)
    );
    assert_eq!(
        add(ClipContent::Preset {
            kind: PresetKind::Set,
            name: String::new(),
            palettes: Palettes {
                level: Some(1.0),
                ..Palettes::default()
            }
        }),
        Err(LightingItemError::NoName)
    );
    let target = |target| {
        item.apply(&SetClipTarget {
            clip: ClipId(1),
            target: Some(target),
        })
    };
    assert_eq!(target(Target::Union(vec![])), Err(LightingItemError::NoName));
    assert_eq!(
        target(Target::Union(vec![Target::Role("Wash|Back".into())])),
        Err(LightingItemError::NoName)
    );
    assert_eq!(
        target(Target::Half {
            of: alloc::boxed::Box::new(Target::Role("Wash".into())),
            axis: patch::Axis::X,
            cmp: patch::Cmp::Lt,
            at: f64::NAN
        }),
        Err(LightingItemError::BadParameter)
    );
    assert_eq!(
        item.apply(&SetLaneTarget {
            lane: WASH,
            target: Some(Target::Tag(String::new()))
        }),
        Err(LightingItemError::NoName)
    );
}

#[test]
fn a_palettes_clip_after_another_crossfades_from_it_and_its_level_does_not_rise() {
    let mut item = example();
    item.clips.retain(|_, c| c.lane != WASH);
    item.clips.insert(ClipId(30), Clip::new(ClipId(30), WASH, 0.0, 8.0, palettes()));
    let after = Clip {
        fade_in: 2.0,
        ..Clip::new(ClipId(31), WASH, 8.0, 8.0, palettes())
    };
    item.clips.insert(ClipId(31), after.clone());
    assert_eq!(item.follows(&after).map(|c| c.id), Some(ClipId(30)));
    let level_at = |item: &LightingItem, beat: f64| {
        let mut level = None;
        item.visit_at(beat, &|_, _| {}, &mut |c| {
            if c.path == [ClipId(31)] {
                level = Some(c.level);
            }
        });
        level
    };
    assert_eq!(level_at(&item, 9.0), Some(1.0));
    // With a gap, it follows nothing; played as written it's still the
    // cue stack's to fade in (from what the stack shows: nothing), so its
    // level doesn't rise either.
    let mut apart = item.clone();
    apart.clips.get_mut(&ClipId(30)).unwrap().length = 7.0;
    assert_eq!(apart.follows(&after), None);
    assert_eq!(level_at(&apart, 9.0), Some(1.0));
    // At a lower intensity it's out of the stack: a rise from nothing.
    apart.clips.get_mut(&ClipId(31)).unwrap().intensity = 0.5;
    assert_eq!(level_at(&apart, 9.0), Some(0.25));
}

#[test]
fn sets_and_looks_played_as_written_are_the_items_cue_stack() {
    let mut item = example();
    item.clips.clear();
    let look = |look: &str| ClipContent::Look { look: look.into() };
    for clip in [
        Clip::new(ClipId(30), WASH, 0.0, 8.0, palettes()),
        // Tracks the one before, fading in over a beat.
        Clip {
            tracks: true,
            fade_in: 1.0,
            ..Clip::new(ClipId(31), WASH, 8.0, 8.0, palettes())
        },
        // A look under it from beat 4: a take that blocks.
        Clip::new(ClipId(32), HITS, 4.0, 12.0, look("haze")),
        // Out of the stack: at half intensity, or highest-wins.
        Clip {
            intensity: 0.5,
            ..Clip::new(ClipId(33), MOVERS, 2.0, 2.0, palettes())
        },
        Clip {
            blend: Blend::Htp,
            ..Clip::new(ClipId(34), MOVERS, 20.0, 2.0, look("strobe"))
        },
        Clip::new(ClipId(35), MOVERS, 24.0, 2.0, ClipContent::Cue { list: SHOW, cue: CueId(1) }),
    ] {
        item.clips.insert(clip.id, clip);
    }
    let stacks = |id: u32| item.clip(ClipId(id)).unwrap().stacks();
    assert!(stacks(30) && stacks(31) && stacks(32));
    assert!(
        !stacks(33) && !stacks(34) && !stacks(35),
        "half intensity, highest-wins, a cue clip"
    );
    let summary: Vec<(f64, f64, bool, Vec<u32>)> = item
        .takes()
        .into_iter()
        .map(|take| (take.start, take.fade_in, take.tracks, take.clips.iter().map(|c| c.0).collect()))
        .collect();
    assert_eq!(
        summary,
        [
            (0.0, 0.0, false, vec![30]),
            // A look starting blocks: the cue is everything playing.
            (4.0, 0.0, false, vec![30, 32]),
            // Only a clip that tracks starts: it keeps the rest.
            (8.0, 1.0, true, vec![31]),
            // Where they all end, a take of nothing.
            (16.0, 0.0, false, vec![]),
        ]
    );
    // A clip that tracks, in a take that blocks, comes after the one it
    // follows.
    let mut moved = item.clone();
    moved.clips.get_mut(&ClipId(32)).unwrap().start = 10.0;
    moved.clips.get_mut(&ClipId(32)).unwrap().length = 6.0;
    let at_ten = moved.takes().into_iter().find(|take| take.start == 10.0).unwrap();
    assert_eq!((at_ten.tracks, at_ten.clips), (false, vec![ClipId(30), ClipId(31), ClipId(32)]));
}

#[test]
fn a_clips_own_target_is_what_it_plays_on() {
    let mut item = example();
    let clip = Clip {
        target: Some(Target::Tag("Bars".into())),
        ..Clip::new(ClipId(40), WASH, 40.0, 4.0, hit("bump"))
    };
    item.clips.insert(ClipId(40), clip);
    let mut target = None;
    item.visit_at(41.0, &|_, _| {}, &mut |c| {
        if c.path == [ClipId(40)] {
            target = c.target.cloned();
        }
    });
    assert_eq!(target, Some(Target::Tag("Bars".into())));
}

#[test]
fn a_palettes_clip_tracks_the_one_before_it_when_told_to() {
    let mut item = example();
    item.clips.retain(|_, c| c.lane != WASH);
    item.clips.insert(ClipId(30), Clip::new(ClipId(30), WASH, 0.0, 8.0, palettes()));
    item.clips.insert(ClipId(31), Clip::new(ClipId(31), WASH, 8.0, 8.0, palettes()));
    let after = item.clip(ClipId(31)).unwrap().clone();
    assert_eq!(item.follows(&after), None);
    let tracking = item
        .apply(&SetClipTracks {
            clip: ClipId(31),
            tracks: true,
        })
        .unwrap();
    let after = tracking.clip(ClipId(31)).unwrap();
    assert!(after.tracks);
    assert_eq!(tracking.follows(after).map(|c| c.id), Some(ClipId(30)));
    assert_eq!(LightingItem::from_data(&tracking.to_data()), Some(tracking.clone()));
    assert_eq!(
        tracking.apply(&SetClipTracks {
            clip: ClipId(99),
            tracks: true
        }),
        Err(LightingItemError::NoSuchClip { clip: ClipId(99) })
    );
}

// MAtricks on clips: tricks, a trick preset, timing over the effect's own,
// and a fade/delay fan of the clip's own.

/// A chase every other unit of which runs the other way, centre out.
fn wings_and_mirror() -> Vec<Trick> {
    vec![
        Trick::Wings(2),
        Trick::OnAxis(patch::Axis::Y, alloc::boxed::Box::new(Trick::Shuffle(7))),
        Trick::Block(2),
        Trick::Group(3),
        Trick::Shift(-1),
        Trick::Reverse,
        Trick::Mirror,
        Trick::Invert(Invert::PanTilt),
        Trick::Pick { index: 1, of: None },
        Trick::OnAxis(patch::Axis::X, alloc::boxed::Box::new(Trick::Pick { index: 0, of: Some(3) })),
        Trick::ShuffleLines(9),
        Trick::Width(4),
        Trick::OnAxis(patch::Axis::Y, alloc::boxed::Box::new(Trick::PerLine)),
        Trick::InvertWith {
            style: Invert::Pan,
            side: Side::Near,
            scope: InvertScope::Absolute,
        },
        Trick::InvertWith {
            style: Invert::All,
            side: Side::Far,
            scope: InvertScope::Relative,
        },
    ]
}

fn spread() -> TimingOverride {
    TimingOverride {
        phase_x: Some(FromTo { from: 0.0, to: 360.0 }),
        phase_y: Some(FromTo { from: 0.0, to: -90.0 }),
        phase_z: None,
        speed: Some(FromTo { from: 120.0, to: 60.0 }),
        direction: Some(Direction::Bounce),
    }
}

fn centre_out() -> ClipFan {
    ClipFan {
        fade: FromTo { from: 0.0, to: 1.0 },
        delay: FromTo { from: 2.0, to: 0.0 },
        tricks: vec![Trick::Wings(2)],
    }
}

/// An item whose effect clip, set effect and fan carry every MAtricks
/// field.
fn tricked() -> LightingItem {
    let mut item = example();
    let mut edits = vec![
        SetEffectTricks {
            clip: ClipId(3),
            tricks: Some(wings_and_mirror()),
            trick_preset: Some("Odds and evens".into()),
        },
        SetEffectTiming {
            clip: ClipId(3),
            timing: spread(),
        },
        SetClipFan {
            clip: ClipId(3),
            fan: Some(centre_out()),
        },
        AddClip {
            clip: Clip::new(ClipId(10), WASH, 40.0, 8.0, palettes()),
        },
        SetPaletteEffectTricks {
            clip: ClipId(10),
            index: 0,
            tricks: Some(Vec::new()),
            trick_preset: None,
        },
        SetPaletteEffectTiming {
            clip: ClipId(10),
            index: 0,
            timing: TimingOverride {
                phase_z: Some(FromTo { from: 10.0, to: 20.0 }),
                ..TimingOverride::default()
            },
        },
    ];
    for edit in edits.drain(..) {
        item = item.apply(&edit).unwrap();
    }
    item
}

#[test]
fn an_effect_clip_takes_tricks_a_trick_preset_and_timing() {
    let item = tricked();
    let ClipContent::Effect {
        tricks,
        trick_preset,
        timing,
        ..
    } = &item.clip(ClipId(3)).unwrap().content
    else {
        panic!("an effect")
    };
    assert_eq!(tricks.as_deref(), Some(wings_and_mirror().as_slice()));
    assert_eq!(trick_preset.as_deref(), Some("Odds and evens"));
    assert_eq!(*timing, spread());
    // Back to the effect's own.
    let own = item
        .apply(&SetEffectTricks {
            clip: ClipId(3),
            tricks: None,
            trick_preset: None,
        })
        .unwrap()
        .apply(&SetEffectTiming {
            clip: ClipId(3),
            timing: TimingOverride::default(),
        })
        .unwrap();
    let ClipContent::Effect {
        tricks,
        trick_preset,
        timing,
        ..
    } = &own.clip(ClipId(3)).unwrap().content
    else {
        panic!("an effect")
    };
    assert_eq!((tricks, trick_preset, timing.is_default()), (&None, &None, true));
}

#[test]
fn a_sets_effect_takes_tricks_and_timing_by_its_index() {
    let item = tricked();
    let set = item.clip(ClipId(10)).unwrap().content.set().unwrap();
    assert_eq!(set.effects[0].tricks, Some(Vec::new()), "an empty chain: none of the effect's own");
    assert_eq!(set.effects[0].timing.phase_z, Some(FromTo { from: 10.0, to: 20.0 }));
}

#[test]
fn a_clip_takes_a_fan_of_its_own_and_then_isnt_in_the_cue_stack() {
    let mut item = example();
    item.clips.retain(|_, c| c.lane != WASH);
    item.clips.insert(ClipId(30), Clip::new(ClipId(30), WASH, 0.0, 8.0, palettes()));
    assert!(item.clip(ClipId(30)).unwrap().stacks());
    let fanned = item
        .apply(&SetClipFan {
            clip: ClipId(30),
            fan: Some(centre_out()),
        })
        .unwrap();
    let clip = fanned.clip(ClipId(30)).unwrap();
    assert_eq!(clip.fan, Some(centre_out()));
    assert!(!clip.stacks(), "the stack's cues carry no fan of a clip's");
    // The fan reaches what plays.
    let at = fanned.contributions_at(1.0, &nested_none);
    assert_eq!(
        at.iter().find(|c| c.path[0] == ClipId(30)).and_then(|c| c.fan.clone()),
        Some(centre_out())
    );
    let back = fanned
        .apply(&SetClipFan {
            clip: ClipId(30),
            fan: None,
        })
        .unwrap();
    assert_eq!(back.clip(ClipId(30)).unwrap().fan, None);
}

#[test]
fn a_clips_phase_reaches_what_plays() {
    let item = example()
        .apply(&SetClipSpeed {
            clip: ClipId(3),
            speed: 1.0,
            phase: 0.25,
        })
        .unwrap();
    let at = item.contributions_at(10.0, &nested_none);
    assert_eq!(at.iter().find(|c| c.path[0] == ClipId(3)).map(|c| c.phase), Some(0.25));
}

#[test]
fn matricks_and_fans_round_trip_through_item_data() {
    let item = tricked();
    let data = item.to_data();
    let text = |key: &str| data.get(key).cloned();
    assert_eq!(
        text("clip.3.tricks"),
        Some(item::KindValue::Text(
            "wings 2, on y (shuffle 7), block 2, group 3, shift -1, reverse, mirror, invert pan_tilt, pick 1, on x (pick 0 of 3), \
             shuffle_lines 9, width 4, on y (per_line), invert pan near absolute, invert all far relative"
                .into()
        ))
    );
    assert_eq!(text("clip.3.trick_preset"), Some(item::KindValue::Text("Odds and evens".into())));
    assert_eq!(text("clip.3.timing.phase_y.to"), Some(item::KindValue::Number(-90.0)));
    assert_eq!(text("clip.3.timing.speed.from"), Some(item::KindValue::Number(120.0)));
    assert_eq!(text("clip.3.timing.direction"), Some(item::KindValue::Text("bounce".into())));
    assert_eq!(text("clip.3.fan.delay.from"), Some(item::KindValue::Number(2.0)));
    assert_eq!(text("clip.3.fan.tricks"), Some(item::KindValue::Text("wings 2".into())));
    assert_eq!(text("clip.10.fx.0.tricks"), Some(item::KindValue::Text(String::new())));
    assert_eq!(text("clip.10.fx.0.timing.phase_z.from"), Some(item::KindValue::Number(10.0)));
    assert_eq!(text("clip.10.fx.0.param.depth"), Some(item::KindValue::Number(0.5)));
    assert_eq!(LightingItem::from_data(&data), Some(item.clone()));
    // An effect saying nothing writes nothing new: what was saved before
    // reads as it did.
    let plain = example().to_data();
    assert!(
        !plain
            .keys()
            .any(|k| k.contains("tricks") || k.contains("timing.") || k.contains("fan."))
    );
    // As JSON, the clip's tricks are the cue engine's.
    let json = serde_json::to_value(wings_and_mirror()).unwrap();
    assert_eq!(json[1], serde_json::json!({"OnAxis": ["Y", {"Shuffle": 7}]}));
    assert_eq!(json[7], serde_json::json!({"Invert": "PanTilt"}));
    assert_eq!(json[5], serde_json::json!("Reverse"));
    assert_eq!(json[8], serde_json::json!({"Pick": {"index": 1}}));
    assert_eq!(json[9], serde_json::json!({"OnAxis": ["X", {"Pick": {"index": 0, "of": 3}}]}));
}

#[test]
fn matricks_are_refused_when_they_dont_read() {
    let item = example();
    let timing = |timing| item.apply(&SetEffectTiming { clip: ClipId(3), timing });
    let phase = |p| TimingOverride {
        phase_x: Some(p),
        ..TimingOverride::default()
    };
    let speed = |s| TimingOverride {
        speed: Some(s),
        ..TimingOverride::default()
    };
    assert_eq!(
        timing(phase(FromTo {
            from: 0.0,
            to: f64::INFINITY
        })),
        Err(LightingItemError::BadTiming)
    );
    assert_eq!(timing(phase(FromTo { from: f64::NAN, to: 0.0 })), Err(LightingItemError::BadTiming));
    assert_eq!(timing(speed(FromTo { from: -1.0, to: 120.0 })), Err(LightingItemError::BadTiming));
    assert_eq!(
        timing(speed(FromTo { from: 120.0, to: f64::NAN })),
        Err(LightingItemError::BadTiming)
    );
    assert!(timing(speed(FromTo { from: 0.0, to: 120.0 })).is_ok(), "0 BPM holds still");
    assert!(timing(phase(FromTo { from: -720.0, to: 720.0 })).is_ok(), "any finite degrees");
    // An empty preset name.
    assert_eq!(
        item.apply(&SetEffectTricks {
            clip: ClipId(3),
            tricks: None,
            trick_preset: Some(" ".into())
        }),
        Err(LightingItemError::NoName)
    );
    // Not an effect, or no such effect in a set.
    assert_eq!(
        item.apply(&SetEffectTiming {
            clip: ClipId(1),
            timing: TimingOverride::default()
        }),
        Err(LightingItemError::NotAnEffect { clip: ClipId(1) })
    );
    assert_eq!(
        item.apply(&SetEffectTricks {
            clip: ClipId(1),
            tricks: None,
            trick_preset: None
        }),
        Err(LightingItemError::NotAnEffect { clip: ClipId(1) })
    );
    let with_set = item
        .apply(&AddClip {
            clip: Clip::new(ClipId(10), WASH, 40.0, 8.0, palettes()),
        })
        .unwrap();
    assert_eq!(
        with_set.apply(&SetPaletteEffectTiming {
            clip: ClipId(10),
            index: 1,
            timing: TimingOverride::default()
        }),
        Err(LightingItemError::NoSuchEffect {
            clip: ClipId(10),
            index: 1
        })
    );
    assert_eq!(
        with_set.apply(&SetPaletteEffectTricks {
            clip: ClipId(3),
            index: 0,
            tricks: None,
            trick_preset: None
        }),
        Err(LightingItemError::NoSuchEffect { clip: ClipId(3), index: 0 })
    );
    assert_eq!(
        with_set.apply(&SetPaletteEffectTiming {
            clip: ClipId(10),
            index: 0,
            timing: speed(FromTo { from: -5.0, to: 0.0 })
        }),
        Err(LightingItemError::BadTiming)
    );
    assert_eq!(
        with_set.apply(&SetPaletteEffectTricks {
            clip: ClipId(10),
            index: 0,
            tricks: None,
            trick_preset: Some(String::new())
        }),
        Err(LightingItemError::NoName)
    );
    // An unknown direction doesn't read, as an edit or as item data.
    let edit = serde_json::json!({"edit": "set_effect_timing", "clip": 3, "timing": {"direction": "Sideways"}});
    assert!(serde_json::from_value::<Edit>(edit).is_err());
    let known = serde_json::json!({"edit": "set_effect_timing", "clip": 3, "timing": {"direction": "Backward"}});
    assert!(matches!(
        serde_json::from_value::<Edit>(known),
        Ok(SetEffectTiming {
            timing: TimingOverride {
                direction: Some(Direction::Reverse),
                ..
            },
            ..
        })
    ));
    let mut data = tricked().to_data();
    data.insert("clip.3.timing.direction".into(), item::KindValue::Text("sideways".into()));
    assert_eq!(LightingItem::from_data(&data), None);
    let mut data = tricked().to_data();
    data.insert("clip.3.tricks".into(), item::KindValue::Text("wings two".into()));
    assert_eq!(LightingItem::from_data(&data), None, "a trick that doesn't read");
}

#[test]
fn a_fan_is_refused_when_its_beats_arent_finite_or_are_negative() {
    let item = example();
    let fan = |fade: FromTo, delay: FromTo| {
        item.apply(&SetClipFan {
            clip: ClipId(3),
            fan: Some(ClipFan {
                fade,
                delay,
                tricks: Vec::new(),
            }),
        })
    };
    let zero = FromTo::default();
    assert_eq!(fan(FromTo { from: -1.0, to: 0.0 }, zero), Err(LightingItemError::BadFan));
    assert_eq!(fan(zero, FromTo { from: 0.0, to: f64::NAN }), Err(LightingItemError::BadFan));
    assert_eq!(fan(zero, FromTo { from: 0.0, to: -0.5 }), Err(LightingItemError::BadFan));
    assert!(fan(zero, FromTo { from: 0.0, to: 4.0 }).is_ok());
}

#[test]
fn the_new_edits_are_in_the_schema() {
    let schema = serde_json::to_string(&action_schema()).unwrap();
    for name in [
        "set_effect_tricks",
        "set_effect_timing",
        "set_palette_effect_tricks",
        "set_palette_effect_timing",
        "set_clip_fan",
        "OnAxis",
        "Bounce",
        "set_lane_attributes",
        "set_clip_envelope",
        "set_clip_pin",
        "go_to",
    ] {
        assert!(schema.contains(name), "{name}");
    }
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

/// One clip of the "circle" effect on the movers' lane, beats 0 to 16.
fn circling() -> LightingItem {
    let mut item = example();
    item.clips.clear();
    item.apply(&AddClip {
        clip: Clip::new(ClipId(1), MOVERS, 0.0, 16.0, effect("circle")),
    })
    .unwrap()
}

fn curve_of(clip: u32, param: ClipParam, points: &[(f64, f64)]) -> Edit {
    SetClipEnvelope {
        clip: ClipId(clip),
        param,
        points: points.iter().map(|(at, value)| curve::Point::new(*at, *value)).collect(),
    }
}

#[test]
fn a_clips_envelopes_move_its_level_size_and_place_in_its_content() {
    let mut item = circling();
    for edit in [
        curve_of(1, ClipParam::Level, &[(0.0, 0.0), (4.0, 1.0)]),
        curve_of(1, ClipParam::Size, &[(0.0, 2.0)]),
        // From half speed to one and a half over eight beats.
        curve_of(1, ClipParam::Rate, &[(0.0, 0.5), (8.0, 1.5)]),
        curve_of(1, ClipParam::Offset, &[(0.0, 0.0), (16.0, 4.0)]),
    ] {
        item = item.apply(&edit).unwrap();
    }
    assert_eq!(LightingItem::from_data(&item.to_data()), Some(item.clone()), "stored and read back");
    let at = |beat: f64| item.contributions_at(beat, &|_| None).remove(0);
    let two = at(2.0);
    assert!(near(two.level, 0.5) && near(two.size, 2.0) && near(two.fade, 1.0), "{two:?}");
    // The rate's area so far, and the offset: 1 + 0.25 and 0.5.
    assert!(near(two.at, 1.75) && near(two.ahead, -0.25), "{two:?}");
    let eight = at(8.0);
    assert!(near(eight.at, 10.0) && near(eight.ahead, 2.0), "{eight:?}");
    // Past its last point it holds.
    assert!(near(at(12.0).at, 8.0 + 6.0 + 3.0));
    // None again: at rest, nothing ahead.
    let plain = item.apply(&curve_of(1, ClipParam::Rate, &[])).unwrap();
    assert!(!plain.clip(ClipId(1)).unwrap().envelopes.contains_key(&ClipParam::Rate));
}

/// Every curve's area is worked out in closed form where it has one: the
/// same as adding it up.
#[test]
fn an_envelopes_rate_adds_up_to_its_area_in_every_shape() {
    use curve::{Point, Shape};
    for shape in [
        Shape::Linear,
        Shape::Square,
        Shape::SlowStartEnd,
        Shape::FastStart,
        Shape::FastEnd,
        Shape::Bezier,
    ] {
        let points = vec![
            Point {
                shape,
                tension: 0.3,
                ..Point::new(-1.0, 0.25)
            },
            Point::new(3.0, 2.0),
        ];
        let clip = Clip {
            envelopes: BTreeMap::from([(ClipParam::Rate, points.clone())]),
            ..Clip::new(ClipId(1), MOVERS, 0.0, 8.0, effect("circle"))
        };
        for to in [0.5, 2.0, 5.0] {
            const STEPS: u32 = 20_000;
            let step = to / f64::from(STEPS);
            let summed: f64 = (0..STEPS)
                .map(|n| curve::value_at(&points, (f64::from(n) + 0.5) * step).unwrap() * step)
                .sum();
            assert!(
                (clip.content_at(to) - summed).abs() < 1e-3,
                "{shape:?} to {to}: {} {summed}",
                clip.content_at(to)
            );
        }
    }
}

#[test]
fn cutting_or_trimming_a_clip_with_envelopes_changes_nothing_of_what_plays() {
    let mut item = circling();
    for edit in [
        curve_of(1, ClipParam::Rate, &[(0.0, 0.5), (8.0, 1.5), (16.0, 0.0)]),
        curve_of(1, ClipParam::Level, &[(2.0, 0.2), (14.0, 1.0)]),
    ] {
        item = item.apply(&edit).unwrap();
    }
    let split = item
        .apply(&SplitClip {
            clip: ClipId(1),
            at: 5.0,
            new_id: ClipId(2),
        })
        .unwrap();
    let trimmed = item
        .apply(&ResizeClip {
            clip: ClipId(1),
            start: 3.0,
            end: 12.0,
        })
        .unwrap();
    for beat in [3.5, 5.0, 7.25, 11.0] {
        let plays = |item: &LightingItem| {
            let one = item.contributions_at(beat, &|_| None).remove(0);
            (one.at, one.level)
        };
        let (at, level) = plays(&item);
        for (what, changed) in [("split", &split), ("trimmed", &trimmed)] {
            let now = plays(changed);
            assert!(near(now.0, at) && near(now.1, level), "{what} at {beat}: {now:?}, was {at} {level}");
        }
    }
}

#[test]
fn an_envelope_is_refused_out_of_range_out_of_order_or_for_what_a_clip_has_none_of() {
    let item = example();
    let bad = Err(LightingItemError::BadEnvelope { clip: ClipId(3) });
    assert_eq!(item.apply(&curve_of(3, ClipParam::Level, &[(0.0, 1.5)])), bad);
    assert_eq!(item.apply(&curve_of(3, ClipParam::Rate, &[(2.0, 1.0), (1.0, 1.0)])), bad);
    assert_eq!(item.apply(&curve_of(3, ClipParam::Offset, &[(f64::NAN, 1.0)])), bad);
    assert_eq!(
        item.apply(&curve_of(1, ClipParam::Size, &[(0.0, 1.0)])),
        Err(LightingItemError::NotAnEffect { clip: ClipId(1) }),
        "a cue has no size"
    );
}

#[test]
fn a_lane_sets_one_family_and_refuses_presets_of_another() {
    use fixture::Attribute;
    let preset = |id, kind| {
        Clip::new(
            ClipId(id),
            HITS,
            30.0 + f64::from(id),
            1.0,
            ClipContent::Preset {
                kind,
                name: "One".into(),
                palettes: Palettes::default(),
            },
        )
    };
    let colours = SetLaneAttributes {
        lane: MOVERS,
        attributes: Attributes::Colour,
    };
    let item = example().apply(&colours).unwrap();
    let moving = item
        .contributions_at(12.0, &|_| None)
        .into_iter()
        .find(|c| c.lane == MOVERS)
        .unwrap();
    assert_eq!(moving.attributes, Attributes::Colour);
    assert!(!moving.attributes.sets(&Attribute::Pan) && moving.attributes.sets(&Attribute::ColorWheel { slot: 1 }));
    assert_eq!(LightingItem::from_data(&item.to_data()), Some(item), "stored");
    let mut empty = example();
    empty.clips.clear();
    let on_hits = |attributes| SetLaneAttributes { lane: HITS, attributes };
    let positions = empty.apply(&on_hits(Attributes::Position)).unwrap();
    let refused = |clip: u32| {
        Err(LightingItemError::NotOnThisLane {
            clip: ClipId(clip),
            lane: HITS,
        })
    };
    assert_eq!(
        positions.apply(&AddClip {
            clip: preset(7, PresetKind::Colour)
        }),
        refused(7)
    );
    let aimed = positions
        .apply(&AddClip {
            clip: preset(8, PresetKind::Position),
        })
        .unwrap();
    assert_eq!(
        aimed.apply(&on_hits(Attributes::Beam)),
        refused(8),
        "a clip there would play nothing"
    );
    // Inside another item, only what both lanes set.
    assert_eq!(Attributes::Colour.and(Attributes::All), Some(Attributes::Colour));
    assert_eq!(Attributes::Colour.and(Attributes::Position), None);
}

#[test]
fn a_clip_on_a_lane_of_one_family_or_with_an_envelope_isnt_in_the_cue_stack() {
    let look = Clip::new(ClipId(1), WASH, 0.0, 8.0, ClipContent::Look { look: "Verse".into() });
    let mut item = example();
    item.clips = BTreeMap::from([(ClipId(1), look)]);
    assert_eq!(item.takes().len(), 2, "taken, and let go");
    let colours = item
        .apply(&SetLaneAttributes {
            lane: WASH,
            attributes: Attributes::Colour,
        })
        .unwrap();
    assert!(colours.takes().is_empty());
    let swelled = item.apply(&curve_of(1, ClipParam::Level, &[(0.0, 0.0), (8.0, 1.0)])).unwrap();
    assert!(swelled.takes().is_empty());
}

/// A pinned clip is where its recording is: moved, stretched (its envelope
/// too), cut, and left where it was when the recording is gone.
#[test]
fn a_pinned_clip_moves_stretches_and_is_cut_with_its_recording() {
    let tempo = tempo();
    // Beats 4 to 8: 2 s to 4 s, on a recording from 1 s to 5 s.
    let mut lights = circling()
        .apply(&ResizeClip {
            clip: ClipId(1),
            start: 0.0,
            end: 4.0,
        })
        .unwrap()
        .apply(&MoveClip {
            clip: ClipId(1),
            lane: MOVERS,
            start: 4.0,
        })
        .unwrap()
        .apply(&curve_of(1, ClipParam::Level, &[(0.0, 0.0), (4.0, 1.0)]))
        .unwrap();
    let source = Item::new(ItemId(9), TrackId(2), "audio", 1.0, 4.0);
    let place = |lights: &LightingItem| lights.item(ItemId(1), TrackId(1), 0.0, 20.0);
    let pin = Pin::of(lights.clip(ClipId(1)).unwrap(), &place(&lights), &source, &tempo).unwrap();
    assert_eq!((pin.at, pin.length), (1.0, 2.0));
    let action = |pin| LightingItemAction::EditLighting {
        id: ItemId(1),
        edit: SetClipPin {
            clip: ClipId(1),
            pin: Some(pin),
        },
    };
    let items = Items::from_items([place(&lights), source.clone()]);
    assert!(action(pin).to_item_actions(&items).is_ok());
    let nothing = Pin { item: ItemId(77), ..pin };
    assert_eq!(
        action(nothing).to_item_actions(&items),
        Err(LightingItemError::NoSuchItem { id: ItemId(77) })
    );
    lights = lights
        .apply(&SetClipPin {
            clip: ClipId(1),
            pin: Some(pin),
        })
        .unwrap();
    assert_eq!(LightingItem::from_data(&lights.to_data()), Some(lights.clone()), "stored");
    let (item, others) = (place(&lights), [source.id, ItemId(77)]);
    assert_eq!(others.map(|other| goes_with(&item, other)), [true, false]);
    let with = |source: Option<Item>| {
        let item = place(&lights);
        let items = Items::from_items([item.clone()].into_iter().chain(source));
        let around = Around {
            items: &items,
            tempo: &tempo,
            lists: &[],
        };
        let now = LightingItem::from_data(&resolved(&item, around).data).unwrap();
        now.clip(ClipId(1)).cloned()
    };
    let span = |clip: &Clip| (clip.start, clip.end());
    let there = with(Some(source.clone())).unwrap();
    assert_eq!((span(&there), there.pin), ((4.0, 8.0), None));
    let moved = with(Some(Item {
        position: 3.0,
        ..source.clone()
    }));
    assert_eq!(span(&moved.unwrap()), (8.0, 12.0), "two seconds on");
    let slower = with(Some(Item {
        rate: 0.5,
        length: 8.0,
        ..source.clone()
    }))
    .unwrap();
    assert_eq!(span(&slower), (6.0, 14.0), "twice as long, and as far in");
    assert_eq!(slower.envelopes[&ClipParam::Level][1].at, 8.0);
    // Its first 1.5 s and last 0.5 s cut off: from 2.5 s to 4 s... of the song.
    let cut = with(Some(Item {
        position: 2.5,
        offset: 1.5,
        length: 1.0,
        ..source.clone()
    }))
    .unwrap();
    assert_eq!(span(&cut), (5.0, 7.0));
    assert_eq!(
        (cut.offset, cut.param_at(ClipParam::Level, 0.0)),
        (1.0, 0.25),
        "what's left plays as it did"
    );
    let past = with(Some(Item {
        offset: 3.5,
        length: 0.5,
        ..source
    }));
    assert_eq!(past, None, "none of its part is left");
    assert_eq!(span(&with(None).unwrap()), (4.0, 8.0), "the recording gone");
    let by_hand = lights
        .apply(&MoveClip {
            clip: ClipId(1),
            lane: MOVERS,
            start: 6.0,
        })
        .unwrap();
    assert_eq!(by_hand.clip(ClipId(1)).unwrap().pin, None, "put somewhere by hand");
}

/// GO, go to and release on the timeline are the cues they come to, each
/// until the list's next step.
#[test]
fn a_cue_lists_steps_are_the_cues_they_come_to() {
    let cues = |n: u64| Cue::new(CueId(n), n.to_string());
    let list = CueList {
        cues: vec![cues(1), cues(2), cues(3)],
        ..CueList::new(SHOW, "Song")
    };
    let step = |id: u32, start: f64, step| Clip::new(ClipId(id), HITS, start, 1.0, ClipContent::Step { list: SHOW, step });
    let mut lights = example();
    lights.clips = [
        step(1, 0.0, ListStep::Go),
        step(2, 4.0, ListStep::Go),
        step(3, 8.0, ListStep::GoTo { cue: CueId(1) }),
        step(4, 10.0, ListStep::Go),
        step(5, 12.0, ListStep::Release),
        step(6, 14.0, ListStep::Go),
    ]
    .into_iter()
    .map(|clip| (clip.id, clip))
    .collect();
    assert_eq!(LightingItem::from_data(&lights.to_data()), Some(lights.clone()), "stored");
    let item = lights.item(ItemId(1), TrackId(1), 0.0, 10.0);
    let items = Items::from_items([item.clone()]);
    let tempo = tempo();
    let lists = [list];
    let around = Around {
        items: &items,
        tempo: &tempo,
        lists: &lists,
    };
    let now = LightingItem::from_data(&resolved(&item, around).data).unwrap();
    let plays: Vec<(f64, f64, u64)> = now
        .clips_in_order(HITS)
        .map(|clip| match clip.content {
            ClipContent::Cue { cue, .. } => (clip.start, clip.end(), cue.0),
            _ => panic!("{clip:?}"),
        })
        .collect();
    assert_eq!(
        plays,
        [(0.0, 4.0, 1), (4.0, 8.0, 2), (8.0, 10.0, 1), (10.0, 12.0, 2), (14.0, 20.0, 1)]
    );
}

#[test]
fn an_older_items_data_has_none_of_the_new_fields() {
    let data = example().to_data();
    let new = |key: &str| [".env.", ".pin.", ".attributes", ".step"].iter().any(|field| key.contains(field));
    assert!(!data.keys().any(|key| new(key)), "written as it always was");
    let json = serde_json::to_string(&example()).unwrap();
    assert!(!json.contains("envelopes") && !json.contains("attributes") && !json.contains("pin"));
}
