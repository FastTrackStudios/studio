//! A hosted plug-in's `process` never allocates, locks or waits, counted on
//! the thread that runs it, while other threads drive the host's control side
//! and the plug-in itself, on the plug-ins built in this workspace:
//!
//! - an instrument (`test-plugins`' Synth): notes on and off at frames of the
//!   block, the transport's timeline moving, playing and stopping, tempo
//!   changing, values sent for a frame of the block;
//! - an effect (Gain Delay): a slot's automation landing on a frame
//!   (`Processor::automate`), the graph granting a latency (`compensate`),
//!   values sent, and the plug-in's own gestures at its editor coming out as
//!   changes for the control side to read;
//! - an effect that restarts for a new latency (Latency): the host makes a
//!   new instance, swaps it in under the running processor, the one it
//!   replaces going back to the main thread to be deactivated there.
//!
//! The values and the restarts are asked for as fast as the control side can;
//! threads spinning on every core but one load the machine, so the threads are
//! preempted anywhere. (`host.rs` holds the sound exact; its two tests of the
//! allocator are the plain values-while-processing case.)

use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    thread,
};

use ::audio::Audio;
use clap_host::{ClapHost, HostedProcessor, Setup};
use midi::{Midi, MidiEvent};
use parameters::{Normalized, ParameterId};
use plugin_host::{Format, InstanceAction, InstanceId, PluginHost, PluginId};
use processor::{Format as Buffers, Processor, Rig};
use time::{Block, SampleRate, Samples};
use transport::{Timeline, TimelineEvent};

const RATE: u32 = 48_000;
const BLOCK: u32 = 256;
const FORMAT: Buffers = Buffers {
    max_frames: BLOCK,
    channels: 2,
    events: 64,
};

fn host(folder: PathBuf, editors: bool) -> ClapHost {
    ClapHost::new(Setup {
        folders: vec![folder],
        helper: Some(PathBuf::from(env!("CARGO_BIN_EXE_clap-scan"))),
        editors: clap_host::main_thread::Editors {
            floating: editors,
            windows: None,
            main_loop: None,
        },
        actions: None,
        offline: false,
    })
}

/// An instance of `plugin`, active and processing, and its sound.
fn running(host: &ClapHost, plugin: &str) -> (InstanceId, HostedProcessor) {
    let instance = host.instantiate(PluginId::new(Format::Clap, plugin)).unwrap();
    host.execute(InstanceAction::Activate {
        instance,
        rate: RATE,
        max_frames: BLOCK,
    })
    .unwrap();
    host.execute(InstanceAction::StartProcessing { instance }).unwrap();
    (instance, host.sound(instance).unwrap())
}

/// Says the other threads are to stop, even when the test panics.
struct Over<'a>(&'a AtomicBool);

impl Drop for Over<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Threads spinning on every core but one, so the audio thread and the
/// control side are preempted at any point.
fn busy<'scope>(scope: &'scope thread::Scope<'scope, '_>, stop: &'scope AtomicBool) {
    for _ in 0..thread::available_parallelism().map_or(2, |n| n.get().saturating_sub(1)).max(2) {
        scope.spawn(move || {
            let mut x = 0_u64;
            while !stop.load(Ordering::Relaxed) {
                x = std::hint::black_box(x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1));
            }
        });
    }
}

/// The timeline for block `n`: playing for three blocks in four hundred, its
/// tempo moving, the metronome now and then.
fn timeline(n: u64) -> TimelineEvent {
    TimelineEvent {
        offset: (n % 7) as u32 * 20,
        position: Samples((n * u64::from(BLOCK)) as i64),
        playing: n % 400 < 300,
        bpm: 90.0 + (n % 7) as f64 * 10.0,
        quarters_past: 0.0,
        metronome: n.is_multiple_of(50),
        rate: 1.0,
        fraction: 0.0,
        looping: Default::default(),
        meter: Default::default(),
    }
}

