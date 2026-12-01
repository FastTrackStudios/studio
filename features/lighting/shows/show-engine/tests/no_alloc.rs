//! `process` never allocates or frees, counted on the thread that runs it,
//! while another thread sends the player commands and edits the show as
//! fast as it can (each one cooked and published): lists loaded and
//! released, the Song master moved, the DMX rate changed, cues edited.
//! The playhead loops round every second and stops now and then. Also the
//! cost of a block, measured.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Instant,
};

use dmx::Dmx;
use dmx_encode::{PatchTable, VenueFixture};
use fixture::{Attribute, ColorChannel};
use light_show::{Cue, CueList, CueValue};
use processor::{Format, Rig};
use show::{Bars, Class, CueListId, Position};
use show_cook::Stage;
use show_engine::{ShowControl, ShowEngine};
use show_player::PlayerCommand;
use tempo_map::{TempoMap, TimeSignature};
use time::{Block, SampleRate, Samples};
use transport::{Timeline, TimelineEvent};

architect::rt::count_allocations!();

const RATE: SampleRate = SampleRate::constant(48_000);

/// Eight pars, two to a universe-quarter, patched across two universes.
fn pars() -> Stage {
    let data = lighting_data::root().join("data");
    let mut library = light_fixture::Library::load_dir(data.join("fixtures"));
    library.load_aliases(data.join("gdtf/aliases.json"));
    let records: Vec<VenueFixture> = (1..=8)
        .map(|chan| VenueFixture {
            chan: Some(chan),
            manufacturer: Some("Uking".into()),
            model: Some("Par".into()),
            universe: Some(1 + u16::try_from(chan % 2).unwrap()),
            address: Some(1 + 8 * u16::try_from(chan).unwrap()),
            ..VenueFixture::default()
        })
        .collect();
    let table = PatchTable::from_venue(&records, &library);
    Stage {
        defaults: table.defaults(),
        table,
        ..Stage::default()
    }
}

/// A list of `n` cues a bar apart, each lighting the pars a little differently.
fn list(id: u64, n: u32, shade: f32) -> show::CueList {
    let cues = (0..n)
        .map(|i| Cue {
            name: format!("{i}"),
            fade_secs: 0.25,
            values: (1..=8)
                .flat_map(|chan| {
                    let level = ((i as f32 * 0.37 + chan as f32 * 0.11 + shade) % 1.0).abs();
                    [
                        CueValue {
                            chan,
                            attr: Attribute::Dimmer,
                            value: level,
                        },
                        CueValue {
                            chan,
                            attr: Attribute::ColorAdd { channel: ColorChannel::Blue },
                            value: 1.0 - level,
                        },
                    ]
                })
                .collect(),
            at: Some(Position::Absolute(Bars::bar(1 + i))),
            ..Cue::default()
        })
        .collect();
    let list = CueList {
        name: format!("list {id}"),
        cues,
        ..CueList::default()
    };
    light_show::contract::list_to_contract(&list, CueListId(id), 1)
}

#[test]
fn processing_allocates_nothing_while_the_show_is_commanded_and_edited() {
    let (controller, mut processor) = ShowEngine::new();
    let format = Format {
        max_frames: 256,
        channels: 1,
        events: 256,
    };
    let mut rig = Rig::new(&processor, &format);
    let tempo = TempoMap::constant(120.0, TimeSignature::COMMON);
    let mut control = ShowControl::new(controller, RATE, 4.0);
    control.follow(pars(), &[list(1, 4, 0.0), list(2, 4, 0.5)], &tempo, &[]).unwrap();
    control.command(PlayerCommand::Load { list: CueListId(1) }).unwrap();
    assert!(control.wait_cooked(std::time::Duration::from_secs(60)), "cooked");
    let done = Arc::new(AtomicBool::new(false));
    let desk = {
        let done = done.clone();
        thread::spawn(move || {
            let mut n = 0_u32;
            while !done.load(Ordering::Relaxed) {
                let command = match n % 6 {
                    0 => PlayerCommand::Load { list: CueListId(1 + u64::from(n % 2)) },
                    1 => PlayerCommand::SetMaster {
                        class: Class::Song,
                        level: (n % 10) as f32 / 10.0,
                    },
                    2 => PlayerCommand::SetRate { hz: [40, 44, 30][(n % 3) as usize] },
                    3 => PlayerCommand::Release,
                    _ => PlayerCommand::Load { list: CueListId(1) },
                };
                control.command(command).unwrap();
                if n % 5 == 0 {
                    let shade = (n % 17) as f32 / 17.0;
                    control.follow(pars(), &[list(1, 4, shade), list(2, 4, 1.0 - shade)], &tempo, &[]).unwrap();
                }
                n += 1;
            }
            n
        })
    };
    let sent = architect::rt::assert_no_alloc(|| {
        let mut block = Block::new(0, 256, RATE);
        let mut sent = 0_usize;
        for n in 0..20_000_i64 {
            rig.clear_inputs(256);
            if let Some(input) = rig.input::<Timeline>(0) {
                input.push(TimelineEvent {
                    offset: 0,
                    position: Samples((n * 256) % 96_000),
                    playing: n % 1_000 < 900,
                    bpm: 120.0,
                    metronome: false,
                });
            }
            rig.run(&mut processor, &block);
            sent += rig.output::<Dmx>(0).map_or(0, |out| out.len());
            block = block.next();
        }
        sent
    });
    done.store(true, Ordering::Relaxed);
    let commands = desk.join().expect("the desk finished");
    assert!(commands > 0 && sent > 0, "it sent {sent} DMX events while {commands} commands were cooked and published");
}

