//! What the show engine costs, by fixture count: cooking (control side,
//! per DMX frame) and playing (real-time side, per block and per DMX frame
//! that changes). Prints a table for `PERF.md`; the bounds only catch a
//! gross regression.
//!
//! The rig: `n` RGBW pars (Uking Par, 8 channels, so every frame solves
//! each par's colour onto its four emitters), 64 to a universe. The show:
//! a cue a beat for 10 s, each a different colour and level on every par,
//! with a quarter-second fade, so every frame changes every par.

use std::time::Instant;

use dmx::Dmx;
use dmx_encode::{PatchTable, VenueFixture};
use fixture::{Attribute, ColorChannel};
use light_show::{Cue, CueList, CueValue};
use processor::{Format, Rig};
use show::{Bars, CueListId, Position};
use show_cook::Stage;
use show_engine::{ShowControl, ShowEngine};
use show_player::PlayerCommand;
use tempo_map::{TempoMap, TimeSignature};
use time::{Block, SampleRate, Samples};
use transport::{Timeline, TimelineEvent};

const RATE: SampleRate = SampleRate::constant(48_000);
const SECONDS: f64 = 10.0;

fn rig(n: u32) -> Stage {
    let data = lighting_data::root().join("data");
    let mut library = light_fixture::Library::load_dir(data.join("fixtures"));
    library.load_aliases(data.join("gdtf/aliases.json"));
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
    let table = PatchTable::from_venue(&records, &library);
    assert_eq!(table.len(), n as usize);
    Stage {
        defaults: table.defaults(),
        table,
        ..Stage::default()
    }
}

fn show(n: u32) -> show::CueList {
    let beats = (SECONDS * 2.0) as u32; // 120 bpm
    let cues = (0..beats)
        .map(|beat| Cue {
            name: format!("{beat}"),
            fade_secs: 0.25,
            values: (1..=n)
                .flat_map(|chan| {
                    let shade = ((beat * 7 + chan * 3) % 11) as f32 / 10.0;
                    [
                        (Attribute::Dimmer, 1.0 - shade / 2.0),
                        (Attribute::ColorAdd { channel: ColorChannel::Red }, shade),
                        (Attribute::ColorAdd { channel: ColorChannel::Green }, 1.0 - shade),
                        (Attribute::ColorAdd { channel: ColorChannel::Blue }, 0.5),
                    ]
                    .map(|(attr, value)| CueValue { chan, attr, value })
                })
                .collect(),
            at: Some(Position::Absolute(Bars::new(1 + beat / 4, f64::from(1 + beat % 4)))),
            ..Cue::default()
        })
        .collect();
    let list = CueList {
        name: "chase".into(),
        cues,
        ..CueList::default()
    };
    light_show::contract::list_to_contract(&list, CueListId(1), 1)
}

struct Cost {
    cook_per_frame_us: f64,
    block_ns: f64,
    changing_frame_ns: f64,
    events_per_frame: f64,
}

fn measure(stage: Stage, list: show::CueList, tempo: &TempoMap, hz: u32) -> Cost {
    let (controller, mut processor) = ShowEngine::new();
    let mut control = ShowControl::new(controller, RATE, SECONDS);
    control.follow(stage, &[list], tempo, &[]).unwrap();
    control.command(PlayerCommand::SetRate { hz }).unwrap();
    let cooking = Instant::now();
    control.command(PlayerCommand::Load { list: CueListId(1) }).unwrap();
    assert!(control.wait_cooked(std::time::Duration::from_secs(60)), "cooked");
    let frames = show_cook::list::frames_for(SECONDS, RATE, hz);
    let cook_per_frame_us = cooking.elapsed().as_secs_f64() * 1e6 / frames as f64;

    let mut rig = Rig::new(
        &processor,
        &Format {
            max_frames: 256,
            channels: 1,
            events: 8_192,
        },
    );
    let blocks = (SECONDS * 48_000.0 / 256.0) as i64;
    let (mut block, mut events, mut changing, mut changing_ns) = (Block::new(0, 256, RATE), 0_usize, 0_usize, 0_f64);
    let started = Instant::now();
    for n in 0..blocks {
        rig.clear_inputs(256);
        rig.input::<Timeline>(0).unwrap().push(TimelineEvent {
            offset: 0,
            position: Samples(n * 256),
            playing: true,
            bpm: 120.0,
            metronome: false,
        });
        let one = Instant::now();
        rig.run(&mut processor, &block);
        let took = one.elapsed().as_nanos() as f64;
        let sent = rig.output::<Dmx>(0).unwrap().len();
        if sent > 0 {
            changing += 1;
            changing_ns += took;
        }
        events += sent;
        block = block.next();
    }
    let block_ns = started.elapsed().as_nanos() as f64 / blocks as f64;
    Cost {
        cook_per_frame_us,
        block_ns,
        changing_frame_ns: changing_ns / changing.max(1) as f64,
        events_per_frame: events as f64 / changing.max(1) as f64,
    }
}

#[test]
fn what_the_show_engine_costs_by_fixture_count() {
    let tempo = TempoMap::constant(120.0, TimeSignature::COMMON);
    println!("| fixtures | universes | cook, per DMX frame | play, per 256-frame block | play, a block with a frame that changes | events in it |");
    println!("|---|---|---|---|---|---|");
    for n in [8_u32, 32, 128, 512] {
        let cost = measure(rig(n), show(n), &tempo, 40);
        println!(
            "| {n} | {} | {:.0} µs | {:.0} ns | {:.1} µs | {:.0} |",
            n.div_ceil(64),
            cost.cook_per_frame_us,
            cost.block_ns,
            cost.changing_frame_ns / 1e3,
            cost.events_per_frame
        );
        assert!(cost.changing_frame_ns < 2_000_000.0, "{n} fixtures: {:.0} ns a changing block", cost.changing_frame_ns);
    }
}