/// At least `blocks` blocks, and on until `until()` (or `at_most` blocks).
fn blocks_until(blocks: u64, at_most: u64, until: impl Fn() -> bool, mut each: impl FnMut(u64)) -> u64 {
    let mut n = 1;
    while n < blocks || (!until() && n < at_most) {
        each(n);
        n += 1;
    }
    n
}

#[test]
fn an_instrument_allocates_nothing_through_notes_a_moving_transport_and_values() {
    let host = host(test_plugins::bundles().good.clone(), false);
    let (instance, mut sound) = running(&host, test_plugins::SYNTH);
    let mut rig = Rig::new(&sound, &FORMAT);
    let (stop, sent) = (AtomicBool::new(false), AtomicU64::new(0));
    let blocks = thread::scope(|scope| {
        busy(scope, &stop);
        scope.spawn(|| {
            let mut n = 0_u64;
            while !stop.load(Ordering::Relaxed) {
                // Level, and the octave (stepped): a value for a frame of a block.
                let value = Normalized::new((n % 100) as f64 / 100.0);
                host.set_value_at(instance, ParameterId::Number((n % 2) as u32), value, n * 37)
                    .unwrap();
                n += 1;
                sent.store(n, Ordering::Relaxed);
            }
        });
        let _over = Over(&stop);
        // Warm: the first block starts the plug-in processing.
        rig.clear_inputs(BLOCK);
        rig.run(&mut sound, &Block::new(0, BLOCK, SampleRate::constant(RATE)));
        architect::rt::assert_no_alloc(|| {
            blocks_until(
                2_000,
                200_000,
                || sent.load(Ordering::Relaxed) >= 10_000,
                |n| {
                    rig.clear_inputs(BLOCK);
                    let notes = rig.input::<Midi>(0).unwrap();
                    // A note on in every eighth block, off five later; a chord now and then.
                    if n % 8 == 0 {
                        notes.push(MidiEvent::note_on(17, 0, 48 + (n / 8 % 24) as u8, 100));
                        if n % 64 == 0 {
                            notes.push(MidiEvent::note_on(30, 0, 60, 90));
                            notes.push(MidiEvent::note_on(30, 0, 64, 90));
                        }
                    }
                    if n % 8 == 5 {
                        notes.push(MidiEvent::note_off(200, 0, 48 + ((n - 5) / 8 % 24) as u8));
                    }
                    rig.input::<Timeline>(1).unwrap().push(timeline(n));
                    rig.run(&mut sound, &Block::new(n * u64::from(BLOCK), BLOCK, SampleRate::constant(RATE)));
                },
            )
        })
    });
    assert!(
        sent.load(Ordering::Relaxed) >= 10_000,
        "values were sent meanwhile: {} in {blocks} blocks",
        sent.load(Ordering::Relaxed)
    );
}