/// What a block costs on the real-time thread with Bye Bye Bye at Norco
/// playing: 69 fixtures on two universes, a frame every 1,200 samples.
/// Prints the number; the bound only catches a gross regression.
#[test]
fn a_block_of_the_real_show_costs_a_few_microseconds() {
    let data = lighting_data::root().join("data");
    let mut library = light_fixture::Library::load_dir(data.join("fixtures"));
    library.load_aliases(data.join("gdtf/aliases.json"));
    let stage = Stage::from_venue(&data.join("venues/norco"), &data.join("profiles/ignition.ig-profile"), &library).unwrap();
    let text = std::fs::read_to_string(data.join("songs/bye-bye-bye.json")).unwrap();
    let mut song: CueList = serde_json::from_str(&text).unwrap();
    // Every cue a bar after the one before, from bar 1.
    for (i, cue) in song.cues.iter_mut().enumerate() {
        cue.at = Some(Position::Absolute(Bars::bar(1 + u32::try_from(i).unwrap())));
    }
    let contract = light_show::contract::list_to_contract(&song, CueListId(1), 1);
    let (controller, mut processor) = ShowEngine::new();
    let mut control = ShowControl::new(controller, RATE, 30.0);
    let tempo = TempoMap::constant(173.0, TimeSignature::COMMON);
    let cooking = Instant::now();
    control.follow(stage, &[contract], &tempo, &[]).unwrap();
    control.command(PlayerCommand::Load { list: CueListId(1) }).unwrap();
    assert!(control.wait_cooked(std::time::Duration::from_secs(60)), "cooked");
    let cooked = cooking.elapsed();
    let format = Format {
        max_frames: 256,
        channels: 1,
        events: 4_096,
    };
    let mut rig = Rig::new(&processor, &format);
    let mut block = Block::new(0, 256, RATE);
    let blocks = 5_000_i64; // 26.7 s
    let started = Instant::now();
    let mut sent = 0;
    for n in 0..blocks {
        rig.clear_inputs(256);
        if let Some(input) = rig.input::<Timeline>(0) {
            input.push(TimelineEvent {
                offset: 0,
                position: Samples(n * 256),
                playing: true,
                bpm: 173.0,
                metronome: false,
            });
        }
        rig.run(&mut processor, &block);
        sent += rig.output::<Dmx>(0).map_or(0, |out| out.len());
        block = block.next();
    }
    let per_block = started.elapsed().as_nanos() as f64 / blocks as f64;
    let frames = show_cook::list::frames_for(30.0, RATE, 40);
    println!(
        "Bye Bye Bye at Norco: cooked 30 s ({frames} frames) in {:.0} ms ({:.0} µs a frame); played {blocks} blocks of 256: {per_block:.0} ns a block, {sent} events",
        cooked.as_secs_f64() * 1e3,
        cooked.as_secs_f64() * 1e6 / frames as f64
    );
    assert!(sent > 1_000, "the show played ({sent} events)");
    assert!(per_block < 50_000.0, "{per_block:.0} ns a block");
}
