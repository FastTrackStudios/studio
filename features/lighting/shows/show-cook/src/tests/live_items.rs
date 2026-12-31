//! Lighting items evaluated live equal the old per-frame items cook, frame
//! for frame, at the Norco venue with the shipped profile: effects (looped,
//! sped up, phased, added), a look, cues of Bye Bye Bye's list with fades,
//! a colour and a position preset, a nested item, two items overlapping on
//! two tracks, item fades, priorities and every blend; and a cue stack:
//! sets of palettes with effects riding on them, one tracking the one
//! before and crossfading from it, and a look that blocks; and MAtricks:
//! an effect's tricks, trick preset, timing and phase, a riding effect's,
//! and clips' fade/delay fans with tricks of their own.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::Stage;
use crate::items::{ItemsCook, frame, lists};
use crate::live_items::{ItemLights, PlayingItems, prepare_overlay};
use crate::tick::Evaluate as _;
use item::{Item, ItemId};
use lighting_item::{
    Attributes, Blend, Clip, ClipContent, ClipFan, ClipId, ClipParam, Direction, EffectRef, FromTo, Lane, LaneId, LightingItem, Palettes,
    PresetKind, TimingOverride, Trick,
};
use palette::Target;
use show::CueListId;
use tempo_map::{TempoMap, TimeSignature};
use time::{SampleRate, Seconds};
use track::TrackId;

const RATE: SampleRate = SampleRate::constant(48_000);
const HZ: u32 = 40;
/// A minute at 40 frames a second.
const FRAMES: u64 = 2_400;

fn norco() -> Stage {
    let data = lighting_data::root().join("data");
    let mut docs = light_fixture::Library::load_dir(data.join("fixtures"));
    docs.load_aliases(data.join("gdtf/aliases.json"));
    Stage::from_venue(&data.join("venues/norco"), &data.join("profiles/ignition.ig-profile"), &docs).unwrap()
}

fn show_list() -> show::CueList {
    let text = std::fs::read_to_string(lighting_data::root().join("data/songs/bye-bye-bye.json")).unwrap();
    let list: light_show::CueList = serde_json::from_str(&text).unwrap();
    light_show::contract::list_to_contract(&list, CueListId(1), 1)
}

fn clip(id: u32, lane: u32, start: f64, length: f64, content: ClipContent) -> Clip {
    Clip::new(ClipId(id), LaneId(lane), start, length, content)
}

fn effect(name: &str, bars: Option<f64>) -> ClipContent {
    ClipContent::effect(name, bars)
}

