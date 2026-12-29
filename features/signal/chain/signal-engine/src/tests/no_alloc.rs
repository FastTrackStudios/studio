//! `process` never allocates or frees, counted on the thread that runs it,
//! while another thread changes the chain's parameters, installs new
//! chains, swaps single blocks and places a piece's hits through its
//! controller.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use audio::Audio;
use midi::{Midi, MidiEvent};
use processor::{Format, Rig};
use signal_dsp::block::{BuildContext, ParamChange};
use signal_dsp::engine::Command;
use signal_dsp::graph::{self, BuildOptions};
use signal_dsp::host::NoHost;
use signal_dsp::kit::{KitPieces, drum_kit};
use signal_dsp::session::{HitBus, Session};
use signal_dsp::{BlockFactory, BuiltinFactory, Controller, Graph, rigs};
use time::{Block, SampleRate};

use super::blocks;

// The counting allocator is installed once for the crate's tests, in `src/tests.rs`.
const SR: u32 = 48_000;
const FRAMES: u32 = 256;

fn chain() -> Graph {
    let factories: [&dyn BlockFactory; 1] = [&BuiltinFactory];
    let options = BuildOptions {
        sample_rate: SR as f32,
        max_block: FRAMES as usize,
        port: None,
        factories: &factories,
        host: &NoHost,
    };
    graph::build(&rigs::dsp_chain(), &options).0
}

#[test]
fn processing_allocates_nothing_while_the_chain_is_changed() {
    let (mut controller, mut processor) = crate::new(FRAMES);
    processor.install(chain());
    let mut rig = Rig::new(
        &processor,
        &Format {
            max_frames: FRAMES,
            channels: 2,
            events: 16,
        },
    );
    // Built here, on the control side, before anything is counted.
    let chains: Vec<Graph> = (0..4).map(|_| chain()).collect();
    let done = Arc::new(AtomicBool::new(false));
    let changer = {
        let done = done.clone();
        thread::spawn(move || {
            let (mut sent, mut chains) = (0_u32, chains.into_iter());
            // A few thousand changes: each one redesigns a block on the
            // real-time side, so an unbounded stream only slows the test.
            while !done.load(Ordering::Relaxed) && sent < 2_000 {
                let value = (sent % 12) as f32 - 6.0;
                let change = Command::Param {
                    lane: 0,
                    block: 0,
                    param: 2,
                    change: ParamChange::Set(value),
                };
                if controller.send(change).is_ok() {
                    sent += 1;
                }
                if sent % 400 == 200
                    && let Some(graph) = chains.next()
                {
                    let _ = controller.install(graph);
                }
                controller.collect();
                thread::yield_now();
            }
            controller.collect();
            sent
        })
    };
    let peak = architect::rt::assert_no_alloc(|| {
        let mut block = Block::new(0, FRAMES, SampleRate::constant(SR));
        let mut peak = 0.0_f32;
        for n in 0..4_000_u32 {
            rig.clear_inputs(FRAMES);
            if let Some(audio) = rig.input::<Audio>(0) {
                for (i, s) in audio.channel_mut(0).iter_mut().enumerate() {
                    *s = 0.5 * ((n * FRAMES + i as u32) as f32 * 0.0576).sin();
                }
            }
            if n % 3 == 0
                && let Some(midi) = rig.input::<Midi>(1)
            {
                midi.push(MidiEvent {
                    offset: 40,
                    bytes: [0xB0, 1, (n % 128) as u8],
                    turn: None,
                });
            }
            rig.run(&mut processor, &block);
            peak = rig
                .output::<Audio>(0)
                .map_or(peak, |out| out.channel(0).iter().fold(peak, |peak, s| peak.max(s.abs())));
            block = block.next();
        }
        peak
    });
    done.store(true, Ordering::Relaxed);
    let sent = changer.join().expect("the changer finished");
    assert!(peak > 0.0 && sent > 0, "it played while {sent} changes were sent");
}

/// The control side of [`play_while`]: its waits end when the playing does,
/// so a processor that panics fails its test instead of hanging it.
struct Commands<'a> {
    controller: Controller,
    stopped: &'a AtomicBool,
}

impl Commands<'_> {
    /// Send `command`, waiting for room.
    fn send(&mut self, mut command: Command) {
        while let Err(back) = self.controller.send(command) {
            if self.stopped.load(Ordering::Relaxed) {
                return;
            }
            command = back;
            thread::yield_now();
        }
    }

    /// Wait until everything sent has been taken.
    fn taken(&mut self) {
        while self.controller.queued() > 0 && !self.stopped.load(Ordering::Relaxed) {
            self.controller.collect();
            thread::yield_now();
        }
    }
}

