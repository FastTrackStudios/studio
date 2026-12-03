//! Lighting items evaluated live equal the old per-frame items cook, frame
//! for frame, at the Norco venue with the shipped profile: effects (looped,
//! sped up, phased, added), a look, cues of Bye Bye Bye's list with fades,
//! a colour and a position preset, a nested item, two items overlapping on
//! two tracks, item fades, priorities and every blend; and a cue stack:
//! sets of palettes with effects riding on them, one tracking the one
//! before and crossfading from it, and a look that blocks.

use std::collections::BTreeMap;
use std::sync::Arc;

use item::{Item, ItemId};
use lighting_item::{Blend, Clip, ClipContent, ClipId, EffectRef, Lane, LaneId, LightingItem, Palettes, PresetKind, Target};
use show::CueListId;
use show_cook::Stage;
use show_cook::items::{ItemsCook, frame, lists};
use show_cook::live_items::{ItemLights, PlayingItems};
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
    ClipContent::Effect {
        effect: name.into(),
        bars,
        params: BTreeMap::new(),
    }
}

fn items(stage: &Stage, list: &show::CueList) -> Vec<Item> {
    let effects: Vec<&String> = stage.profile.effects.keys().collect();
    let looks: Vec<&String> = stage.profile.looks.keys().collect();
    let colour = stage.palettes.colors.first().expect("a colour").name.clone();
    let focus = stage.palettes.focus.first().map(|f| f.name.clone());
    let cue = |n: usize| ClipContent::Cue { list: list.id, cue: list.cues[n].id };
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
    add(&mut a, Clip {
        looped: true,
        fade_in: 2.0,
        ..clip(1, 1, 0.0, 32.0, effect(effects[0], Some(2.0)))
    });
    add(&mut a, Clip {
        fade_out: 4.0,
        priority: 3,
        ..clip(2, 2, 4.0, 16.0, cue(3))
    });
    add(&mut a, Clip {
        blend: Blend::Htp,
        intensity: 0.7,
        ..clip(3, 2, 20.0, 24.0, ClipContent::Look { look: looks[1].clone() })
    });
    add(&mut a, Clip {
        blend: Blend::Add,
        speed: 2.0,
        phase: 0.25,
        ..clip(4, 3, 8.0, 40.0, effect(effects[5], None))
    });
    add(&mut a, Clip {
        priority: 1,
        ..clip(5, 3, 0.0, 64.0, ClipContent::Preset { kind: PresetKind::Colour, name: colour, palettes: Default::default() })
    });
    add(&mut a, Clip {
        looped: true,
        ..clip(6, 1, 40.0, 30.0, ClipContent::Item { item: ItemId(2) })
    });
    add(&mut a, clip(7, 2, 50.0, 30.0, cue(10)));
    // The cue stack: a set on the wash, then one tracking it and fading
    // in over two beats, then a look that blocks.
    let set = |palettes: Palettes| ClipContent::Preset {
        kind: PresetKind::Set,
        name: "set".into(),
        palettes,
    };
    let riding = |n: usize| EffectRef {
        effect: effects[n].clone(),
        bars: None,
        params: BTreeMap::new(),
    };
    add(&mut a, clip(8, 4, 0.0, 24.0, set(Palettes {
        level: Some(0.8),
        colour: stage.palettes.colors.last().map(|c| c.name.clone()),
        effects: vec![riding(0)],
        ..Palettes::default()
    })));
    add(&mut a, Clip {
        tracks: true,
        fade_in: 2.0,
        ..clip(9, 4, 24.0, 10.0, set(Palettes {
            level: Some(0.4),
            effects: vec![riding(5)],
            ..Palettes::default()
        }))
    });
    add(&mut a, clip(10, 5, 34.0, 10.0, ClipContent::Look { look: looks[0].clone() }));
    let mut nested = LightingItem {
        lanes: lanes.clone(),
        clips: BTreeMap::new(),
    };
    add(&mut nested, clip(1, 2, 0.0, 8.0, effect(effects[2], None)));
    if let Some(focus) = focus {
        add(&mut nested, clip(2, 3, 2.0, 4.0, ClipContent::Preset { kind: PresetKind::Position, name: focus, palettes: Default::default() }));
    }
    let mut c = LightingItem {
        lanes,
        clips: BTreeMap::new(),
    };
    add(&mut c, Clip {
        fade_in: 1.0,
        ..clip(1, 2, 0.0, 40.0, effect(effects[3], Some(1.0)))
    });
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
    let stage = norco();
    let list = show_list();
    let lists = lists(std::slice::from_ref(&list));
    let items = items(&stage, &list);
    let tempo = TempoMap::constant(128.0, TimeSignature::COMMON);
    let numbers = stage.table.universes();
    let read: Vec<(&Item, LightingItem)> = items.iter().map(|item| (item, LightingItem::from_data(&item.data).unwrap())).collect();
    let cook = ItemsCook {
        stage: &stage,
        lists: &lists,
        tempo: &tempo,
        rate: RATE,
        hz: HZ,
    };
    let mut speeds = show_cook::stage::default_speeds();
    let mut lights = ItemLights::build(&PlayingItems {
        stage: Arc::new(stage.clone()),
        lists: &lists,
        items: &items,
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