fn items(stage: &Stage, list: &show::CueList) -> Vec<Item> {
    let effects: Vec<&String> = stage.profile.effects.keys().collect();
    let looks: Vec<&String> = stage.profile.looks.keys().collect();
    let colour = stage.palettes.colors.first().expect("a colour").name.clone();
    let focus = stage.palettes.focus.first().map(|f| f.name.clone());
    let cue = |n: usize| ClipContent::Cue {
        list: list.id,
        cue: list.cues[n].id,
    };
    let lanes = vec![
        Lane {
            target: Some(Target::Role("Wash".into())),
            ..Lane::new(LaneId(1), "Wash")
        },
        Lane::new(LaneId(2), "All"),
        Lane {
            target: Some(Target::Role("Movers".into())),
            ..Lane::new(LaneId(3), "Movers")
        },
        Lane {
            target: Some(Target::Role("Wash".into())),
            ..Lane::new(LaneId(4), "Wash palettes")
        },
        Lane::new(LaneId(5), "Looks"),
    ];
    let mut a = LightingItem {
        lanes: lanes.clone(),
        clips: BTreeMap::new(),
    };
    let add = |item: &mut LightingItem, clip: Clip| {
        item.clips.insert(clip.id, clip);
    };
    add(
        &mut a,
        Clip {
            looped: true,
            fade_in: 2.0,
            ..clip(1, 1, 0.0, 32.0, effect(effects[0], Some(2.0)))
        },
    );
    add(
        &mut a,
        Clip {
            fade_out: 4.0,
            priority: 3,
            ..clip(2, 2, 4.0, 16.0, cue(3))
        },
    );
    add(
        &mut a,
        Clip {
            blend: Blend::Htp,
            intensity: 0.7,
            ..clip(3, 2, 20.0, 24.0, ClipContent::Look { look: looks[1].clone() })
        },
    );
    add(
        &mut a,
        Clip {
            blend: Blend::Add,
            speed: 2.0,
            phase: 0.25,
            ..clip(4, 3, 8.0, 40.0, effect(effects[5], None))
        },
    );
    add(
        &mut a,
        Clip {
            priority: 1,
            ..clip(
                5,
                3,
                0.0,
                64.0,
                ClipContent::Preset {
                    kind: PresetKind::Colour,
                    name: colour,
                    palettes: Default::default(),
                },
            )
        },
    );
    add(
        &mut a,
        Clip {
            looped: true,
            ..clip(6, 1, 40.0, 30.0, ClipContent::Item { item: ItemId(2) })
        },
    );
    add(&mut a, clip(7, 2, 50.0, 30.0, cue(10)));
    // The cue stack: a set on the wash, then one tracking it and fading
    // in over two beats, then a look that blocks.
    let set = |palettes: Palettes| ClipContent::Preset {
        kind: PresetKind::Set,
        name: "set".into(),
        palettes,
    };
    let riding = |n: usize| EffectRef::named(effects[n].clone());
    add(
        &mut a,
        clip(
            8,
            4,
            0.0,
            24.0,
            set(Palettes {
                level: Some(0.8),
                colour: stage.palettes.colors.last().map(|c| c.name.clone()),
                effects: vec![riding(0)],
                ..Palettes::default()
            }),
        ),
    );
    add(
        &mut a,
        Clip {
            tracks: true,
            fade_in: 2.0,
            ..clip(
                9,
                4,
                24.0,
                10.0,
                set(Palettes {
                    level: Some(0.4),
                    effects: vec![riding(5)],
                    ..Palettes::default()
                }),
            )
        },
    );
    add(&mut a, clip(10, 5, 34.0, 10.0, ClipContent::Look { look: looks[0].clone() }));
    let mut nested = LightingItem {
        lanes: lanes.clone(),
        clips: BTreeMap::new(),
    };
    add(&mut nested, clip(1, 2, 0.0, 8.0, effect(effects[2], None)));
    if let Some(focus) = focus {
        add(
            &mut nested,
            clip(
                2,
                3,
                2.0,
                4.0,
                ClipContent::Preset {
                    kind: PresetKind::Position,
                    name: focus,
                    palettes: Default::default(),
                },
            ),
        );
    }
    let mut c = LightingItem {
        lanes,
        clips: BTreeMap::new(),
    };
    add(
        &mut c,
        Clip {
            fade_in: 1.0,
            ..clip(1, 2, 0.0, 40.0, effect(effects[3], Some(1.0)))
        },
    );
    // MAtricks: an effect with tricks of the clip's, a trick preset and
    // timing over its own, at a phase, fanning in centre-out over units of
    // its own; and a set whose riding effect has tricks and timing.
    let fan = ClipFan {
        fade: FromTo { from: 0.0, to: 2.0 },
        delay: FromTo { from: 4.0, to: 0.0 },
        tricks: vec![Trick::Wings(2)],
    };
    add(
        &mut c,
        Clip {
            phase: 0.5,
            fan: Some(fan.clone()),
            ..clip(
                2,
                1,
                2.0,
                30.0,
                ClipContent::Effect {
                    effect: effects[0].clone(),
                    bars: Some(1.0),
                    params: BTreeMap::new(),
                    tricks: Some(vec![Trick::Shuffle(5), Trick::Block(2)]),
                    trick_preset: stage.trick_presets.keys().next().cloned(),
                    timing: TimingOverride {
                        phase_x: Some(FromTo { from: 0.0, to: 180.0 }),
                        speed: Some(FromTo { from: 100.0, to: 140.0 }),
                        direction: Some(Direction::Bounce),
                        ..TimingOverride::default()
                    },
                },
            )
        },
    );
    add(
        &mut c,
        Clip {
            phase: 0.25,
            fan: Some(fan),
            ..clip(
                3,
                4,
                0.0,
                36.0,
                set(Palettes {
                    level: Some(0.6),
                    effects: vec![EffectRef {
                        tricks: Some(vec![Trick::Mirror]),
                        timing: TimingOverride {
                            phase_x: Some(FromTo { from: 90.0, to: 450.0 }),
                            ..TimingOverride::default()
                        },
                        ..riding(5)
                    }],
                    ..Palettes::default()
                }),
            )
        },
    );
    let mut first = a.item(ItemId(1), TrackId(1), 2.0, 56.0);
    first.fade_in.seconds = 1.0;
    first.fade_out.seconds = 2.0;
    vec![
        first,
        // Played only inside the first.
        nested.item(ItemId(2), TrackId(1), 300.0, 8.0),
        c.item(ItemId(3), TrackId(2), 30.0, 20.0),
    ]
}

