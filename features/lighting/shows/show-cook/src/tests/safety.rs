//! The safety stage on what plays: over a rebuild, a panic and a crossfade
//! back to the show, read off the bytes.

use std::collections::BTreeMap;
use std::sync::Arc;

use dmx_encode::{FixtureProfile, PatchTable, Patched};
use fixture::{Attribute, ChanId, ChannelMap, ColorChannel};
use item::{Item, ItemId};
use light_safety::{BROADCAST_MAX_HZ, SafetyAction, SafetyRules};
use lighting_item::{Clip, ClipContent, ClipId, Lane, LaneId, LightingItem, PresetKind};
use palette::Target;
use tempo_map::{TempoMap, TimeSignature};
use time::SampleRate;
use track::TrackId;

use crate::Stage;
use crate::items::Lists;
use crate::live_items::{DeskOverlay, ItemLights, PlayingItems, ShowAs};
use crate::tick::Evaluate;

const HZ: u32 = 40;

fn rgb(from: u16) -> Vec<(u16, Attribute)> {
    [ColorChannel::Red, ColorChannel::Green, ColorChannel::Blue]
        .into_iter()
        .zip(from..)
        .map(|(channel, offset)| (offset, Attribute::ColorAdd { channel }))
        .collect()
}

fn patched(chan: ChanId, start_channel: u16, map: ChannelMap) -> (ChanId, Patched) {
    let profile = FixtureProfile::from_channel_map(map.clone());
    (
        chan,
        Patched {
            address: patch::DmxAddress {
                universe: 1,
                start_channel,
            },
            mirrors: Vec::new(),
            map,
            profile,
            cell: None,
        },
    )
}

/// A bare RGB bar (1, on channels 1 to 3: no dimmer), a par with a dimmer
/// (2, on 4 to 7), and an effect flashing the par five times a second.
fn stage() -> Arc<Stage> {
    use light_show::recipe::RecipeApply;
    let level = |v: f32| light_show::Step::new(vec![RecipeApply::Raw(vec![(Attribute::Dimmer, v)])]);
    let flash = light_show::Recipe {
        target: patch::Selection::Chans(vec![2]),
        steps: vec![level(1.0), level(0.0)],
        timing: light_show::Timing {
            speed: light_show::Speed::Hz(5.0),
            ..light_show::Timing::default()
        },
        ..light_show::Recipe::default()
    };
    let mut par = vec![(0, Attribute::Dimmer)];
    par.extend(rgb(1));
    let table = PatchTable::from_entries([patched(1, 1, ChannelMap::new(3, rgb(0))), patched(2, 4, ChannelMap::new(4, par))]);
    let mut stage = Stage {
        defaults: table.defaults(),
        table,
        ..Stage::default()
    };
    stage.palettes.colors.push(light_colour::ColorPreset {
        name: "White".into(),
        red: 1.0,
        green: 1.0,
        blue: 1.0,
        ..light_colour::ColorPreset::default()
    });
    stage.profile.effects.insert("flash".into(), flash);
    Arc::new(stage)
}

/// Twenty seconds of `content` on fixture `chan`.
fn playing(chan: ChanId, content: ClipContent) -> Vec<Item> {
    let lane = Lane {
        target: Some(Target::Fixtures(vec![chan])),
        ..Lane::new(LaneId(1), "One")
    };
    let clip = Clip::new(ClipId(1), LaneId(1), 0.0, 40.0, content);
    let lighting = LightingItem {
        lanes: vec![lane],
        clips: BTreeMap::from([(ClipId(1), clip)]),
    };
    vec![lighting.item(ItemId(1), TrackId(1), 0.0, 20.0)]
}

fn white() -> ClipContent {
    ClipContent::Preset {
        kind: PresetKind::Colour,
        name: "White".into(),
        palettes: Default::default(),
    }
}

fn lights(items: &[Item], rules: &SafetyRules) -> ItemLights {
    let tempo = TempoMap::constant(120.0, TimeSignature::COMMON);
    ItemLights::build(&PlayingItems {
        stage: stage(),
        lists: &Lists::default(),
        items,
        tempo: &tempo,
        rate: SampleRate::constant(48_000),
        hz: HZ,
        hand: None,
    })
    .with_safety(rules)
}

fn panicking() -> SafetyRules {
    SafetyRules::default().apply(&SafetyAction::Panic).unwrap()
}

/// The first seven channels of frame `k`.
fn bytes(lights: &mut ItemLights, k: u64) -> [u8; 7] {
    lights.evaluate(k).universe(1).unwrap()[..7].try_into().unwrap()
}

#[test]
fn a_panic_darkens_a_fixture_with_no_dimmer_whose_colour_is_an_intent() {
    let items = playing(1, white());
    let lit = bytes(&mut lights(&items, &SafetyRules::default()), 10);
    assert!(lit[..3].iter().all(|level| *level > 100), "a colour alone lights it: {lit:?}");
    assert_eq!(bytes(&mut lights(&items, &panicking()), 10), [0; 7]);
}

#[test]
fn a_panic_during_a_crossfade_back_to_the_show_is_dark_at_once() {
    let items = playing(1, white());
    let mut before = lights(&items, &SafetyRules::default());
    let show = |before: &mut ItemLights, how, k| {
        before.take_hand(&mut DeskOverlay::default().showing(how, 2.0));
        bytes(before, k)
    };
    show(&mut before, ShowAs::Held, 10);
    assert!(
        show(&mut before, ShowAs::Seen, 11)[0] > 100,
        "coming back to the show, over two seconds"
    );
    let mut after = lights(&items, &panicking());
    after.carry_from(&mut before);
    for k in 12..100 {
        assert_eq!(bytes(&mut after, k), [0; 7], "frame {k}");
    }
}

/// The show rebuilt four times a second (an edit, a press on the desk) as
/// it flashes: the ceiling holds across the rebuilds.
#[test]
fn a_rebuild_does_not_start_the_strobe_ceiling_again() {
    let items = playing(2, ClipContent::effect("flash", None));
    let busiest = |rules: &SafetyRules| {
        let mut now = lights(&items, rules);
        let (mut lit, mut rises) = (false, Vec::new());
        for k in 0..160 {
            if k % 10 == 9 {
                let mut next = lights(&items, rules);
                next.carry_from(&mut now);
                now = next;
            }
            let level = bytes(&mut now, k)[3];
            rises.push(usize::from(!lit && level >= 128));
            lit = level >= 128 || (lit && level >= 64);
        }
        rises.windows(40).map(|second| second.iter().sum::<usize>()).max().unwrap()
    };
    assert!(busiest(&SafetyRules::default()) >= 5, "it flashes five times a second");
    let school = SafetyRules::default()
        .apply(&SafetyAction::SetVenueCeiling { hz: BROADCAST_MAX_HZ })
        .unwrap();
    assert_eq!(busiest(&school), 3);
}
