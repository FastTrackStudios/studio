//! The plan's check for lighting: **a cue fires on the frame of its
//! downbeat**. A cue at bar 3 of a 120 bpm project changes the output in
//! exactly the DMX frame whose span holds bar 3's first sample, and not in
//! the one before: at 44 and 30 frames a second, in blocks of 64, 256 and
//! 1,024, with the transport started at the top and part-way in, with a
//! constant tempo and through a tempo change.

use super::common;

use crate::ShowControl;
use common::{Desk, RATE, Ticking, fixtures, state_at};
use dmx_encode::{PatchTable, VenueFixture};
use fixture::{Attribute, ColorChannel};
use light_show::{Cue, CueList, CueValue};
use show::{Bars, CueListId, Position};
use show_cook::Stage;
use show_player::PlayerCommand;
use tempo_map::{BarPosition, TempoMap, TempoPoint, TimeSignature};

/// One par at universe 1, channel 1.
fn one_par() -> Stage {
    let record = VenueFixture {
        chan: Some(1),
        manufacturer: Some("Uking".into()),
        model: Some("Par".into()),
        universe: Some(1),
        address: Some(1),
        ..VenueFixture::default()
    };
    let table = PatchTable::from_venue(&[record], &fixtures());
    Stage {
        defaults: table.defaults(),
        table,
        ..Stage::default()
    }
}

fn cue(name: &str, bar: u32, level: f32) -> Cue {
    Cue {
        name: name.into(),
        fade_secs: 0.0,
        values: vec![
            CueValue {
                chan: 1,
                attr: Attribute::Dimmer,
                value: level,
            },
            CueValue {
                chan: 1,
                attr: Attribute::ColorAdd {
                    channel: ColorChannel::Red,
                },
                value: 1.0,
            },
        ],
        at: Some(Position::Absolute(Bars::bar(bar))),
        ..Cue::default()
    }
}

/// Dark from bar 1; full on bar 3.
fn list() -> show::CueList {
    let list = CueList {
        name: "downbeat".into(),
        cues: vec![cue("dark", 1, 0.0), cue("full", 3, 1.0)],
        ..CueList::default()
    };
    light_show::contract::list_to_contract(&list, CueListId(1), 1)
}

/// The first sample at or after bar 3's downbeat.
fn downbeat(tempo: &TempoMap) -> i64 {
    let at = tempo.seconds_at_bar(BarPosition {
        bar: 3,
        beat: 1,
        fraction: 0.0,
    });
    (at.0 * f64::from(RATE.hz())).ceil() as i64
}

/// The dimmer byte on the wire after everything sent up to timeline sample `at`.
fn dimmer_at(desk: &Desk, at: i64) -> u8 {
    state_at(&desk.sent, at, &[1]).byte(1, 1)
}

fn check(tempo: &TempoMap, hz: u32, block: u32, from: i64, ticking: Ticking) -> (i64, u64, i64) {
    let (controller, mut desk) = Desk::with(block, 64, ticking);
    let mut control = ShowControl::new(controller, RATE);
    control.follow(one_par(), &[list()], tempo, &[]).expect("the show reads");
    control.command(PlayerCommand::SetRate { hz }).expect("a rate");
    control.command(PlayerCommand::Load { list: CueListId(1) }).expect("loads");
    desk.at = from;
    let beat = downbeat(tempo);
    desk.play_to(beat + 48_000);
    let k = (beat as u64 * u64::from(hz)) / u64::from(RATE.hz());
    let start = show_player::frame_start(k, RATE.hz(), hz) as i64;
    assert!(
        start <= beat && beat < show_player::frame_start(k + 1, RATE.hz(), hz) as i64,
        "frame {k} holds sample {beat}"
    );
    let context = format!("{hz} Hz, blocks of {block}, from sample {from}, {ticking:?}: bar 3 at sample {beat}, frame {k} from {start}");
    assert_eq!(dimmer_at(&desk, start - 1), 0, "dark in the frame before; {context}");
    assert_eq!(dimmer_at(&desk, start), 255, "full in the frame that holds the downbeat; {context}");
    let lit: Vec<i64> = desk
        .sent
        .iter()
        .filter(|(_, e)| e.channel == 0 && e.level == 255)
        .map(|(at, _)| *at)
        .collect();
    assert_eq!(lit, [start], "sent once, on the frame's first sample; {context}");
    (beat, k, start)
}