/// The programming of the arrangement: a lane for each family of
/// attributes, every blend that takes from what's under it (a cue, an
/// effect, a set), and envelopes on a looping, a moving and a nested clip.
fn programmed(stage: &Stage, list: &show::CueList) -> Vec<Item> {
    use curve::{Point, Shape};
    let of = |name: &str| {
        assert!(stage.profile.effects.contains_key(name), "{name} is in the library");
        effect(name, None)
    };
    let looks: Vec<&String> = stage.profile.looks.keys().collect();
    let look = |n: usize| ClipContent::Look { look: looks[n].clone() };
    let lane = |id, attributes, role: Option<&str>| Lane {
        attributes,
        target: role.map(|role| Target::Role(role.into())),
        ..Lane::new(LaneId(id), "")
    };
    let lanes = vec![
        lane(1, Attributes::All, None),
        lane(2, Attributes::Colour, None),
        lane(3, Attributes::Position, None),
        lane(4, Attributes::Intensity, Some("Wash")),
        lane(5, Attributes::All, Some("Movers")),
        lane(6, Attributes::All, None),
    ];
    let shaped = |at, value, shape| Point {
        shape,
        tension: 0.4,
        ..Point::new(at, value)
    };
    let swell = vec![
        shaped(-1.0, 0.0, Shape::SlowStartEnd),
        shaped(6.0, 1.0, Shape::Bezier),
        shaped(12.0, 0.3, Shape::Linear),
    ];
    let rate = vec![
        shaped(0.0, 0.5, Shape::FastStart),
        shaped(8.0, 2.0, Shape::Square),
        shaped(16.0, 0.0, Shape::FastEnd),
    ];
    let cue = |n: usize| ClipContent::Cue {
        list: list.id,
        cue: list.cues[n].id,
    };
    let mut main = LightingItem {
        lanes: lanes.clone(),
        clips: BTreeMap::new(),
    };
    for clip in [
        clip(1, 1, 0.0, 60.0, cue(3)),
        clip(2, 2, 0.0, 20.0, look(0)),
        clip(3, 3, 4.0, 24.0, look(1)),
        Clip {
            envelopes: [
                (ClipParam::Rate, rate.clone()),
                (ClipParam::Size, swell.clone()),
                (ClipParam::Offset, vec![Point::new(0.0, 0.0), Point::new(20.0, 3.0)]),
            ]
            .into(),
            ..clip(4, 4, 2.0, 26.0, of("strobe"))
        },
        Clip {
            envelopes: [(ClipParam::Rate, rate), (ClipParam::Size, swell.clone())].into(),
            ..clip(5, 5, 0.0, 40.0, of("circle"))
        },
        Clip {
            blend: Blend::Subtract,
            fade_in: 2.0,
            ..clip(6, 6, 0.0, 8.0, look(0))
        },
        Clip {
            blend: Blend::Multiply,
            intensity: 0.6,
            envelopes: [(ClipParam::Level, swell.clone())].into(),
            ..clip(7, 6, 8.0, 12.0, look(1))
        },
        Clip {
            blend: Blend::Mask,
            fade_in: 1.0,
            fade_out: 3.0,
            ..clip(8, 6, 20.0, 10.0, cue(3))
        },
        Clip {
            blend: Blend::Mask,
            ..clip(9, 6, 30.0, 10.0, of("strobe"))
        },
        Clip {
            blend: Blend::Subtract,
            ..clip(10, 6, 40.0, 6.0, of("strobe"))
        },
        Clip {
            envelopes: [(ClipParam::Level, swell)].into(),
            ..clip(11, 2, 24.0, 30.0, ClipContent::Item { item: ItemId(2) })
        },
    ] {
        main.clips.insert(clip.id, clip);
    }
    let mut nested = LightingItem {
        lanes,
        clips: BTreeMap::new(),
    };
    for clip in [
        clip(1, 1, 0.0, 12.0, of("colour cycle")),
        clip(2, 3, 0.0, 30.0, look(1)),
        clip(3, 2, 12.0, 18.0, look(0)),
    ] {
        nested.clips.insert(clip.id, clip);
    }
    for (id, item) in [(1, &main), (2, &nested)] {
        assert_eq!(
            LightingItem::from_data(&item.to_data()).as_ref(),
            Some(item),
            "item {id} reads back"
        );
    }
    vec![
        main.item(ItemId(1), TrackId(1), 1.0, 40.0),
        nested.item(ItemId(2), TrackId(1), 300.0, 8.0),
    ]
}

#[test]
fn every_frame_of_programmed_lanes_blends_and_envelopes_is_the_cooks() {
    let (stage, list) = (norco(), show_list());
    let items = programmed(&stage, &list);
    live_is_the_cooks(&stage, &list, &items);
}

#[test]
fn every_frame_of_lighting_items_evaluated_live_is_the_cooks() {
    let (stage, list) = (norco(), show_list());
    let items = items(&stage, &list);
    live_is_the_cooks(&stage, &list, &items);
}

