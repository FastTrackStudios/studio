//! The safety stage on what plays: over a rebuild, a panic and a crossfade
//! back to the show, read off the bytes.

use std::collections::BTreeMap;
use std::sync::Arc;

use dmx_encode::{FixtureProfile, PatchTable, Patched};
use fixture::{Attribute, ChanId, ChannelMap, ColorChannel};
use item::{Item, ItemId};
use light_safety::{BROADCAST_MAX_HZ, KeepOut, MovementLimit, SafetyAction, SafetyRules};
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

/// The outlet's own dark: every light, but the protected that stay lit.
#[test]
fn what_a_panic_makes_dark_leaves_a_protected_light() {
    let dark = |rules: &SafetyRules| -> Vec<u16> {
        let dark = crate::live_items::dark(&stage(), rules);
        assert!(dark.iter().all(|(universe, _, byte)| (*universe, *byte) == (1, 0)));
        dark.iter().map(|(_, channel, _)| *channel).collect()
    };
    assert_eq!(dark(&SafetyRules::default()), (0..7).collect::<Vec<_>>());
    let mut rules = SafetyRules::default();
    rules.protected.push(light_safety::Protected {
        target: patch::Selection::Chans(vec![2]),
        max_level: 1.0,
        min_level: 0.5,
        survives_blackout: true,
    });
    assert_eq!(dark(&rules), [0, 1, 2]);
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

// A moving head and an audience, on the bytes.

/// A head (3, on channels 11 to 15: 16-bit pan and tilt, a dimmer) hung 5 m
/// up and straight down at rest, in front of it (`-y`, panned to 180) an
/// audience from 3 to 12 m; and its limit: out of there, at `speed`.
fn house(speed: f32) -> (Arc<Stage>, SafetyRules) {
    house_of(speed, Attribute::Dimmer, &[])
}

/// [`house`], its head's fifth channel `last`, resting as `rest` says.
fn house_of(speed: f32, last: Attribute, rest: &[(u16, u8)]) -> (Arc<Stage>, SafetyRules) {
    let (x, y, z) = (0.0, 0.0, 5.0);
    let map = ChannelMap::new(
        5,
        vec![
            (0, Attribute::Pan),
            (1, Attribute::PanFine),
            (2, Attribute::Tilt),
            (3, Attribute::TiltFine),
            (4, last),
        ],
    );
    let (chan, mut head) = patched(3, 11, map);
    head.profile = head.profile.with_rest(rest);
    let table = PatchTable::from_entries([(chan, head)]);
    let placement = patch::Placement {
        position: patch::Vec3 { x, y, z },
        orientation: patch::Quat { w: 1.0, x, y, z: 0.0 },
    };
    let rig = light_patch::Rig::new(vec![light_patch::FixtureInfo {
        chan: 3,
        placement: Some(placement),
        manufacturer: String::new(),
        model: String::new(),
        tags: Vec::new(),
    }]);
    let groups = vec![patch::Group {
        name: "Movers".into(),
        chans: vec![3],
    }];
    let audience = KeepOut {
        name: "Audience".into(),
        from: patch::Vec3 { x: -6.0, y: -12.0, z: 0.0 },
        to: patch::Vec3 { x: 6.0, y: -3.0, z: 2.2 },
        margin_deg: 0.0,
    };
    let limit = MovementLimit {
        target: patch::Selection::Group("Movers".into()),
        pan: None,
        tilt: None,
        max_deg_per_second: Some(speed),
        keep_out: vec![audience],
    };
    let rules = SafetyRules::default()
        .apply(&SafetyAction::SetMovement { movement: vec![limit] })
        .unwrap();
    (
        Arc::new(Stage {
            defaults: table.defaults(),
            table,
            rig,
            groups,
            ..Stage::default()
        }),
        rules,
    )
}

/// Cues of the head at full, panned to 180, at each of `tilts`, a second
/// apart.
fn aimed(stage: &Arc<Stage>, tilts: &[f32], rules: &SafetyRules) -> ItemLights {
    let mut lights = starting(stage, tilts, rules);
    // Long enough at its first aim to be there, wherever it was.
    for _ in 0..5 * HZ {
        lights.evaluate(0);
    }
    lights
}

/// [`aimed`], as the engine starts.
fn starting(stage: &Arc<Stage>, tilts: &[f32], rules: &SafetyRules) -> ItemLights {
    let list = show::CueListId(1);
    let cue = |tilt: f32| {
        let value = |attr, value| light_show::CueValue { chan: 3, attr, value };
        light_show::Cue {
            values: vec![
                value(Attribute::Dimmer, 1.0),
                value(Attribute::Pan, 180.0),
                value(Attribute::Tilt, tilt),
            ],
            ..light_show::Cue::default()
        }
    };
    let ids = || (1_u32..).zip(tilts);
    let lists = Lists::from([(list, ids().map(|(n, tilt)| (show::CueId(n.into()), cue(*tilt))).collect())]);
    let clip = |n: u32| {
        Clip::new(
            ClipId(n),
            LaneId(1),
            f64::from(n - 1) * 2.0,
            2.0,
            ClipContent::Cue {
                list,
                cue: show::CueId(n.into()),
            },
        )
    };
    let lighting = LightingItem {
        lanes: vec![Lane::new(LaneId(1), "Aims")],
        clips: ids().map(|(n, _)| (ClipId(n), clip(n))).collect(),
    };
    #[expect(clippy::cast_precision_loss, reason = "a few seconds")]
    let items = [lighting.item(ItemId(1), TrackId(1), 0.0, tilts.len() as f64)];
    let tempo = TempoMap::constant(120.0, TimeSignature::COMMON);
    let playing = PlayingItems {
        stage: stage.clone(),
        lists: &lists,
        items: &items,
        tempo: &tempo,
        rate: SampleRate::constant(48_000),
        hz: HZ,
        hand: None,
    };
    ItemLights::build(&playing).with_safety(rules)
}

/// Where the head is on the wire: its pan and tilt, degrees, and its level.
fn head(frame: &crate::live::Frame) -> (f32, f32, u8) {
    let at = &frame.universe(1).unwrap()[10..15];
    let turned = |coarse: u8, fine: u8, travel: f32| (f32::from(u16::from_be_bytes([coarse, fine])) / 65_535.0 - 0.5) * travel;
    (turned(at[0], at[1], 540.0), turned(at[2], at[3], 270.0), at[4])
}

/// The whole way, on the wire: asked into the audience it stops at the edge
/// (the foot of the front row, atan(3 / 5), and a degree), asked over their
/// heads it goes there dark, and is lit again past them.
#[test]
fn a_head_asked_into_the_audience_stops_at_the_edge_and_passes_them_dark() {
    let (stage, rules) = house(200.0);
    let mut held = aimed(&stage, &[0.0, 45.0, 100.0], &rules);
    let mut free = aimed(&stage, &[0.0, 45.0, 100.0], &SafetyRules::default());
    let mut at = |k: u64| (head(free.evaluate(k)), head(held.evaluate(k)));
    let mut dark = Vec::new();
    for k in 0..120 {
        let (asked, (pan, tilt, level)) = at(k);
        assert_eq!(asked.2, 255, "asked to be lit throughout");
        assert!((pan - 180.0).abs() < 0.01);
        match k {
            20 => assert_eq!((asked.1.round(), tilt.round(), level), (0.0, 0.0, 255)),
            60 => assert!(
                (asked.1 - 45.0).abs() < 0.01 && (tilt - 29.96).abs() < 0.02 && level == 255,
                "at the edge, lit: {tilt} {level}"
            ),
            110 => assert_eq!((asked.1.round(), tilt.round(), level), (100.0, 100.0, 255)),
            _ => {}
        }
        if level == 0 {
            dark.push(k);
        } else {
            assert!(!(30.97..76.86).contains(&tilt), "lit at {tilt} in frame {k}");
        }
    }
    assert!(
        (8..=12).contains(&dark.len()) && dark.iter().all(|k| (80..100).contains(k)),
        "dark on its way over them alone: {dark:?}"
    );
}

/// A crossfade back to the show mixes bytes; a head with limits is where
/// they put it all the same.
#[test]
fn a_crossfade_does_not_take_a_head_through_the_audience_lit() {
    let (stage, rules) = house(200.0);
    let mut lights = aimed(&stage, &[0.0, 100.0, 100.0], &rules);
    lights.evaluate(10);
    lights.take_hand(&mut DeskOverlay::default().showing(ShowAs::Held, 1.0));
    for k in 11..60 {
        assert_eq!(head(lights.evaluate(k)).1.round(), 0.0, "held where it was");
    }
    lights.take_hand(&mut DeskOverlay::default().showing(ShowAs::Seen, 1.0));
    let mut dark = 0;
    for k in 60..110 {
        let (_, tilt, level) = head(lights.evaluate(k));
        dark += u32::from(level == 0);
        assert!(level == 0 || !(30.97..76.86).contains(&tilt), "lit at {tilt} in frame {k}");
    }
    assert!(dark > 5);
    assert_eq!(head(lights.evaluate(110)).1.round(), 100.0);
}

/// With the transport standing still a frame is worked out once; a head on
/// its way asks for the engine clock's until it's there.
#[test]
fn a_head_turns_on_to_its_goal_with_the_transport_stopped() {
    let (stage, rules) = house(100.0);
    let mut lights = aimed(&stage, &[0.0, 100.0], &rules);
    assert_eq!(head(lights.evaluate(10)).1.round(), 0.0);
    assert!(!Evaluate::hand_on(&lights));
    lights.evaluate(60);
    let mut frames = 1;
    while Evaluate::hand_on(&lights) {
        lights.evaluate(60);
        frames += 1;
        assert!(frames < 100, "it gets there");
    }
    assert_eq!(
        (frames, head(lights.evaluate(60)).1.round()),
        (40, 100.0),
        "100 degrees at 100 a second"
    );
}

/// A head with no dimmer, on the wire: one whose shutter rests lifted off 0
/// is closed on its way over the audience; one whose shutter rests at 0 (open
/// there, as a par's) isn't sent over them.
#[test]
fn a_head_with_no_dimmer_closes_its_shutter_or_does_not_cross() {
    let (stage, rules) = house_of(200.0, Attribute::Strobe, &[(4, 255)]);
    let mut shut = aimed(&stage, &[0.0, 100.0], &rules);
    let mut closed = 0;
    for k in 0..80 {
        let (_, tilt, shutter) = head(shut.evaluate(k));
        assert!(shutter == 255 || shutter == 0);
        assert!(shutter == 0 || !(30.97..76.86).contains(&tilt), "open at {tilt} in frame {k}");
        closed += u32::from(shutter == 0);
        assert!(k != 79 || tilt.round() == 100.0, "across: {tilt}");
    }
    assert!((8..=12).contains(&closed), "{closed}");
    let (stage, rules) = house_of(200.0, Attribute::Strobe, &[]);
    let mut open = aimed(&stage, &[0.0, 100.0], &rules);
    for k in 0..80 {
        assert!(head(open.evaluate(k)).1 < 30.97, "frame {k}");
    }
    assert_eq!(open.safety_reading().stopped, 1);
}

/// The safety stage's beam is the one a focus point is aimed with: from any
/// hang, the pan and tilt solved for a point send the beam at it.
#[test]
fn the_beam_kept_out_of_a_zone_is_the_one_a_focus_point_is_aimed_with() {
    let turns = [
        (1.0, 0.0, 0.0, 0.0),
        (0.0, 1.0, 0.0, 0.0),
        (0.7, 0.1, -0.6, 0.3),
        (0.2, -0.9, 0.3, 0.1),
        (0.5, 0.5, 0.5, -0.5),
    ];
    let places = [(0.0, 0.0, 5.0), (-4.0, 2.5, 6.1), (3.0, -7.0, 0.4)];
    let points = [(0.0, -6.0, 1.6), (5.0, 3.0, 0.0), (-2.0, -9.0, 7.5), (0.1, 0.1, 0.0)];
    let vec = |(x, y, z): (f64, f64, f64)| patch::Vec3 { x, y, z };
    for (w, x, y, z) in turns {
        let long = f64::sqrt(w * w + x * x + y * y + z * z);
        let mount = patch::Quat {
            w: w / long,
            x: x / long,
            y: y / long,
            z: z / long,
        };
        for (place, point) in places
            .iter()
            .flat_map(|place| points.iter().map(move |point| (vec(*place), vec(*point))))
        {
            let beam = light_safety_engine::movement::beam(mount, light_patch::pan_tilt_deg_to_point(place, mount, point));
            let to = vec((point.x - place.x, point.y - place.y, point.z - place.z));
            let far = f64::sqrt(to.x * to.x + to.y * to.y + to.z * to.z);
            let along = (to.x * beam.x + to.y * beam.y + to.z * beam.z) / far;
            assert!(along > 1.0 - 1e-9, "hung at {place:?} as {mount:?}, aimed at {point:?}: {along}");
        }
    }
}

/// A song's lights on one track, the next song's on another: the heads go on
/// from where the first song had them.
#[test]
fn the_next_songs_lights_on_another_track_go_on_from_where_the_heads_are() {
    let (stage, rules) = house(200.0);
    let wire = crate::live_items::Wire::default();
    let mut first = aimed(&stage, &[0.0], &rules).with_wire(wire.clone());
    assert_eq!(head(first.evaluate(1)).1.round(), 0.0);
    let mut next = starting(&stage, &[100.0], &rules).with_wire(wire.clone());
    // Its track's player plays nothing now.
    let mut silent = ItemLights::silent(stage.clone(), SampleRate::constant(48_000), HZ);
    silent.carry_from(&mut first);
    drop(first);
    let (_, tilt, level) = head(next.evaluate(0));
    assert!((tilt - 5.0).abs() < 0.1 && level == 255, "one frame's turn on, lit: {tilt} {level}");
    // The player gone altogether: the same.
    drop(next);
    let (_, tilt, _) = head(starting(&stage, &[0.0], &rules).with_wire(wire.clone()).evaluate(0));
    assert!(tilt.abs() < 0.1, "back: {tilt}");
    // Nothing left: nobody knows.
    drop(wire);
    assert_eq!(head(starting(&stage, &[0.0], &rules).evaluate(0)).2, 0);
}

/// A par strobing by an effect, its shutter's speed said by its type or not,
/// in a venue that allows 3 flashes a second: the bytes it's sent.
#[test]
fn a_ceiling_slows_a_shutter_in_the_bytes_or_strobes_the_dimmer() {
    use light_show::recipe::RecipeApply;
    let map = ChannelMap::new(2, vec![(0, Attribute::Dimmer), (1, Attribute::Strobe)]);
    let (_, mut par) = patched(1, 1, map);
    let mut sent = |hz: Option<(f32, f32)>| -> Vec<[u8; 2]> {
        par.profile.strobes = vec![fixture::StrobeRange {
            from: 4,
            to: 255,
            hz,
            falling: false,
        }];
        let table = PatchTable::from_entries([(1, par.clone())]);
        let mut stage = Stage {
            defaults: table.defaults(),
            table,
            ..Stage::default()
        };
        let values = vec![(Attribute::Dimmer, 1.0), (Attribute::Strobe, 0.9)];
        let strobe = light_show::Recipe {
            target: patch::Selection::Chans(vec![1]),
            steps: vec![light_show::Step::new(vec![RecipeApply::Raw(values)])],
            ..light_show::Recipe::default()
        };
        stage.profile.effects.insert("flash".into(), strobe);
        let items = playing(1, ClipContent::effect("flash", None));
        let tempo = TempoMap::constant(120.0, TimeSignature::COMMON);
        let rules = SafetyRules {
            venue_ceiling_hz: BROADCAST_MAX_HZ,
            ..SafetyRules::default()
        };
        let mut lights = ItemLights::build(&PlayingItems {
            stage: Arc::new(stage),
            lists: &Lists::default(),
            items: &items,
            tempo: &tempo,
            rate: SampleRate::constant(48_000),
            hz: HZ,
            hand: None,
        })
        .with_safety(&rules);
        (0..u64::from(HZ) * 4)
            .map(|k| lights.evaluate(k).universe(1).unwrap()[..2].try_into().unwrap())
            .collect()
    };
    let known = sent(Some((1.0, 20.0)));
    let settled = usize::try_from(HZ).unwrap() * 2;
    assert!(known[settled..].iter().all(|bytes| *bytes == [255, 30]), "30 is 2.97 Hz, 31 over 3");
    let unknown = sent(None);
    assert!(unknown.iter().all(|[_, shutter]| *shutter == 0), "open");
    let lit = |bytes: &[u8; 2]| bytes[0] == 255;
    let rises = unknown[settled..].windows(2).filter(|w| !lit(&w[0]) && lit(&w[1])).count();
    assert!((5..=6).contains(&rises), "3 a second: {rises} in 2 s");
}

/// Back to the show over two seconds, and the playhead sent back to the start
/// in the middle of it: it ends all the same.
#[test]
fn a_crossfade_back_to_the_show_ends_after_a_jump_back() {
    let items = playing(1, white());
    let show = bytes(&mut lights(&items, &SafetyRules::default()), 100);
    let mut lights = lights(&items, &SafetyRules::default());
    // Held where nothing plays.
    lights.take_hand(&mut DeskOverlay::default().showing(ShowAs::Held, 0.0));
    let dark = bytes(&mut lights, 100_000);
    assert_ne!(dark, show);
    assert_eq!(bytes(&mut lights, 99), dark);
    lights.take_hand(&mut DeskOverlay::default().showing(ShowAs::Seen, 2.0));
    for k in 100..120 {
        assert_ne!(bytes(&mut lights, k), show, "still on its way");
    }
    for k in 10..75 {
        let _ = bytes(&mut lights, k);
    }
    assert_eq!(bytes(&mut lights, 75), show);
}

/// On the wire too: a protected light holds its level through a panic.
#[test]
fn a_protected_light_is_lit_through_a_panic() {
    let level = ClipContent::Preset {
        kind: PresetKind::Intensity,
        name: "Full".into(),
        palettes: lighting_item::Palettes {
            level: Some(1.0),
            ..Default::default()
        },
    };
    let items = playing(2, level);
    let mut rules = panicking();
    let dark = bytes(&mut lights(&items, &rules), 10);
    assert_eq!(dark, [0; 7]);
    rules.protected.push(light_safety::Protected {
        target: patch::Selection::Chans(vec![2]),
        max_level: 1.0,
        min_level: 0.5,
        survives_blackout: true,
    });
    let kept = bytes(&mut lights(&items, &rules), 10);
    assert!(kept[3..].iter().any(|level| *level >= 127), "{kept:?}");
}