/// Play `graph` on this thread, counted, while `change` sends its commands
/// from another until it returns; `after` is told each block played. The
/// loudest sample out.
fn play_while(graph: Graph, change: impl FnOnce(&mut Commands<'_>) + Send, mut after: impl FnMut(u64)) -> f32 {
    let (controller, mut processor) = crate::new(FRAMES);
    processor.install(graph);
    let mut rig = Rig::new(
        &processor,
        &Format {
            max_frames: FRAMES,
            channels: 2,
            events: 16,
        },
    );
    let (done, stopped) = (AtomicBool::new(false), AtomicBool::new(false));
    let mut commands = Commands {
        controller,
        stopped: &stopped,
    };
    thread::scope(|scope| {
        // Dropped however this side ends, before the scope waits.
        let playing = Over(&stopped);
        let changer = scope.spawn(|| {
            let _over = Over(&done);
            change(&mut commands);
            // Everything sent is taken before the playing stops.
            commands.taken();
            commands.controller.collect();
        });
        let peak = architect::rt::assert_no_alloc(|| {
            let mut block = Block::new(0, FRAMES, SampleRate::constant(SR));
            let (mut peak, mut played) = (0.0_f32, 0);
            while !done.load(Ordering::Relaxed) {
                rig.clear_inputs(FRAMES);
                if let Some(audio) = rig.input::<Audio>(0) {
                    for (n, sample) in (block.start..).zip(audio.channel_mut(0).iter_mut()) {
                        *sample = 0.5 * (n as f32 * 0.0576).sin();
                    }
                }
                rig.run(&mut processor, &block);
                peak = rig
                    .output::<Audio>(0)
                    .map_or(peak, |out| out.channel(0).iter().fold(peak, |peak, s| peak.max(s.abs())));
                played += 1;
                after(played);
                block = block.next();
            }
            peak
        });
        changer.join().expect("the changer finished");
        drop(playing);
        peak
    })
}

/// The playing side failing with commands still queued, and more waiting
/// for room: the test above it fails; it doesn't hang.
#[test]
fn a_playing_side_that_panics_ends_the_test_that_counts_its_allocations() {
    let failed = std::panic::catch_unwind(|| {
        play_while(
            chain(),
            |commands| {
                // Far more than the queue holds.
                for _ in 0..4 * signal_dsp::engine::COMMAND_CAPACITY {
                    commands.send(Command::Param {
                        lane: 0,
                        block: 0,
                        param: 2,
                        change: ParamChange::Set(1.0),
                    });
                }
            },
            |played| assert!(played < 2, "made to fail"),
        )
    });
    assert!(failed.is_err());
}

/// One block replaced under the chain (a plug-in form of it, an amp's
/// capture changed): the new one takes the parameters over and the old one
/// goes back to be freed on the control side.
#[test]
fn swapping_each_block_of_the_chain_while_it_plays_allocates_nothing() {
    let preset = rigs::dsp_chain();
    let context = BuildContext {
        sample_rate: SR as f32,
        max_block: FRAMES as usize,
        host: &NoHost,
    };
    let build = |spec: &signal::Block| {
        Box::new(
            BuiltinFactory
                .build(spec, &context)
                .expect("a block of Signal's own builds")
                .backend,
        )
    };
    let swap = |commands: &mut Commands<'_>| {
        for round in 0..40_u32 {
            for (block, spec) in preset.lanes[0].blocks.iter().enumerate() {
                let change = ParamChange::Set((round % 12) as f32 - 6.0);
                commands.send(Command::Param {
                    lane: 0,
                    block,
                    param: 2,
                    change,
                });
                let backend = build(spec);
                commands.send(Command::SwapBackend { lane: 0, block, backend });
            }
        }
        // A place there is no block at: handed back, not dropped there.
        let backend = build(&preset.lanes[0].blocks[0]);
        commands.send(Command::SwapBackend {
            lane: 9,
            block: 9,
            backend,
        });
    };
    assert!(play_while(chain(), swap, |_| {}) > 0.0, "it played");
}

/// A kit's overheads, their EQ keyed by the snare's hits: the host places
/// the snare's hits again and again while it plays (its markers edited).
#[test]
fn placing_a_pieces_hits_while_it_plays_allocates_nothing() {
    const OVERHEADS: &str = "Drums/Cymbals/OHs";
    const SNARE: &str = "Drums/Snare/Sum/Trig";
    let mut kit = drum_kit(&KitPieces::default());
    let piece = kit
        .lanes
        .iter()
        .position(|lane| lane.name == SNARE)
        .expect("the kit's snare trigger") as u16;
    let overheads = kit
        .lanes
        .iter_mut()
        .find(|lane| lane.name == OVERHEADS)
        .expect("the kit's overheads");
    overheads.blocks.push(
        signal::Block::signal("snare_eq", "dyn_eq")
            .key(SNARE)
            .param("band.1.used", 1.0)
            .param("band.1.freq", 450.0)
            .param("band.1.range", -6.0)
            .param("band.1.source", 2.0),
    );
    let factories: [&dyn BlockFactory; 1] = [&BuiltinFactory];
    let (mut graph, _) = graph::build(
        &kit,
        &BuildOptions {
            sample_rate: SR as f32,
            max_block: FRAMES as usize,
            port: Some(OVERHEADS),
            factories: &factories,
            host: &NoHost,
        },
    );
    graph.join(Arc::new(Session {
        id: signal::SessionId("placed-hits".into()),
        hits: HitBus::new(),
    }));
    let place = |commands: &mut Commands<'_>| {
        for round in 0..400_u64 {
            // A hit every 10 ms from the start of what is played, more or
            // fewer of them each time.
            let hits: Vec<(u64, f32)> = (0..500 + 20 * (round % 50)).map(|k| (k * 480 + round, 0.8)).collect();
            commands.send(Command::PlannedHits {
                piece,
                hits: hits.into_boxed_slice(),
            });
            // A piece this chain doesn't listen to: handed back.
            commands.send(Command::PlannedHits {
                piece: piece + 1,
                hits: Box::new([(0, 1.0)]),
            });
            // Each list is taken before the next is sent.
            commands.taken();
        }
    };
    assert!(play_while(graph, place, |_| {}) > 0.0, "it played");
}