fn live_is_the_cooks(stage: &Stage, list: &show::CueList, items: &[Item]) {
    let lists = lists(std::slice::from_ref(list));
    let tempo = TempoMap::constant(128.0, TimeSignature::COMMON);
    let numbers = stage.table.universes();
    let read: Vec<(&Item, LightingItem)> = items
        .iter()
        .map(|item| (item, LightingItem::from_data(&item.data).unwrap()))
        .collect();
    let cook = ItemsCook {
        stage,
        lists: &lists,
        tempo: &tempo,
        rate: RATE,
        hz: HZ,
    };
    let mut speeds = crate::stage::default_speeds();
    let mut lights = ItemLights::build(&PlayingItems {
        stage: Arc::new(stage.clone()),
        lists: &lists,
        items,
        tempo: &tempo,
        rate: RATE,
        hz: HZ,
        hand: None,
    });
    let mut changing = 0;
    let mut before = None;
    for k in 0..FRAMES {
        let want = frame(cook, &read, k, &mut speeds);
        let want: Vec<[u8; 512]> = numbers.iter().map(|n| want.universe(*n).copied().unwrap_or([0; 512])).collect();
        let got = lights.evaluate(k);
        let got: Vec<[u8; 512]> = numbers.iter().map(|n| *got.universe(*n).unwrap()).collect();
        assert!(got == want, "frame {k}");
        changing += usize::from(before.as_ref() != Some(&want));
        before = Some(want);
    }
    println!("{FRAMES} frames of lighting items equal, {changing} differ from the one before");
    assert!(changing > 1_000, "the items move ({changing} of {FRAMES})");
}

/// A clip's speed (the desk's Rate) is how fast its effect goes round: at
/// twice the speed every frame is the one it has twice as late, at half the
/// one half as late. In a song's items, and played from the desk with no
/// song under it.
#[test]
fn an_effect_goes_round_at_its_clips_speed_with_a_song_and_from_the_desk() {
    let stage = Arc::new(norco());
    let tempo = TempoMap::constant(120.0, TimeSignature::COMMON);
    let lists = lists(&[]);
    let played = |name: &str, speed: f64| {
        let lighting = LightingItem {
            lanes: vec![Lane::new(LaneId(1), "All")],
            clips: BTreeMap::from([(
                ClipId(1),
                Clip {
                    speed,
                    ..clip(1, 1, 0.0, 400.0, effect(name, None))
                },
            )]),
        };
        lighting.item(ItemId(1), TrackId(1), 0.0, 200.0)
    };
    let lights = |items: &[Item]| {
        ItemLights::build(&PlayingItems {
            stage: stage.clone(),
            lists: &lists,
            items,
            tempo: &tempo,
            rate: RATE,
            hz: HZ,
            hand: None,
        })
    };
    let in_a_song = |name: &str, speed: f64| lights(&[played(name, speed)]);
    let from_the_desk = |name: &str, speed: f64| {
        let mut lights = lights(&[]);
        lights.take_hand(&mut prepare_overlay(&stage, &lists, Some(played(name, speed)), &tempo, 0.0));
        lights
    };
    // At the frame's start, so that twice as far is exactly twice as late.
    let at = |lights: &mut ItemLights, k: u64| -> Vec<[u8; 512]> {
        #[expect(clippy::cast_precision_loss, reason = "a few hundred frames")]
        let shown = lights.evaluate_at(k, Seconds(k as f64 / f64::from(HZ)), 0.0);
        stage.table.universes().iter().map(|n| *shown.universe(*n).unwrap()).collect()
    };
    for name in ["strobe", "colour cycle", "circle"] {
        assert!(stage.profile.effects.contains_key(name), "{name} is in the library");
        for (whence, play) in [
            ("in a song", &in_a_song as &dyn Fn(&str, f64) -> ItemLights),
            ("from the desk", &from_the_desk),
        ] {
            let (mut own, mut twice, mut half) = (play(name, 1.0), play(name, 2.0), play(name, 0.5));
            let mut differs = 0;
            for k in 0..400 {
                let as_written = at(&mut own, 2 * k);
                assert!(at(&mut twice, k) == as_written, "{name} {whence} at twice the speed, frame {k}");
                assert!(at(&mut half, 4 * k) == as_written, "{name} {whence} at half the speed, frame {k}");
                differs += usize::from(as_written != at(&mut own, k));
            }
            assert!(differs > 100, "{name} {whence} goes round ({differs} of 400 frames)");
        }
    }
}