#[test]
fn a_cue_fires_on_the_frame_of_its_downbeat_at_120_bpm() {
    let tempo = TempoMap::constant(120.0, TimeSignature::COMMON);
    for hz in [44, 30] {
        for block in [64, 256, 1_024] {
            for (from, ticking) in [0, 30_011]
                .into_iter()
                .flat_map(|from| [(from, Ticking::Inline), (from, Ticking::AfterEachBlock)])
            {
                let (beat, k, start) = check(&tempo, hz, block, from, ticking);
                assert_eq!(beat, 192_000, "bar 3 at 120 bpm is 4 s in");
                if block == 256 && from == 0 && ticking == Ticking::Inline {
                    println!("120 bpm, {hz} Hz: bar 3 at sample {beat}, DMX frame {k} from sample {start}");
                }
            }
        }
    }
}

#[test]
fn a_cue_fires_on_the_frame_of_its_downbeat_through_a_tempo_change() {
    // 120 bpm for the first second (two beats), then 97: bar 3 is six
    // beats of 97 later, 4.711 s in, between two frames' starts.
    let tempo = TempoMap::from_points(120.0, TimeSignature::COMMON, [TempoPoint::new(1.0, 97.0)]);
    for hz in [44, 30] {
        for block in [64, 256, 1_024] {
            for (from, ticking) in [0, 30_011]
                .into_iter()
                .flat_map(|from| [(from, Ticking::Inline), (from, Ticking::AfterEachBlock)])
            {
                let (beat, k, start) = check(&tempo, hz, block, from, ticking);
                assert!((226_140..226_150).contains(&beat), "bar 3 moved with the tempo: {beat}");
                if block == 256 && from == 0 && ticking == Ticking::Inline {
                    println!("120 then 97 bpm, {hz} Hz: bar 3 at sample {beat}, DMX frame {k} from sample {start}");
                }
            }
        }
    }
}

/// Four universes, each one fixture whose 512 channels are all its dimmer.
fn four_full_universes() -> Stage {
    use dmx_encode::{FixtureProfile, Patched};
    let map = fixture::ChannelMap::new(512, (0..512).map(|offset| (offset, Attribute::Dimmer)).collect());
    let table = PatchTable::from_entries((1..=4_u16).map(|universe| {
        (
            u32::from(universe),
            Patched {
                address: patch::DmxAddress {
                    universe,
                    start_channel: 1,
                },
                mirrors: Vec::new(),
                map: map.clone(),
                profile: FixtureProfile::from_channel_map(map.clone()),
                cell: None,
            },
        )
    }));
    Stage {
        defaults: table.defaults(),
        table,
        ..Stage::default()
    }
}

/// A cue touching every channel of four universes (2,048 channels) lands
/// whole in the frame of its downbeat, through a graph whose ports are
/// sized for 64 events a block (the engine's): a DMX port holds a whole
/// frame of every universe (`dmx::EVENTS_PER_BLOCK`), so nothing is late.
#[test]
fn a_cue_touching_every_channel_of_four_universes_lands_whole_on_its_downbeat() {
    let tempo = TempoMap::constant(120.0, TimeSignature::COMMON);
    let full = |name: &str, bar, level| Cue {
        name: name.into(),
        values: (1..=4)
            .map(|chan| CueValue {
                chan,
                attr: Attribute::Dimmer,
                value: level,
            })
            .collect(),
        at: Some(Position::Absolute(Bars::bar(bar))),
        ..Cue::default()
    };
    let list = light_show::contract::list_to_contract(
        &CueList {
            cues: vec![full("dark", 1, 0.0), full("all", 3, 1.0)],
            ..CueList::default()
        },
        CueListId(1),
        1,
    );
    for (block, ticking) in [64, 256, 1_024]
        .into_iter()
        .flat_map(|b| [(b, Ticking::Inline), (b, Ticking::AfterEachBlock)])
    {
        let (controller, mut desk) = Desk::with(block, 64, ticking);
        let mut control = ShowControl::new(controller, RATE);
        control
            .follow(four_full_universes(), std::slice::from_ref(&list), &tempo, &[])
            .unwrap();
        control.command(PlayerCommand::Load { list: CueListId(1) }).unwrap();
        desk.play_to(192_000 + 48_000);
        // At 40 Hz bar 3 (sample 192,000) starts frame 160 exactly.
        let start = show_player::frame_start(160, RATE.hz(), 40) as i64;
        assert_eq!(start, 192_000);
        let lit: Vec<i64> = desk.sent.iter().filter(|(_, e)| e.level == 255).map(|(at, _)| *at).collect();
        assert_eq!(
            lit.len(),
            4 * 512,
            "blocks of {block}, {ticking:?}: every channel of four universes"
        );
        assert!(
            lit.iter().all(|at| *at == start),
            "blocks of {block}: all on the downbeat's frame, sample {start}"
        );
        let state = state_at(&desk.sent, start, &[1, 2, 3, 4]);
        assert!((1..=4).all(|u| state.universe(u).unwrap().iter().all(|l| *l == 255)));
        assert_eq!(control.controller().late(), 0, "blocks of {block}: nothing late");
    }
}
