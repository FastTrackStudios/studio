//! What live evaluation costs, by fixture count, for `PERF.md`: building
//! what plays (the control side, per edit), evaluating a DMX frame (the
//! lighting tick, worst and mean), and a block on the real-time side (the
//! processor placing frames the tick evaluated), at 64 and 256 frames.
//! Prints the table; asserts nothing about time (a loaded machine is
//! slower, not wrong).
//!
//! The rigs: Bye Bye Bye at Norco (69 fixtures, the shipped profile), and
//! `n` RGBW pars (Uking Par, 8 channels, so every frame solves each par's
//! colour onto its four emitters), 64 to a universe, playing a cue a beat
//! with a quarter-second fade, so every frame changes every par.

use super::common;

use std::sync::Arc;
use std::time::Instant;

use crate::ShowControl;
use common::{Desk, RATE, Ticking, bye_bye_bye, norco, resolved};
use dmx_encode::{PatchTable, VenueFixture};
use fixture::{Attribute, ColorChannel};
use light_show::{Cue, CueList, CueValue};
use show::{Bars, CueListId, Position};
use show_cook::Stage;
use show_cook::live::{Lights, Playing};
use show_player::PlayerCommand;
use tempo_map::{TempoMap, TimeSignature};

const HZ: u32 = 40;

fn pars(n: u32) -> Stage {
    let records: Vec<VenueFixture> = (0..n)
        .map(|i| VenueFixture {
            chan: Some(i + 1),
            manufacturer: Some("Uking".into()),
            model: Some("Par".into()),
            universe: Some(1 + u16::try_from(i / 64).unwrap()),
            address: Some(1 + 8 * u16::try_from(i % 64).unwrap()),
            ..VenueFixture::default()
        })
        .collect();
    let table = PatchTable::from_venue(&records, &common::fixtures());
    assert_eq!(table.len(), n as usize);
    Stage {
        defaults: table.defaults(),
        table,
        ..Stage::default()
    }
}

/// A cue a beat for 20 s at 120 bpm, every par a different colour and level.
fn chase(n: u32) -> CueList {
    let cues = (0..40_u32)
        .map(|beat| Cue {
            name: format!("{beat}"),
            fade_secs: 0.25,
            values: (1..=n)
                .flat_map(|chan| {
                    let shade = ((beat * 7 + chan * 3) % 11) as f32 / 10.0;
                    [
                        (Attribute::Dimmer, 1.0 - shade / 2.0),
                        (
                            Attribute::ColorAdd {
                                channel: ColorChannel::Red,
                            },
                            shade,
                        ),
                        (
                            Attribute::ColorAdd {
                                channel: ColorChannel::Green,
                            },
                            1.0 - shade,
                        ),
                        (
                            Attribute::ColorAdd {
                                channel: ColorChannel::Blue,
                            },
                            0.5,
                        ),
                    ]
                    .map(|(attr, value)| CueValue { chan, attr, value })
                })
                .collect(),
            at: Some(Position::Absolute(Bars::new(1 + beat / 4, f64::from(1 + beat % 4)))),
            ..Cue::default()
        })
        .collect();
    CueList {
        name: "chase".into(),
        cues,
        ..CueList::default()
    }
}

struct Cost {
    build_ms: f64,
    mean_us: f64,
    worst_us: f64,
    arena_kib: usize,
    block_64: (f64, f64),
    block_256: (f64, f64),
}

/// Mean and worst of `process` alone, in µs, in blocks of `frames`, the
/// tick stepped between blocks (as its thread would) outside the timing.
fn blocks(stage: &Stage, list: &CueList, tempo: &TempoMap, frames: u32, seconds: f64) -> (f64, f64) {
    let (controller, mut desk) = Desk::with(frames, 8_192, Ticking::AfterEachBlock);
    let mut control = ShowControl::new(controller, RATE);
    let contract = light_show::contract::list_to_contract(list, CueListId(1), 1);
    control.follow(stage.clone(), &[contract], tempo, &[]).unwrap();
    control.command(PlayerCommand::Load { list: CueListId(1) }).unwrap();
    let mut tick = desk.tick.take().expect("a tick");
    let n = (seconds * 48_000.0 / f64::from(frames)) as usize;
    let (mut total, mut worst) = (0.0_f64, 0.0_f64);
    for _ in 0..n {
        let started = Instant::now();
        desk.block();
        let took = started.elapsed().as_secs_f64() * 1e6;
        total += took;
        worst = worst.max(took);
        tick.step();
    }
    assert!(!desk.sent.is_empty(), "the show played");
    (total / n as f64, worst)
}