/// The FX page's Rate moved while an effect runs: it goes on from where it is
/// at the new speed, however late in the song, and is on the beat again at a
/// rate that is (half as fast, as written, twice as fast).
#[test]
fn a_rate_moved_while_an_effect_runs_takes_it_on_from_where_it_is() {
    let stage = Arc::new(norco());
    let tempo = TempoMap::constant(120.0, TimeSignature::COMMON);
    let lists = lists(&[]);
    let desk = |name: &str, speed: f64| {
        let lighting = LightingItem {
            lanes: vec![Lane::new(LaneId(1), "All")],
            clips: BTreeMap::from([(
                ClipId(1),
                Clip {
                    speed,
                    ..clip(1, 1, 0.0, 800.0, effect(name, None))
                },
            )]),
        };
        prepare_overlay(&stage, &lists, Some(lighting.item(ItemId(1), TrackId(1), 0.0, 400.0)), &tempo, 0.0)
    };
    let lights = |overlay| {
        ItemLights::build(&PlayingItems {
            stage: stage.clone(),
            lists: &lists,
            items: &[],
            tempo: &tempo,
            rate: RATE,
            hz: HZ,
            hand: None,
        })
        .with_overlay(overlay)
    };
    let at = |lights: &mut ItemLights, seconds: f64| -> Vec<[u8; 512]> {
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a positive frame number")]
        let shown = lights.evaluate_at((seconds * f64::from(HZ)) as u64, Seconds(seconds), 0.0);
        stage.table.universes().iter().map(|n| *shown.universe(*n).unwrap()).collect()
    };
    for name in ["strobe", "colour cycle", "circle"] {
        let (mut own, mut moved) = (lights(desk(name, 1.0)), lights(desk(name, 1.0)));
        // The rate, when it's moved to it, and where the effect is by then.
        for (rate, since, place) in [(1.25, 120.0, 120.0), (1.5, 124.0, 125.0), (1.75, 126.0, 128.0)] {
            assert!(at(&mut moved, since) == at(&mut own, place), "{name}: about to be moved to {rate}");
            moved.take_hand(&mut desk(name, rate));
            assert!(
                at(&mut moved, since) == at(&mut own, place),
                "{name} at {rate}: on from where it was"
            );
            assert!(
                at(&mut moved, since + 1.0) == at(&mut own, place + rate),
                "{name} at {rate}: at its new speed"
            );
        }
        moved.take_hand(&mut desk(name, 2.0));
        assert!(
            at(&mut moved, 130.0) == at(&mut own, 260.0),
            "{name}: on the beat again, twice as fast"
        );
    }
}

// MAtricks on clips reach what plays: a stage of eight pars in a row (no
// venue: values, not bytes) and a shuffled chase in its library.

/// Eight pars in a row, "Row", and a chase across them in a shuffled
/// order, every step lit: "shuffled chase".
fn row() -> Stage {
    use light_show::recipe::RecipeApply;
    let lit = |v: f32| light_show::Step::new(vec![RecipeApply::Raw(vec![(fixture::Attribute::Dimmer, v)])]);
    let chase = light_show::Recipe {
        target: patch::Selection::Group("Row".into()),
        steps: vec![lit(0.4), lit(0.7), lit(1.0)],
        timing: light_show::Timing {
            speed: light_show::Speed::Hz(1.0),
            phase_spread_deg: 360.0,
            ..light_show::Timing::default()
        },
        tricks: vec![light_patch::tricks::Trick::Shuffle(11)],
        ..light_show::Recipe::default()
    };
    let mut stage = Stage {
        groups: vec![light_patch::Group {
            name: "Row".into(),
            chans: (1..=8).collect(),
        }],
        ..Stage::default()
    };
    stage.profile.effects.insert("shuffled chase".into(), chase);
    stage.trick_presets.insert(
        "Straight".into(),
        light_show::library::TrickPreset {
            tricks: Vec::new(),
            ..light_show::library::TrickPreset::default()
        },
    );
    stage
}

/// The eight pars' dimmers `seconds` into a clip of `content` (with
/// `fan` and `phase`) on the row, at 120 BPM.
fn row_at(stage: &Stage, content: &ClipContent, fan: Option<&ClipFan>, phase: f64, seconds: f64) -> Vec<f32> {
    let lane = Lane {
        target: Some(Target::Group("Row".into())),
        ..Lane::new(LaneId(1), "Row")
    };
    let mut lighting = LightingItem {
        lanes: vec![lane],
        clips: BTreeMap::new(),
    };
    lighting.clips.insert(
        ClipId(1),
        Clip {
            phase,
            fan: fan.cloned(),
            ..clip(1, 1, 0.0, 16.0, content.clone())
        },
    );
    let item = lighting.item(ItemId(1), TrackId(1), 0.0, 8.0);
    let tempo = TempoMap::constant(120.0, TimeSignature::COMMON);
    let contributions = lighting.contributions(&item, time::Seconds(seconds), &tempo, &|_| None);
    let speeds = crate::stage::default_speeds();
    let show = stage.show(&speeds);
    #[expect(clippy::cast_possible_truncation, reason = "the cue engine counts in f32")]
    let clock = seconds as f32;
    let (values, _) = crate::items::values_of(&contributions, &BTreeMap::new(), &show, stage, 0.5, clock, &Default::default());
    (1..=8)
        .map(|chan| values.get(&(chan, fixture::Attribute::Dimmer)).copied().unwrap_or(0.0))
        .collect()
}