// ── a Signal block's patches ────────────────────────────────────────────

/// Says the control side is to stop, even when the test panics.
struct Over<'a>(&'a AtomicBool);

impl Drop for Over<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// The patches' rig on the audio thread never allocates or frees while the
/// control side switches patch, sets values, bypasses blocks, mutes the
/// input, reads what the tuner hears, and builds a patch again and swaps it
/// in (the one it replaces going back through the ring to be freed there);
/// and a `patch` value lands at a frame inside a block, as automation does.
/// All of it in time with the tracks beside it and not, a look-ahead turned
/// and the graph waiting for it meanwhile.
#[test]
fn the_patches_rig_allocates_nothing_while_patches_are_switched_rebuilt_and_set() {
    const PATCHES: [&str; 3] = ["a/1", "b/1", "c/1"];
    const FRAMES: u32 = 128;
    let two = || blocks::chain(&[("g", "gain"), ("t", "turned"), ("h", "gain")]);
    let patches = signal::Patches {
        patches: PATCHES.iter().map(|id| ((*id).to_owned(), two())).collect(),
        playing: "a/1".into(),
    };
    let (control, mut rig) = crate::patches::build(&patches, blocks::making(), blocks::make()).expect("the rig builds");
    let mut buffers = Rig::new(
        &rig,
        &Format {
            max_frames: FRAMES,
            channels: 2,
            events: 16,
        },
    );
    let done = AtomicBool::new(false);
    let swaps = std::sync::atomic::AtomicU64::new(0);
    let (played, switched) = thread::scope(|scope| {
        let changer = scope.spawn(|| {
            let (mut n, mut switched) = (0_u64, 0_u64);
            while !done.load(Ordering::Relaxed) {
                let id = PATCHES[(n % 3) as usize];
                switched += u64::from(control.play(PATCHES[((n + 1) % 3) as usize]));
                control.set(id, "g", "gain", (n % 10) as f64 / 10.0);
                control.bypass(id, "h", n % 2 == 0);
                control.set(id, "t", "ahead", (n % 200) as f64);
                control.bypass(id, "t", n % 5 == 0);
                control.line_up(n % 11 < 8);
                control.mute_input(n % 7 == 0);
                // Busy (the audio thread hasn't taken the last swaps yet) is retried next time round.
                if control.replace_patch(id, &two()).is_ok() {
                    swaps.fetch_add(1, Ordering::Relaxed);
                }
                let _ = (control.take_peak(), control.heard());
                n += 1;
                thread::yield_now();
            }
            switched
        });
        let over = Over(&done);
        let played = architect::rt::assert_no_alloc(|| {
            let mut block = Block::new(0, FRAMES, SampleRate::constant(SR));
            let mut played = 0_u64;
            // At least 20,000 blocks, and until a hundred patches have been swapped in.
            while played < 20_000 || (swaps.load(Ordering::Relaxed) < 100 && played < 400_000) {
                buffers.clear_inputs(FRAMES);
                if let Some(input) = buffers.input::<Audio>(0) {
                    for channel in input.channels_mut() {
                        channel[..FRAMES as usize].fill(0.5);
                    }
                }
                if played % 250 == 125 {
                    // A `patch` value, landing 17 frames into this block.
                    let place = (played / 250 % 3) as f64;
                    processor::Processor::automate(&mut rig, block.start + 17, 0, place / signal::LAST_PATCH);
                }
                if played % 60 == 0 {
                    processor::Processor::compensate(&mut rig, (played % 256) as u32);
                }
                buffers.run(&mut rig, &block);
                block = block.next();
                played += 1;
            }
            played
        });
        drop(over);
        (played, changer.join().expect("the control side finished"))
    });
    assert!(
        swaps.load(Ordering::Relaxed) >= 100,
        "{} patches swapped in over {played} blocks",
        swaps.load(Ordering::Relaxed)
    );
    assert!(switched > 0, "patches were switched meanwhile");
    assert!(control.blocks() >= played, "the rig counted its blocks");
}