fn measure(stage: Stage, list: &CueList, tempo: &TempoMap, seconds: f64) -> Cost {
    let stage = Arc::new(stage);
    let started = Instant::now();
    let mut lights = Lights::build(&Playing {
        stage: stage.clone(),
        list: Some(list),
        tempo,
        rate: RATE,
        hz: HZ,
        master: 1.0,
    });
    let build_ms = started.elapsed().as_secs_f64() * 1e3;
    let frames = show_cook::list::frames_for(seconds, RATE, HZ);
    let (mut total, mut worst) = (0.0_f64, 0.0_f64);
    for k in 0..frames {
        let started = Instant::now();
        lights.evaluate(k, 1.0 / HZ as f32);
        let took = started.elapsed().as_secs_f64() * 1e6;
        total += took;
        worst = worst.max(took);
    }
    Cost {
        build_ms,
        mean_us: total / frames as f64,
        worst_us: worst,
        arena_kib: lights.room() / 1024,
        block_64: blocks(&stage, list, tempo, 64, seconds.min(10.0)),
        block_256: blocks(&stage, list, tempo, 256, seconds.min(10.0)),
    }
}

#[test]
fn what_live_evaluation_costs_by_fixture_count() {
    println!("| rig | fixtures | build | evaluate a frame: mean | worst | arena | block of 64: mean, worst | block of 256: mean, worst |");
    println!("|---|---|---|---|---|---|---|---|");
    let tempo = TempoMap::constant(173.0, TimeSignature::COMMON);
    let (list, sections) = bye_bye_bye();
    let song = resolved(&list, &sections, &tempo);
    let mut rows = vec![("Bye Bye Bye at Norco".to_string(), 69, measure(norco(), &song, &tempo, 60.0))];
    let tempo = TempoMap::constant(120.0, TimeSignature::COMMON);
    for n in [8_u32, 69, 128, 512] {
        rows.push((
            String::from("RGBW pars, a cue a beat"),
            n,
            measure(pars(n), &chase(n), &tempo, 20.0),
        ));
    }
    for (rig, n, cost) in rows {
        println!(
            "| {rig} | {n} | {:.0} ms | {:.0} µs | {:.0} µs | {} KiB | {:.1} µs, {:.0} µs | {:.1} µs, {:.0} µs |",
            cost.build_ms,
            cost.mean_us,
            cost.worst_us,
            cost.arena_kib,
            cost.block_64.0,
            cost.block_64.1,
            cost.block_256.0,
            cost.block_256.1
        );
    }
}

/// What the control side does per kind of change on Bye Bye Bye at Norco,
/// and how long it takes: every change to what plays rebuilds the lights
/// whole (`Lights::build`: each cue's landed player, every recipe planned
/// on the rig, the arena sized); a hand command works on the hand's player
/// only. Prints the table; the tick takes the result before its next frame.
#[test]
fn what_each_change_rebuilds_on_norco() {
    let tempo = TempoMap::constant(173.0, TimeSignature::COMMON);
    let (list, sections) = bye_bye_bye();
    let contract = |list: &CueList| light_show::contract::list_to_contract(list, CueListId(1), 1);
    let (controller, mut desk) = Desk::with(256, 8_192, Ticking::AfterEachBlock);
    let mut control = ShowControl::new(controller, RATE);
    control.follow(norco(), &[contract(&list)], &tempo, &sections).unwrap();
    control.command(PlayerCommand::Load { list: CueListId(1) }).unwrap();
    desk.at = common::seconds(60.0);
    desk.play_to(common::seconds(61.0));
    let mut edited = list.clone();
    edited.cues[5].values.push(CueValue {
        chan: 3,
        attr: Attribute::Dimmer,
        value: 1.0,
    });
    let faster = TempoMap::constant(180.0, TimeSignature::COMMON);
    let cue = contract(&list).cues[7].id;
    println!("| change | what's rebuilt | control side |");
    println!("|---|---|---|");
    let mut time = |name: &str, rebuilt: &str, change: &mut dyn FnMut(&mut ShowControl)| {
        let started = Instant::now();
        change(&mut control);
        println!("| {name} | {rebuilt} | {:.0} ms |", started.elapsed().as_secs_f64() * 1e3);
        desk.settle();
        desk.block();
    };
    time("a cue's value", "the lights, whole", &mut |c| {
        c.follow(norco(), &[contract(&edited)], &tempo, &sections).unwrap()
    });
    time("the tempo", "the lights, whole", &mut |c| {
        c.follow(norco(), &[contract(&edited)], &faster, &sections).unwrap()
    });
    time("the Song master", "the lights, whole", &mut |c| {
        c.command(PlayerCommand::SetMaster {
            class: show::Class::Song,
            level: 0.5,
        })
        .unwrap()
    });
    time("the DMX rate", "the lights, whole", &mut |c| {
        c.command(PlayerCommand::SetRate { hz: 44 }).unwrap()
    });
    time("GO by hand (first)", "the hand's player", &mut |c| {
        c.command(PlayerCommand::Go).unwrap()
    });
    time("go to a cue by hand", "the hand's player", &mut |c| {
        c.command(PlayerCommand::GoTo { cue }).unwrap()
    });
    time("release the hand", "nothing (an empty player)", &mut |c| {
        c.command(PlayerCommand::Release).unwrap()
    });
}