fn chase(tricks: Option<Vec<Trick>>, trick_preset: Option<&str>, timing: TimingOverride) -> ClipContent {
    ClipContent::Effect {
        effect: "shuffled chase".into(),
        bars: None,
        params: BTreeMap::new(),
        tricks,
        trick_preset: trick_preset.map(String::from),
        timing,
    }
}

/// The training video's case on a clip: a shuffled chase fading in
/// centre-out (the fan's own wings 2, delay 0 → 1 s swapped). The centre
/// starts first and the delays follow the wings to the ends, not the
/// shuffle.
#[test]
fn a_clips_fan_has_tricks_of_its_own_whatever_order_its_effect_plays_in() {
    let stage = row();
    let content = chase(None, None, TimingOverride::default());
    let centre_out = ClipFan {
        fade: FromTo::default(),
        delay: FromTo { from: 2.0, to: 0.0 },
        tricks: vec![Trick::Wings(2)],
    };
    let arrivals = |fan: &ClipFan| {
        let mut first = [f64::NAN; 8];
        for step in 0..130 {
            let at = f64::from(step) * 0.01;
            for (slot, level) in first.iter_mut().zip(row_at(&stage, &content, Some(fan), 0.0, at)) {
                if slot.is_nan() && level > 0.0 {
                    *slot = at;
                }
            }
        }
        first
    };
    let at = arrivals(&centre_out);
    assert!(at.iter().all(|t| !t.is_nan()), "every par lights within the second: {at:?}");
    assert!(at[3] < 0.02 && at[4] < 0.02, "the centre starts first: {at:?}");
    for wing in [[at[0], at[1], at[2], at[3]], [at[7], at[6], at[5], at[4]]] {
        assert!(wing.windows(2).all(|w| w[0] > w[1]), "the delays follow the wings: {at:?}");
    }
    let shuffled = arrivals(&ClipFan {
        tricks: Vec::new(),
        ..centre_out
    });
    assert_ne!(
        shuffled.map(|t| (t * 100.0).round()),
        at.map(|t| (t * 100.0).round()),
        "without tricks of its own the fan follows the effect's shuffle"
    );
}

/// A clip's tricks replace the effect's (as a trick preset's do), a phase
/// spread of 0 runs every unit together, the clip's phase is the offset,
/// and a reversed chase is the forward one mirrored.
#[test]
fn an_effect_clips_matricks_change_what_plays() {
    let stage = row();
    let at = |content: &ClipContent, phase: f64| row_at(&stage, content, None, phase, 0.3);
    let own = at(&chase(None, None, TimingOverride::default()), 0.0);
    let straight = at(&chase(Some(Vec::new()), None, TimingOverride::default()), 0.0);
    assert_ne!(own, straight, "the clip's empty chain replaced the shuffle");
    assert_eq!(
        at(&chase(None, Some("Straight"), TimingOverride::default()), 0.0),
        straight,
        "as the preset's does"
    );
    let lockstep = TimingOverride {
        phase_x: Some(FromTo { from: 0.0, to: 0.0 }),
        ..TimingOverride::default()
    };
    let together = at(&chase(None, None, lockstep), 0.0);
    assert!(together.windows(2).all(|w| w[0] == w[1]), "{together:?}");
    let offset = |from: f64| TimingOverride {
        phase_x: Some(FromTo { from, to: from + 360.0 }),
        ..TimingOverride::default()
    };
    assert_eq!(
        at(&chase(None, None, TimingOverride::default()), 0.5),
        at(&chase(None, None, offset(180.0)), 0.0),
        "phase 0.5 is 180°"
    );
    assert_ne!(at(&chase(None, None, TimingOverride::default()), 0.5), own);
    let slower = TimingOverride {
        speed: Some(FromTo { from: 30.0, to: 30.0 }),
        ..TimingOverride::default()
    };
    assert_ne!(at(&chase(None, None, slower), 0.0), own, "a speed in BPM over the effect's");
    let reversed = TimingOverride {
        direction: Some(Direction::Reverse),
        ..TimingOverride::default()
    };
    assert_ne!(at(&chase(Some(Vec::new()), None, reversed), 0.0), straight, "the other end leads");
}

/// A clip picks one position: the chase in blocks of four, one block per
/// clip ("one section per Go"), the rest of the row left alone.
#[test]
fn a_clip_picks_one_block_of_its_effect() {
    let stage = row();
    let section = |index| {
        let tricks = vec![Trick::Block(4), Trick::Pick { index, of: None }];
        row_at(&stage, &chase(Some(tricks), None, TimingOverride::default()), None, 0.0, 0.3)
    };
    let (first, second) = (section(0), section(1));
    assert!(
        first[..4].iter().all(|v| *v > 0.0) && first[4..].iter().all(|v| *v == 0.0),
        "{first:?}"
    );
    assert!(
        second[..4].iter().all(|v| *v == 0.0) && second[4..].iter().all(|v| *v > 0.0),
        "{second:?}"
    );
}

