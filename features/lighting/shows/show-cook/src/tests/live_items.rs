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
use crate::live_items::{ItemLights, PlayingItems};
use item::{Item, ItemId};
use lighting_item::{
    Blend, Clip, ClipContent, ClipFan, ClipId, Direction, EffectRef, FromTo, Lane, LaneId, LightingItem, Palettes, PresetKind,
    TimingOverride, Trick,
};
use palette::Target;
use show::CueListId;
use tempo_map::{TempoMap, TimeSignature};
use time::SampleRate;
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

#[test]
fn every_frame_of_lighting_items_evaluated_live_is_the_cooks() {
    live_is_the_cooks(&TempoMap::constant(128.0, TimeSignature::COMMON));
}

/// A clip after a tempo change fades over its beats at the tempo there.
#[test]
fn live_is_the_cooks_past_a_tempo_change() {
    let point = |at: f64, bpm: f64| tempo_map::TempoPoint {
        at,
        bpm,
        signature: None,
        shape: tempo_map::TempoShape::default(),
        tension: 0.0,
    };
    let points = [point(4.0, 84.0), point(11.0, 170.0)];
    live_is_the_cooks(&TempoMap::from_points(128.0, TimeSignature::COMMON, points));
}

fn live_is_the_cooks(tempo: &TempoMap) {
    let stage = norco();
    let list = show_list();
    let lists = lists(std::slice::from_ref(&list));
    let items = items(&stage, &list);
    let numbers = stage.table.universes();
    let read: Vec<(&Item, LightingItem)> = items
        .iter()
        .map(|item| (item, LightingItem::from_data(&item.data).unwrap()))
        .collect();
    let cook = ItemsCook {
        stage: &stage,
        lists: &lists,
        tempo,
        rate: RATE,
        hz: HZ,
    };
    let mut speeds = crate::stage::default_speeds();
    let mut lights = ItemLights::build(&PlayingItems {
        stage: Arc::new(stage.clone()),
        lists: &lists,
        items: &items,
        tempo,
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

/// The song goes from 120 to 100 at bar 9, then slows from 100 to 50: a
/// one-bar chase is on every downbeat and never runs backwards, and the time
/// a clip has played only grows.
#[test]
fn a_chase_stays_on_the_beat_through_tempo_changes() {
    use tempo_map::{TempoMap, TempoPoint, TimeSignature};
    let tempo = TempoMap::from_points(
        120.0,
        TimeSignature::COMMON,
        [TempoPoint::new(16.0, 100.0), TempoPoint::new(40.0, 50.0)],
    );
    let one_bar = light_show::Timing {
        speed: light_show::Speed::Master("Song".into()),
        measure: 4.0,
        ..light_show::Timing::default()
    };
    let start = 2.0;
    let cycles = |at: f64| {
        let at = time::Seconds(at);
        one_bar.cycles(crate::items::song_clock(&tempo, start, at), &crate::items::speeds_at(&tempo, at))
    };
    let first = tempo.beats_at(time::Seconds(start)).0;
    for bar in 1..24_u8 {
        let downbeat = tempo.seconds_at(time::Beats(first + f64::from(bar) * 4.0)).0;
        assert!((cycles(downbeat) - f32::from(bar)).abs() < 1e-3, "bar {bar}: {}", cycles(downbeat));
    }
    let (mut turned, mut played) = (0.0, 0.0);
    for frame in 80..2_400_u32 {
        let at = f64::from(frame) / 40.0;
        assert!(cycles(at) >= turned - 1e-4, "back at {at}");
        turned = cycles(at);
        // A clip that began on beat 28, 14 s in.
        let beats = tempo.beats_at(time::Seconds(at)).0 - 28.0;
        if beats >= 0.0 {
            let on = crate::items::elapsed(&tempo, time::Seconds(at), beats, beats);
            assert!((on - (at - 14.0)).abs() < 1e-6 && on >= played, "{on} s at {at}");
            played = on;
        }
    }
    // Twice as fast, begun after the change to 100: 2 beats of the song, 4 of its own.
    let at = tempo.seconds_at(time::Beats(36.0));
    assert!((crate::items::elapsed(&tempo, at, 4.0, 2.0) - 2.4).abs() < 1e-6);
}

/// A hit sixteen seconds long: after a frame skipped, or a jump into the
/// middle of it, it rings on as if it had been played through.
#[test]
fn a_long_hit_rings_on_after_a_jump_into_it() {
    let mut stage = norco();
    let long = stage.profile.effects.get_mut("white out").expect("a hit of the library");
    assert!(long.timing.once);
    long.timing.measure = 32.0;
    let stage = Arc::new(stage);
    let lane = Lane {
        target: Some(Target::Role("Wash".into())),
        ..Lane::new(LaneId(1), "Hits")
    };
    let mut lighting = LightingItem {
        lanes: vec![lane],
        clips: BTreeMap::new(),
    };
    lighting.clips.insert(ClipId(1), clip(1, 1, 0.0, 32.0, effect("white out", None)));
    let items = [lighting.item(ItemId(1), TrackId(1), 1.0, 20.0)];
    let lists = lists(&[]);
    let tempo = TempoMap::constant(120.0, TimeSignature::COMMON);
    let build = || {
        ItemLights::build(&PlayingItems {
            stage: stage.clone(),
            lists: &lists,
            items: &items,
            tempo: &tempo,
            rate: RATE,
            hz: HZ,
            hand: None,
        })
    };
    let numbers = stage.table.universes();
    let play = |lights: &mut ItemLights, k: u64| -> Vec<[u8; 512]> {
        let frame = lights.evaluate(k);
        numbers.iter().map(|n| *frame.universe(*n).unwrap()).collect()
    };
    let mut through = build();
    let want: Vec<Vec<[u8; 512]>> = (0..800).map(|k| play(&mut through, k)).collect();
    let moving = want[200..600].windows(2).filter(|two| two[0] != two[1]).count();
    assert!(moving > 30, "still going long after it began ({moving})");
    let mut skipped = build();
    for k in (0..200).chain(201..450).chain(700..800).chain(300..500) {
        assert!(play(&mut skipped, k) == want[k as usize], "frame {k}");
    }
    let mut late = build();
    for k in 450..800 {
        assert!(play(&mut late, k) == want[k as usize], "frame {k}, from the middle");
    }
    // Over at 17 s, then the song slows to half: gone into, it stays over.
    let slower = TempoMap::from_points(120.0, TimeSignature::COMMON, [tempo_map::TempoPoint::new(36.0, 60.0)]);
    let slowed = || {
        ItemLights::build(&PlayingItems {
            stage: stage.clone(),
            lists: &lists,
            items: &items,
            tempo: &slower,
            rate: RATE,
            hz: HZ,
            hand: None,
        })
    };
    let (mut through, mut late) = (slowed(), slowed());
    let want = (0..=800).map(|k| play(&mut through, k)).last();
    assert!(Some(play(&mut late, 800)) == want, "20 s in");
}

/// A white flash over a blue mover with a colour wheel: the wheel stays where
/// it is, not away to its open slot and back.
#[test]
fn a_flash_leaves_a_colour_wheel_where_it_is() {
    let stage = Arc::new(norco());
    let (chan, mover) = stage
        .table
        .iter()
        .find(|(_, patched)| {
            patched.map.footprint == 11
                && patched
                    .map
                    .channels
                    .iter()
                    .any(|(_, a)| matches!(a, fixture::Attribute::ColorWheel { .. }))
        })
        .expect("a mini gobo");
    let wheel = mover
        .map
        .channels
        .iter()
        .find(|(_, a)| matches!(a, fixture::Attribute::ColorWheel { .. }))
        .unwrap()
        .0;
    let (universe, at) = (mover.address.universe, usize::from(mover.address.start_channel - 1 + wheel));
    let lanes = vec![Lane {
        target: Some(Target::Fixtures(vec![chan])),
        ..Lane::new(LaneId(1), "Mover")
    }];
    let blue = ClipContent::Preset {
        kind: PresetKind::Colour,
        name: "House Blue".into(),
        palettes: Default::default(),
    };
    let mut lighting = LightingItem {
        lanes,
        clips: BTreeMap::new(),
    };
    lighting.clips.insert(ClipId(1), clip(1, 1, 0.0, 16.0, blue));
    lighting.clips.insert(ClipId(2), clip(2, 1, 4.0, 1.0, effect("flash", None)));
    let items = [lighting.item(ItemId(1), TrackId(1), 0.0, 8.0)];
    let lists = lists(&[]);
    let mut lights = ItemLights::build(&PlayingItems {
        stage: stage.clone(),
        lists: &lists,
        items: &items,
        tempo: &TempoMap::constant(120.0, TimeSignature::COMMON),
        rate: RATE,
        hz: HZ,
        hand: None,
    });
    let wheels: Vec<u8> = (10..200).map(|k| lights.evaluate(k).universe(universe).unwrap()[at]).collect();
    assert!(wheels[0] > 0, "its blue slot");
    assert!(wheels.iter().all(|byte| *byte == wheels[0]), "{wheels:?}");
}

/// Double time on the desk: what loops on the song's beat is twice as far on,
/// so it's on the beat still.
#[test]
fn an_effect_on_the_desk_loops_at_its_columns_speed() {
    let stage = Arc::new(norco());
    let lists = lists(&[]);
    let tempo = TempoMap::constant(120.0, TimeSignature::COMMON);
    let numbers = stage.table.universes();
    // At the times double speed's frames are twice as far on as.
    let frames = |name: &str, speed: f64| -> Vec<Vec<[u8; 512]>> {
        let lane = Lane {
            target: Some(Target::Role("Wash".into())),
            ..Lane::new(LaneId(1), "FX")
        };
        let mut lighting = LightingItem {
            lanes: vec![lane],
            clips: BTreeMap::new(),
        };
        lighting.clips.insert(
            ClipId(1),
            Clip {
                speed,
                ..clip(1, 1, 0.0, 400.0, effect(name, None))
            },
        );
        let desk = lighting.item(ItemId(1), TrackId(1), 0.0, 200.0);
        let mut lights = ItemLights::build(&PlayingItems {
            stage: stage.clone(),
            lists: &lists,
            items: &[],
            tempo: &tempo,
            rate: RATE,
            hz: HZ,
            hand: None,
        });
        let overlay = crate::live_items::prepare_overlay(&stage, &lists, Some(desk), &tempo, lights.start());
        lights = lights.with_overlay(overlay);
        (0..60_u8)
            .map(|k| {
                let at = time::Seconds((f64::from(k) + 0.4) / 20.0 / speed);
                let frame = lights.evaluate_at(u64::from(k), at, 0.0);
                numbers.iter().map(|n| *frame.universe(*n).unwrap()).collect()
            })
            .collect()
    };
    let on_the_beat = stage
        .profile
        .effects
        .iter()
        .filter(|(_, recipe)| !recipe.timing.once && recipe.timing.speed.master() == Some("Song"));
    let mut seen = 0;
    for (name, _) in on_the_beat.take(12) {
        let normal = frames(name, 1.0);
        if normal.windows(2).all(|two| two[0] == two[1]) {
            continue;
        }
        let double = frames(name, 2.0);
        assert!(double.iter().zip(&normal).all(|(double, normal)| double == normal), "{name}");
        seen += 1;
    }
    assert!(seen > 2, "{seen} effects that move");
}

/// A circle measured in metres, played as a clip of its own over a position,
/// moves the heads about the point the position aims them at, live and in
/// the cook alike.
#[test]
fn a_circle_in_metres_moves_the_aim_another_clip_sets() {
    let stage = Arc::new(norco());
    let tempo = TempoMap::constant(120.0, TimeSignature::COMMON);
    let point = stage.palettes.focus.first().expect("a focus point").name.clone();
    let movers = Lane {
        target: Some(Target::Role("Movers".into())),
        ..Lane::new(LaneId(1), "Movers")
    };
    let of = |circle: Option<&str>| {
        let mut lighting = LightingItem {
            lanes: vec![
                movers.clone(),
                Lane {
                    id: LaneId(2),
                    ..movers.clone()
                },
            ],
            clips: BTreeMap::new(),
        };
        let position = ClipContent::Preset {
            kind: PresetKind::Position,
            name: point.clone(),
            palettes: Default::default(),
        };
        lighting.clips.insert(ClipId(1), clip(1, 1, 0.0, 40.0, position));
        if let Some(name) = circle {
            lighting.clips.insert(ClipId(2), clip(2, 2, 0.0, 40.0, effect(name, None)));
        }
        [lighting.item(ItemId(1), TrackId(1), 0.0, 20.0)]
    };
    let still = frames_of(&stage, &of(None), 0..80);
    let circle = of(Some("room circle"));
    let moved = frames_of(&stage, &circle, 0..80);
    assert_ne!(still, moved, "it moves them");
    assert!(moved[10..].windows(21).any(|frames| frames[0] != frames[20]), "and keeps moving");
    let read: Vec<(&Item, LightingItem)> = circle
        .iter()
        .map(|item| (item, LightingItem::from_data(&item.data).unwrap()))
        .collect();
    let cook = ItemsCook {
        stage: &stage,
        lists: &lists(&[]),
        tempo: &tempo,
        rate: RATE,
        hz: HZ,
    };
    let mut speeds = crate::stage::default_speeds();
    for k in [0, 7, 40, 79] {
        let cooked = frame(cook, &read, k as u64, &mut speeds);
        for (n, live) in stage.table.universes().iter().zip(&moved[k]) {
            assert!(cooked.universe(*n) == Some(live), "frame {k}, universe {n:?}");
        }
    }
}

/// Red added to every fixture it plays on, per frame.
#[derive(Debug)]
struct Redder;

impl crate::per_frame::PerFrameEffects for Redder {
    fn plays(&self, effect: &str) -> bool {
        effect == "redder"
    }

    fn player(&self, _: &[Arc<crate::per_frame::PerFrameClip>]) -> Box<dyn crate::per_frame::PerFramePlayer> {
        Box::new(Redder)
    }
}

impl crate::per_frame::PerFramePlayer for Redder {
    fn frame(
        &mut self,
        clip: &crate::per_frame::PerFrameClip,
        _: crate::per_frame::PerFrameAt<'_>,
        out: &mut Vec<crate::per_frame::PerFrameValue>,
    ) {
        out.clear();
        out.extend(clip.fixtures.iter().map(|on| crate::per_frame::PerFrameValue {
            chan: on.chan,
            attr: fixture::Attribute::ColorAdd {
                channel: fixture::ColorChannel::Red,
            },
            value: 1.0,
            relative: true,
        }));
    }
}

/// A per-frame effect that moves a colour shows over a colour picked by
/// name, not only over one set by its channels.
#[test]
fn a_per_frame_colour_shows_over_a_named_colour() {
    let mut stage = norco();
    stage.per_frame = Some(Arc::new(Redder));
    let stage = Arc::new(stage);
    let blue = stage
        .palettes
        .colors
        .iter()
        .find(|colour| colour.name.contains("Blue"))
        .expect("a blue")
        .name
        .clone();
    let of = |effects: bool| {
        let lane = Lane {
            target: Some(Target::Role("Wash".into())),
            ..Lane::new(LaneId(1), "Wash")
        };
        let mut lighting = LightingItem {
            lanes: vec![lane.clone(), Lane { id: LaneId(2), ..lane }],
            clips: BTreeMap::new(),
        };
        let colour = ClipContent::Preset {
            kind: PresetKind::Colour,
            name: blue.clone(),
            palettes: Default::default(),
        };
        lighting.clips.insert(ClipId(1), clip(1, 1, 0.0, 40.0, colour));
        if effects {
            lighting.clips.insert(ClipId(2), clip(2, 2, 0.0, 40.0, effect("redder", None)));
        }
        [lighting.item(ItemId(1), TrackId(1), 0.0, 20.0)]
    };
    let blue = frames_of(&stage, &of(false), 10..11);
    let redder = frames_of(&stage, &of(true), 10..11);
    let raised = |a: &[u8; 512], b: &[u8; 512]| a.iter().zip(b).filter(|(a, b)| b.saturating_sub(**a) > 100).count();
    let raised: usize = blue[0].iter().zip(&redder[0]).map(|(a, b)| raised(a, b)).sum();
    assert!(raised > 0, "the red it adds is on the wire");
}

/// Every universe of `frames` of `items` played from `tempo`.
fn frames_of(stage: &Arc<Stage>, items: &[Item], frames: std::ops::Range<u64>) -> Vec<Vec<[u8; 512]>> {
    let mut lights = ItemLights::build(&PlayingItems {
        stage: stage.clone(),
        lists: &lists(&[]),
        items,
        tempo: &TempoMap::constant(120.0, TimeSignature::COMMON),
        rate: RATE,
        hz: HZ,
        hand: None,
    });
    let numbers = stage.table.universes();
    frames
        .map(|k| {
            let frame = lights.evaluate(k);
            numbers.iter().map(|n| *frame.universe(*n).unwrap()).collect()
        })
        .collect()
}

/// A hit on the first beat of an item, 4 s long.
fn a_hit() -> LightingItem {
    let lane = Lane {
        target: Some(Target::Role("Wash".into())),
        ..Lane::new(LaneId(1), "Hits")
    };
    LightingItem {
        lanes: vec![lane],
        clips: BTreeMap::from([(ClipId(1), clip(1, 1, 0.0, 8.0, effect("white out", None)))]),
    }
}

/// An item muted takes its hits with it, and so does one trimmed past them
/// and laid at the song's start.
#[test]
fn a_hit_of_a_muted_item_or_trimmed_away_isnt_played() {
    let stage = Arc::new(norco());
    let still = frames_of(&stage, &[], 0..80);
    let item = a_hit().item(ItemId(1), TrackId(1), 0.0, 4.0);
    assert!(frames_of(&stage, std::slice::from_ref(&item), 0..80) != still);
    let muted = Item {
        muted: true,
        ..item.clone()
    };
    assert!(frames_of(&stage, &[muted], 0..80) == still, "muted");
    let trimmed = Item { offset: 2.0, ..item };
    assert!(frames_of(&stage, &[trimmed], 0..80) == still, "trimmed");
}

/// A look with a fade in of four beats, its item trimmed past it: at full from
/// its first frame, not faded in again.
#[test]
fn an_item_trimmed_past_a_looks_fade_starts_at_full() {
    let stage = norco();
    let item = sixty_sets(&stage, 60).remove(0);
    let mut read = LightingItem::from_data(&item.data).unwrap();
    read.clips.retain(|id, _| id.0 == 1);
    let first = read.clips.get_mut(&ClipId(1)).unwrap();
    (first.length, first.fade_in) = (16.0, 4.0);
    let tempo = TempoMap::constant(120.0, TimeSignature::COMMON);
    for (trimmed, left) in [(0.0, 4.0), (1.0, 2.0), (3.0, 0.0)] {
        let item = Item {
            offset: trimmed,
            position: 5.0 + trimmed,
            length: 8.0 - trimmed,
            ..item.clone()
        };
        let folded = crate::items::folded(&[(&item, &read)], &tempo).unwrap();
        let clip = folded.read.clips.values().next().unwrap();
        assert!((clip.fade_in - left).abs() < 1e-6, "{trimmed}: {}", clip.fade_in);
    }
}

/// A hit grouped into an item of its own rings where it did, once.
#[test]
fn a_hit_in_a_group_rings_as_it_did() {
    let stage = Arc::new(norco());
    let alone = |start: f64| {
        let mut read = a_hit();
        read.clips.get_mut(&ClipId(1)).unwrap().start = start;
        read
    };
    let whole = alone(1.0).item(ItemId(1), TrackId(1), 0.0, 6.0);
    let mut outer = LightingItem {
        lanes: vec![Lane::new(LaneId(1), "Groups")],
        clips: BTreeMap::new(),
    };
    let nested = ClipContent::Item { item: ItemId(2) };
    outer.clips.insert(ClipId(1), clip(1, 1, 1.0, 8.0, nested));
    let group = Item {
        muted: true,
        ..alone(0.0).item(ItemId(2), TrackId(1), 0.0, 6.0)
    };
    let grouped = [outer.item(ItemId(1), TrackId(1), 0.0, 6.0), group];
    assert!(frames_of(&stage, &grouped, 0..200) == frames_of(&stage, &[whole], 0..200));
}

/// A group looped plays its hit each time round, as the same hits laid one
/// after another, from the middle of it too.
#[test]
fn a_hit_in_a_looped_group_rings_each_time_round() {
    let stage = Arc::new(norco());
    let hits = |starts: &[f64]| {
        let one = a_hit().clips[&ClipId(1)].clone();
        LightingItem {
            clips: starts
                .iter()
                .zip(1..)
                .map(|(start, n)| {
                    let id = ClipId(n);
                    (
                        id,
                        Clip {
                            id,
                            start: *start,
                            length: 1.0,
                            ..one.clone()
                        },
                    )
                })
                .collect(),
            ..a_hit()
        }
    };
    let group = Item {
        muted: true,
        ..hits(&[0.5]).item(ItemId(2), TrackId(1), 0.0, 6.0)
    };
    for (offset, laid) in [(0.0, [1.5, 3.5, 5.5, 7.5]), (1.0, [2.5, 4.5, 6.5, 8.5])] {
        let mut outer = LightingItem {
            lanes: vec![Lane::new(LaneId(1), "Groups")],
            clips: BTreeMap::new(),
        };
        let looped = Clip {
            looped: true,
            loop_beats: Some(2.0),
            offset,
            ..clip(1, 1, 1.0, 8.0, ClipContent::Item { item: ItemId(2) })
        };
        outer.clips.insert(ClipId(1), looped);
        let grouped = [outer.item(ItemId(1), TrackId(1), 0.0, 6.0), group.clone()];
        let whole = hits(&laid).item(ItemId(1), TrackId(1), 0.0, 6.0);
        assert!(
            frames_of(&stage, &grouped, 0..200) == frames_of(&stage, &[whole], 0..200),
            "from {offset}"
        );
    }
}

/// A hit is as long as its clip says, in bars.
#[test]
fn a_hit_is_as_long_as_its_clip_says() {
    let stage = Arc::new(norco());
    let still = frames_of(&stage, &[], 0..200);
    let rings = |bars: Option<f64>| {
        let mut read = a_hit();
        read.clips.get_mut(&ClipId(1)).unwrap().content = effect("white out", bars);
        let frames = frames_of(&stage, &[read.item(ItemId(1), TrackId(1), 0.0, 6.0)], 0..200);
        frames.iter().zip(&still).filter(|(frame, still)| frame != still).count()
    };
    let (short, long) = (rings(Some(0.5)), rings(Some(1.5)));
    assert!(short > 0 && long > short * 2, "{short} frames, {long} at three times the bars");
}

/// A relay pack's lamp channel is its light: switched on and off it's a strobe,
/// held to the ceiling as any. A lamp channel beside a dimmer isn't light.
#[test]
fn a_relay_packs_sockets_are_under_the_strobe_ceiling() {
    let data = lighting_data::root().join("data");
    let docs = light_fixture::Library::load_dir(data.join("fixtures"));
    let mut stage = norco();
    let pack = dmx_encode::table::VenueFixture {
        chan: Some(1),
        manufacturer: Some("ADJ / Eliminator Lighting".into()),
        model: Some("MBDMX-PLUS".into()),
        universe: Some(1),
        address: Some(11),
        ..Default::default()
    };
    stage.table = dmx_encode::PatchTable::from_venue(&[pack], &docs);
    let lamps = crate::live_items::lamps(&stage, &light_safety::SafetyRules::default());
    assert_eq!(lamps.len(), 1);
    let mut wire = light_safety_engine::wire::Wire::default();
    wire.set(&lamps, 3.0);
    let (mut on, mut rose) = (false, 0);
    for k in 0..40 {
        let mut levels = [[0; 512]];
        levels[0][10] = if k % 4 < 2 { 255 } else { 0 };
        wire.clamp(&[1], &mut levels, &[], 1.0 / 40.0);
        let now = levels[0][10] >= 128;
        rose += usize::from(now && !on);
        on = now;
    }
    assert_eq!(rose, 3);
}

/// A hit is as strong as its clip: at none it lights nothing, at half less than
/// at full.
#[test]
fn a_hit_is_as_strong_as_its_clip() {
    let stage = Arc::new(norco());
    let at = |intensity: f64| {
        let mut hit = a_hit();
        hit.clips.get_mut(&ClipId(1)).unwrap().intensity = intensity;
        let frames = frames_of(&stage, &[hit.item(ItemId(1), TrackId(1), 0.0, 4.0)], 0..20);
        let sum = |frame: &Vec<[u8; 512]>| frame.iter().flatten().map(|b| u64::from(*b)).sum::<u64>();
        frames.iter().map(sum).max().unwrap()
    };
    let (none, half, full) = (at(0.0), at(0.5), at(1.0));
    let still = frames_of(&stage, &[], 0..1);
    assert_eq!(none, still[0].iter().flatten().map(|b| u64::from(*b)).sum::<u64>());
    assert!(none < half && half < full, "{none} {half} {full}");
}

/// An effect that goes round and round stops when it's let go on the desk; a
/// hit rings out.
#[test]
fn an_effect_let_go_on_the_desk_stops() {
    let stage = Arc::new(norco());
    let looping = stage.profile.effects.iter().find(|(_, shape)| !shape.timing.once);
    let looping = looping.map(|(name, _)| name.clone()).expect("an effect that loops");
    let still = frames_of(&stage, &[], 0..40);
    for (name, rings) in [("white out", true), (looping.as_str(), false)] {
        let mut read = a_hit();
        let mut content = effect(name, None);
        if let ClipContent::Effect { params, .. } = &mut content {
            params.insert("let-go".into(), 1.0);
        }
        read.clips.get_mut(&ClipId(1)).unwrap().content = content;
        let frames = frames_of(&stage, &[read.item(ItemId(1), TrackId(1), 0.0, 4.0)], 0..40);
        assert_eq!(frames != still, rings, "{name}");
    }
}

/// A look held by hand stays the look it was when the song's next one comes.
#[test]
fn a_held_show_keeps_its_cue() {
    use crate::live_items::{DeskOverlay, ShowAs};
    use crate::tick::Evaluate;
    let stage = Arc::new(norco());
    let level = |level: f64| ClipContent::Preset {
        kind: PresetKind::Set,
        name: "Level".into(),
        palettes: Palettes {
            level: Some(level),
            ..Palettes::default()
        },
    };
    let lane = Lane {
        target: Some(Target::Role("Wash".into())),
        ..Lane::new(LaneId(1), "Looks")
    };
    let read = LightingItem {
        lanes: vec![lane],
        clips: BTreeMap::from([
            (ClipId(1), clip(1, 1, 0.0, 4.0, level(1.0))),
            (ClipId(2), clip(2, 1, 4.0, 36.0, level(0.2))),
        ]),
    };
    let mut lights = ItemLights::build(&PlayingItems {
        stage: stage.clone(),
        lists: &lists(&[]),
        items: &[read.item(ItemId(1), TrackId(1), 0.0, 20.0)],
        tempo: &TempoMap::constant(120.0, TimeSignature::COMMON),
        rate: RATE,
        hz: HZ,
        hand: None,
    });
    let numbers = stage.table.universes();
    let at = |lights: &mut ItemLights, k: u64| -> Vec<[u8; 512]> {
        let frame = lights.evaluate(k);
        numbers.iter().map(|n| *frame.universe(*n).unwrap()).collect()
    };
    let first = at(&mut lights, 40);
    assert_ne!(at(&mut lights, 120), first, "the next look, two seconds in");
    assert_eq!(at(&mut lights, 40), first);
    lights.take_hand(&mut DeskOverlay::default().showing(ShowAs::Held, 0.0));
    assert_eq!(at(&mut lights, 41), first);
    assert_eq!(at(&mut lights, 120), first, "held in the first");
}

/// A clip on the timeline at double speed loops twice as fast, as on the desk.
#[test]
fn an_effect_on_the_timeline_loops_at_its_clips_speed() {
    let stage = Arc::new(norco());
    let item = |name: &str, speed: f64| {
        let mut read = a_hit();
        let sped = Clip {
            speed,
            ..clip(1, 1, 0.0, 400.0, effect(name, None))
        };
        read.clips.insert(ClipId(1), sped);
        [read.item(ItemId(1), TrackId(1), 0.0, 200.0)]
    };
    let numbers = stage.table.universes();
    let frames = |name: &str, speed: f64| -> Vec<Vec<[u8; 512]>> {
        let mut lights = ItemLights::build(&PlayingItems {
            stage: stage.clone(),
            lists: &lists(&[]),
            items: &item(name, speed),
            tempo: &TempoMap::constant(120.0, TimeSignature::COMMON),
            rate: RATE,
            hz: HZ,
            hand: None,
        });
        (0..60_u8)
            .map(|k| {
                let at = time::Seconds((f64::from(k) + 0.4) / 20.0 / speed);
                let frame = lights.evaluate_at(u64::from(k), at, 0.0);
                numbers.iter().map(|n| *frame.universe(*n).unwrap()).collect()
            })
            .collect()
    };
    let mut seen = 0;
    for name in on_the_beat(&stage).take(12) {
        let normal = frames(name, 1.0);
        if normal.windows(2).all(|two| two[0] == two[1]) {
            continue;
        }
        assert!(frames(name, 2.0) == normal, "{name}");
        seen += 1;
    }
    assert!(seen > 2, "{seen} effects that move");
}

/// The effects that go round on the song's beat.
fn on_the_beat(stage: &Stage) -> impl Iterator<Item = &str> {
    let shapes = stage.profile.effects.iter();
    shapes
        .filter(|(_, shape)| !shape.timing.once && shape.timing.speed.master() == Some("Song"))
        .map(|(name, _)| name.as_str())
}

/// The FX speed moved while an effect plays: it goes on from where it is.
#[test]
fn an_effect_goes_on_from_where_it_is_when_its_speed_moves() {
    use crate::tick::Evaluate;
    let stage = Arc::new(norco());
    let tempo = TempoMap::constant(120.0, TimeSignature::COMMON);
    let lists = lists(&[]);
    let desk = |name: &str, speed: f64| {
        let mut read = a_hit();
        let sped = Clip {
            speed,
            ..clip(1, 1, 0.0, 400.0, effect(name, None))
        };
        read.clips.insert(ClipId(1), sped);
        let item = read.item(ItemId(1), TrackId(1), 0.0, 200.0);
        crate::live_items::prepare_overlay(&stage, &lists, Some(item), &tempo, 0.0)
    };
    let numbers = stage.table.universes();
    let mut seen = 0;
    for name in on_the_beat(&stage).take(12) {
        let play = |moved: Option<f64>| -> Vec<Vec<[u8; 512]>> {
            let mut lights = ItemLights::build(&PlayingItems {
                stage: stage.clone(),
                lists: &lists,
                items: &[],
                tempo: &tempo,
                rate: RATE,
                hz: HZ,
                hand: None,
            });
            lights = lights.with_overlay(desk(name, 1.0));
            (0..400)
                .map(|k| {
                    if let Some(speed) = moved.filter(|_| k == 333) {
                        lights.take_hand(&mut desk(name, speed));
                    }
                    let frame = lights.evaluate(k);
                    numbers.iter().map(|n| *frame.universe(*n).unwrap()).collect()
                })
                .collect()
        };
        let (still, moved) = (play(None), play(Some(1.3)));
        assert!(moved[..=333] == still[..=333], "{name} leapt");
        seen += usize::from(moved[334..] != still[334..]);
    }
    assert!(seen > 2, "{seen} effects that go faster");
}