#[test]
fn an_effect_allocates_nothing_through_automation_a_granted_latency_and_its_own_gestures() {
    let host = host(test_plugins::bundles().good.clone(), true);
    let (instance, mut sound) = running(&host, test_plugins::GAIN_DELAY);
    let mut rig = Rig::new(&sound, &FORMAT);
    let (stop, gestures) = (AtomicBool::new(false), AtomicU64::new(0));
    let blocks = thread::scope(|scope| {
        busy(scope, &stop);
        scope.spawn(|| {
            let mut n = 0_u64;
            while !stop.load(Ordering::Relaxed) {
                // Gain, and the invert switch (stepped): values for a frame of a block.
                let value = Normalized::new((n % 100) as f64 / 100.0);
                host.set_value_at(instance, ParameterId::Number((n % 2) as u32), value, n * 11)
                    .unwrap();
                // The editor's gesture (Gain to -12 dB, begin, value and end) comes out of the
                // plug-in as its own change when it is shown: asked for until it has been seen.
                if n.is_multiple_of(20) && gestures.load(Ordering::Relaxed) < 3 {
                    let _editor = host.open_editor(instance);
                }
                gestures.fetch_add(host.changes(instance).map_or(0, |changes| changes.len() as u64), Ordering::Relaxed);
                n += 1;
                thread::yield_now();
            }
        });
        let _over = Over(&stop);
        rig.clear_inputs(BLOCK);
        rig.run(&mut sound, &Block::new(0, BLOCK, SampleRate::constant(RATE)));
        architect::rt::assert_no_alloc(|| {
            blocks_until(
                2_000,
                200_000,
                || gestures.load(Ordering::Relaxed) >= 3,
                |n| {
                    rig.clear_inputs(BLOCK);
                    let audio = rig.input::<Audio>(0).unwrap();
                    for channel in 0..2 {
                        audio.channel_mut(channel).fill(0.25 * ((n % 5) as f32 - 2.0));
                    }
                    rig.input::<Timeline>(1).unwrap().push(timeline(n));
                    // A slot's automation: parameter 0 (gain) and 1 (invert), on a frame of this block.
                    let block = Block::new(n * u64::from(BLOCK), BLOCK, SampleRate::constant(RATE));
                    sound.automate(block.start + 40 + n % 100, (n % 2) as u32, (n % 10) as f64 / 10.0);
                    // The graph grants the latency it has compensated, now and then.
                    if n % 100 == 0 {
                        sound.compensate(sound.latency());
                    }
                    rig.run(&mut sound, &block);
                },
            )
        })
    });
    assert!(
        gestures.load(Ordering::Relaxed) >= 3,
        "the plug-in's own changes were read meanwhile: {} in {blocks} blocks",
        gestures.load(Ordering::Relaxed)
    );
}

#[test]
fn an_effect_swapped_for_a_rebuilt_instance_allocates_nothing_while_it_plays() {
    let host = host(test_plugins::bundles().changing.clone(), false);
    let (instance, mut sound) = running(&host, test_plugins::LATENCY);
    let mut rig = Rig::new(&sound, &FORMAT);
    let (stop, asked, granted) = (AtomicBool::new(false), AtomicU64::new(0), AtomicU32::new(64));
    let blocks = thread::scope(|scope| {
        busy(scope, &stop);
        scope.spawn(|| {
            let mut n = 0_u64;
            while !stop.load(Ordering::Relaxed) {
                // A new latency (0 to 256, stepped): the plug-in asks to restart at its next
                // block; the host makes a new instance and swaps it in. Waited for (the main
                // thread answers after each job), then granted, as the graph would.
                let frames = 16.0 + (n % 15) as f64 * 16.0;
                // Refused while the instance is being rebuilt: asked again next time round.
                if let Ok(parameters) = host.parameters(instance)
                    && host
                        .set_value(instance, ParameterId::Number(0), parameters[0].normalize(frames))
                        .is_ok()
                {
                    let _ = host.instance(instance);
                    let latency = host.instance(instance).map_or(64, |described| described.latency.0);
                    granted.store(latency, Ordering::Release);
                    n += 1;
                    asked.store(n, Ordering::Relaxed);
                }
            }
        });
        let _over = Over(&stop);
        rig.clear_inputs(BLOCK);
        rig.run(&mut sound, &Block::new(0, BLOCK, SampleRate::constant(RATE)));
        architect::rt::assert_no_alloc(|| {
            blocks_until(
                2_000,
                400_000,
                || asked.load(Ordering::Relaxed) >= 20,
                |n| {
                    rig.clear_inputs(BLOCK);
                    let audio = rig.input::<Audio>(0).unwrap();
                    for channel in 0..2 {
                        audio.channel_mut(channel).fill(0.0);
                        audio.channel_mut(channel)[(n % 200) as usize] = 1.0;
                    }
                    // The graph compensates the latency it was told, from this block.
                    sound.compensate(granted.load(Ordering::Acquire));
                    rig.run(&mut sound, &Block::new(n * u64::from(BLOCK), BLOCK, SampleRate::constant(RATE)));
                },
            )
        })
    });
    assert!(
        asked.load(Ordering::Relaxed) >= 20,
        "{} restarts in {blocks} blocks",
        asked.load(Ordering::Relaxed)
    );
}