/// A recipe naming a whole trick preset of the stage's finds it through
/// the stage's show — tricks and timing, live.
#[test]
fn a_full_trick_preset_resolves_through_the_stage() {
    let mut stage = row();
    stage.trick_presets.insert(
        "Backwards".into(),
        light_show::library::TrickPreset {
            tricks: vec![light_patch::tricks::Trick::Reverse],
            direction: Some(light_show::Play::Bounce),
            ..light_show::library::TrickPreset::default()
        },
    );
    let speeds = crate::stage::default_speeds();
    let show = stage.show(&speeds);
    let recipe = light_show::Recipe {
        tricks_ref: Some("Backwards".into()),
        ..stage.profile.effects["shuffled chase"].clone()
    };
    assert!(recipe.trick_preset(&show).is_some(), "the stage's show carries its presets");
    assert_eq!(recipe.effective_tricks(&show).first(), Some(&light_patch::tricks::Trick::Reverse));
    assert_eq!(recipe.effective_timing(&show).direction, light_show::Play::Bounce);
}

/// Sixty sets on the wash a beat each, the level and colour another on
/// each, every fifth dark (so the next one's colour moves in black),
/// every third riding an effect and every fourth crossfading; set
/// `edited` half as bright, in the next colour.
fn sixty_sets(stage: &Stage, edited: u32) -> Vec<Item> {
    let effects: Vec<&String> = stage.profile.effects.keys().collect();
    let mut sets = LightingItem {
        lanes: vec![Lane {
            target: Some(Target::Role("Wash".into())),
            ..Lane::new(LaneId(1), "Wash palettes")
        }],
        clips: BTreeMap::new(),
    };
    for n in 0..60_u32 {
        let level = if n % 5 == 4 {
            0.0
        } else {
            f64::from(n % 5 + 1) / 5.0 * if n == edited { 0.5 } else { 1.0 }
        };
        let colour = n as usize + usize::from(n == edited);
        let set = ClipContent::Preset {
            kind: PresetKind::Set,
            name: "set".into(),
            palettes: Palettes {
                level: Some(level),
                colour: stage
                    .palettes
                    .colors
                    .get(colour % stage.palettes.colors.len())
                    .map(|c| c.name.clone()),
                effects: if n % 3 == 0 {
                    vec![EffectRef::named(effects[n as usize % effects.len()].clone())]
                } else {
                    Vec::new()
                },
                ..Palettes::default()
            },
        };
        let clip = Clip {
            tracks: n % 2 == 1,
            fade_in: if n % 4 == 0 { 0.5 } else { 0.0 },
            ..clip(n + 1, 1, f64::from(n), 1.0, set)
        };
        sets.clips.insert(clip.id, clip);
    }
    vec![sets.item(ItemId(1), TrackId(1), 1.0, 30.0)]
}

/// An edit late in a cue stack rebuilt from what the build before played
/// (its takes before the edit kept, the play-through resumed after them)
/// gives every frame a build from nothing gives.
#[test]
fn a_stack_rebuilt_from_the_build_before_is_one_built_from_nothing() {
    let stage = Arc::new(norco());
    let list = show_list();
    let lists = lists(std::slice::from_ref(&list));
    let tempo = TempoMap::constant(128.0, TimeSignature::COMMON);
    let numbers = stage.table.universes();
    let playing = |items| PlayingItems {
        stage: stage.clone(),
        lists: &lists,
        items,
        tempo: &tempo,
        rate: RATE,
        hz: HZ,
        hand: None,
    };
    let (was, now) = (sixty_sets(&stage, u32::MAX), sixty_sets(&stage, 50));
    let before = ItemLights::build(&playing(&was));
    let (mut resumed, _) = ItemLights::rebuild_around(&playing(&now), before.working_memory(), &[(1.0, 31.0)], &before.played());
    let mut fresh = ItemLights::build(&playing(&now));
    let mut changing = 0;
    let mut last = None;
    for k in 0..1_300 {
        let want: Vec<[u8; 512]> = numbers.iter().map(|n| *fresh.evaluate(k).universe(*n).unwrap()).collect();
        let got: Vec<[u8; 512]> = numbers.iter().map(|n| *resumed.evaluate(k).universe(*n).unwrap()).collect();
        assert!(got == want, "frame {k}");
        changing += usize::from(last.as_ref() != Some(&want));
        last = Some(want);
    }
    assert!(changing > 100, "the sets move ({changing})");
}

/// A show plays the same wherever its items sit (#1160): every frame of
/// the items at the timeline's start is the frame of the same items
/// 3,846.609 s later (where the recital's Out Of The Black sat in one
/// session), at the same time since they start. At 123 bpm, a beat
/// never on the frame grid.
#[test]
fn the_same_items_later_on_the_timeline_give_the_same_frames_from_their_start() {
    const LATER: f64 = 3_846.609;
    let stage = Arc::new(norco());
    let list = show_list();
    let lists = lists(std::slice::from_ref(&list));
    let tempo = TempoMap::constant(123.0, TimeSignature::COMMON);
    let numbers = stage.table.universes();
    let here = items(&stage, &list);
    let there: Vec<Item> = here
        .iter()
        .map(|item| Item {
            position: item.position + LATER,
            ..item.clone()
        })
        .collect();
    let build = |items: &[Item]| {
        ItemLights::build(&PlayingItems {
            stage: stage.clone(),
            lists: &lists,
            items,
            tempo: &tempo,
            rate: RATE,
            hz: HZ,
            hand: None,
        })
    };
    let (mut at_start, mut later) = (build(&here), build(&there));
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a frame number")]
    let first_later = (LATER * f64::from(HZ)) as u64;
    let mut changing = 0;
    let mut before = None;
    for j in 0..FRAMES {
        #[expect(clippy::cast_precision_loss, reason = "a frame number")]
        let since = j as f64 / f64::from(HZ);
        let want: Vec<[u8; 512]> = numbers
            .iter()
            .map(|n| *at_start.evaluate_at(j, time::Seconds(since), 0.0).universe(*n).unwrap())
            .collect();
        let got: Vec<[u8; 512]> = numbers
            .iter()
            .map(|n| {
                *later
                    .evaluate_at(first_later + j, time::Seconds(LATER + since), 0.0)
                    .universe(*n)
                    .unwrap()
            })
            .collect();
        assert!(got == want, "{since:.3} s from the start");
        changing += usize::from(before.as_ref() != Some(&want));
        before = Some(want);
    }
    assert!(changing > 1_000, "the items move ({changing} of {FRAMES})");
}

/// What a lane, a blend and an envelope do to the light, in values: worked
/// out by hand.
#[test]
fn lanes_and_blends_do_what_they_say() {
    use crate::items::values_of;
    use fixture::Attribute;
    let stage = norco();
    let speeds = crate::stage::default_speeds();
    let show = stage.show(&speeds);
    let looks: Vec<&String> = stage.profile.looks.keys().collect();
    let chans: Vec<u32> = stage
        .defaults
        .keys()
        .filter(|(_, a)| *a == Attribute::Dimmer)
        .map(|(c, _)| *c)
        .collect();
    let set = |level: f64| ClipContent::Preset {
        kind: PresetKind::Set,
        name: "level".into(),
        palettes: Palettes {
            level: Some(level),
            ..Palettes::default()
        },
    };
    let one = *chans.iter().min().unwrap();
    let on_one = Some(Target::Fixtures(vec![one]));
    let dimmers = |over: Vec<(Lane, Clip)>| {
        let mut lights = LightingItem {
            lanes: vec![Lane::new(LaneId(1), "under")],
            clips: [(ClipId(1), clip(1, 1, 0.0, 8.0, set(0.8)))].into(),
        };
        for (lane, clip) in over {
            lights.lanes.push(lane);
            lights.clips.insert(clip.id, clip);
        }
        let contributions = lights.contributions_at(2.0, &|_| None);
        let (values, _) = values_of(&contributions, &lists(&[]), &show, &stage, 0.5, 1.0, &stage.defaults);
        let of = |chan| (values[&(chan, Attribute::Dimmer)] * 1000.0).round() / 1000.0;
        (of(one), of(*chans.iter().max().unwrap()))
    };
    let over = |blend, target: Option<Target>| {
        let clip = Clip {
            blend,
            intensity: 0.5,
            target,
            ..clip(2, 2, 0.0, 8.0, set(0.5))
        };
        dimmers(vec![(Lane::new(LaneId(2), "over"), clip)])
    };
    assert_eq!(over(Blend::Subtract, on_one.clone()), (0.55, 0.8), "0.8 less a half of a half");
    // Half the way from as it was to a half of it.
    assert_eq!(over(Blend::Multiply, on_one.clone()), (0.6, 0.8));
    assert_eq!(over(Blend::Mask, on_one), (0.6, 0.8), "a mask leaves what it doesn't play on");
    assert_eq!(over(Blend::Mask, None), (0.6, 0.6));
    // A look on a lane of colours leaves every level.
    let colours = Lane {
        attributes: Attributes::Colour,
        ..Lane::new(LaneId(2), "colours")
    };
    let looked = clip(2, 2, 0.0, 8.0, ClipContent::Look { look: looks[0].clone() });
    assert_eq!(dimmers(vec![(colours, looked)]), (0.8, 0.8));
}
