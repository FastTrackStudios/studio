//! The CLAP host against the plug-ins built in this workspace
//! (`test-plugins`): the plug-in host's promises, each plug-in's sound
//! worked out by hand, sample-accurate values, state, latency, the
//! plug-in's own changes, no allocation in a block, and a scan that
//! survives a plug-in that aborts.

use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use ::audio::Audio;
use clap_host::{ClapHost, HostedProcessor, Setup};
use parameters::{Normalized, ParameterId};
use plugin_host::{Format, Health, InstanceAction, InstanceId, Latency, ParameterChange, PluginError, PluginHost, PluginId, Tail};
use processor::{Format as Buffers, Processor, Rig};
use test_plugins::sound;
use time::{Block, SampleRate};

const RATE: u32 = 48_000;
const BLOCK: u32 = 256;
const FORMAT: Buffers = Buffers {
    max_frames: BLOCK,
    channels: 2,
    events: 64,
};

fn helper() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_clap-scan"))
}

/// A host that looks in `folders`, scanning out of process.
fn host_of(folders: Vec<PathBuf>) -> ClapHost {
    ClapHost::new(Setup {
        folders,
        helper: Some(helper()),
        editors: clap_host::main_thread::Editors {
            floating: true,
            windows: None,
            main_loop: None,
        },
        actions: None,
        offline: false,
    })
}

fn host() -> ClapHost {
    host_of(vec![test_plugins::bundles().good.clone()])
}

fn gain() -> PluginId {
    PluginId::new(Format::Clap, test_plugins::GAIN_DELAY)
}

fn synth() -> PluginId {
    PluginId::new(Format::Clap, test_plugins::SYNTH)
}

mod gain_delay {
    use super::*;

    plugin_host_conformance::suite!(host, gain());
}

mod synth {
    use super::*;

    plugin_host_conformance::suite!(host, synth());
}

/// An instance of `plugin`, active and processing, and its sound.
fn running(host: &ClapHost, plugin: PluginId) -> (InstanceId, HostedProcessor) {
    let instance = host.instantiate(plugin).unwrap();
    host.execute(InstanceAction::Activate {
        instance,
        rate: RATE,
        max_frames: BLOCK,
    })
    .unwrap();
    host.execute(InstanceAction::StartProcessing { instance }).unwrap();
    (instance, host.sound(instance).unwrap())
}

/// Run `sound` over `input` (one channel, copied to both), `BLOCK` frames
/// at a time from clock position `start`; the left channel out.
fn run(sound: &mut HostedProcessor, input: &[f32], start: u64) -> Vec<f32> {
    let mut rig = Rig::new(sound, &FORMAT);
    let mut out = Vec::with_capacity(input.len());
    for (n, chunk) in input.chunks(BLOCK as usize).enumerate() {
        let frames = chunk.len() as u32;
        rig.clear_inputs(frames);
        let buffer = rig.input::<Audio>(0).unwrap();
        buffer.channel_mut(0)[..chunk.len()].copy_from_slice(chunk);
        buffer.channel_mut(1)[..chunk.len()].copy_from_slice(chunk);
        let block = Block::new(start + (n as u64) * u64::from(BLOCK), frames, SampleRate::constant(RATE));
        rig.run(sound, &block);
        out.extend_from_slice(&rig.output::<Audio>(0).unwrap().channel(0)[..chunk.len()]);
    }
    out
}

/// Something that isn't silence and isn't regular: every bit pattern counts.
fn noise(frames: usize) -> Vec<f32> {
    let mut seed = 0x2545_f491_u32;
    (0..frames)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed as f32 / u32::MAX as f32) * 2.0 - 1.0
        })
        .collect()
}

mod sound_of_a_hosted_plugin {
    use super::*;

    processor_conformance::suite!(|| {
        // The host outlives every test's processor.
        let host: &'static ClapHost = Box::leak(Box::new(host()));
        let instance = host.instantiate(gain()).unwrap();
        host.execute(InstanceAction::Activate {
            instance,
            rate: RATE,
            max_frames: processor_conformance::FORMAT.max_frames,
        })
        .unwrap();
        host.execute(InstanceAction::StartProcessing { instance }).unwrap();
        host.sound(instance).unwrap()
    });
}

#[test]
fn frames_through_the_hosted_gain_come_out_equal_to_the_bit_its_latency_late() {
    let host = host();
    let (instance, mut sound) = running(&host, gain());
    let input = noise(10 * BLOCK as usize);
    let out = run(&mut sound, &input, 0);
    let delay = sound::DELAY as usize;
    assert!(out[..delay].iter().all(|sample| *sample == 0.0), "nothing before its latency");
    for (n, (heard, sent)) in out[delay..].iter().zip(&input).enumerate() {
        assert_eq!(heard.to_bits(), sent.to_bits(), "frame {n}");
    }
    assert_eq!(host.instance(instance).unwrap().latency, Latency(sound::DELAY));
}

#[test]
fn a_value_at_frame_n_is_heard_from_frame_n() {
    let host = host();
    let (instance, mut sound) = running(&host, gain());
    let parameters = host.parameters(instance).unwrap();
    let to = parameters[0].normalize(-6.0);
    // Frame 700: inside the third block, not on a block's edge.
    let at = 700u64;
    host.set_value(instance, ParameterId::Number(0), parameters[0].normalize(0.0))
        .unwrap();
    host.set_value_at(instance, ParameterId::Number(0), to, at).unwrap();
    host.save_state(instance).unwrap(); // Leave the scheduled change on its clock.
    let out = run(&mut sound, &vec![0.5; 4 * BLOCK as usize], 0);
    let factor = sound::gain_factor(-6.0, false);
    assert_eq!(out[at as usize - 1], 0.5, "the frame before keeps 0 dB");
    assert_eq!(out[at as usize], 0.5 * factor, "frame {at} has the new gain");
    assert_eq!(out[out.len() - 1], 0.5 * factor);
    assert_eq!(host.value(instance, ParameterId::Number(0)), Ok(to));
}

#[test]
fn a_saved_state_loaded_into_a_new_instance_plays_the_same() {
    let host = host();
    let input = noise(4 * BLOCK as usize);
    let (first, mut sound) = running(&host, gain());
    host.set_value(first, ParameterId::Number(0), Normalized::new(0.6)).unwrap();
    host.set_value(first, ParameterId::Number(1), Normalized::new(1.0)).unwrap();
    let before = run(&mut sound, &input, 0);
    let saved = host.save_state(first).unwrap();
    drop(sound);
    host.release(first).unwrap();

    let again = host.instantiate(gain()).unwrap();
    host.load_state(again, saved).unwrap();
    host.execute(InstanceAction::Activate {
        instance: again,
        rate: RATE,
        max_frames: BLOCK,
    })
    .unwrap();
    host.execute(InstanceAction::StartProcessing { instance: again }).unwrap();
    let mut sound = host.sound(again).unwrap();
    assert_eq!(run(&mut sound, &input, 0), before);
}

#[test]
fn an_impulse_comes_out_exactly_its_declared_latency_late_with_its_tail() {
    let host = host();
    let (instance, mut sound) = running(&host, gain());
    let mut input = vec![0.0; 2 * BLOCK as usize];
    input[0] = 1.0;
    let out = run(&mut sound, &input, 0);
    let heard = out.iter().position(|sample| *sample != 0.0);
    assert_eq!(heard, Some(sound.latency() as usize));
    assert_eq!(sound.latency(), sound::DELAY);
    assert_eq!(host.instance(instance).unwrap().tail, Tail::Frames(sound::DELAY));
}

#[test]
fn the_synth_plays_each_note_from_its_frame() {
    let host = host();
    let (instance, mut sound) = running(&host, synth());
    let level = host.value(instance, ParameterId::Number(0)).unwrap();
    let level = host.parameters(instance).unwrap()[0].plain(level);
    let mut rig = Rig::new(&sound, &FORMAT);
    let (on, off) = (37u32, 3 * BLOCK + 11);
    let mut out = Vec::new();
    for n in 0..4u32 {
        rig.clear_inputs(BLOCK);
        let notes = rig.input::<midi::Midi>(0).unwrap();
        if n == 0 {
            notes.push(midi::MidiEvent::note_on(on, 0, 69, 127));
        }
        if n == off / BLOCK {
            notes.push(midi::MidiEvent::note_off(off % BLOCK, 0, 69));
        }
        rig.run(&mut sound, &Block::new(u64::from(n * BLOCK), BLOCK, SampleRate::constant(RATE)));
        out.extend_from_slice(rig.output::<Audio>(0).unwrap().channel(1));
    }
    for (frame, heard) in out.iter().enumerate() {
        let frame = frame as u32;
        let wanted = if (on..off).contains(&frame) {
            sound::sample(69, 0.0, level, u64::from(frame - on), f64::from(RATE))
        } else {
            0.0
        };
        assert_eq!(*heard, wanted, "frame {frame}");
    }
}

#[test]
fn a_block_allocates_nothing_while_another_thread_sends_values() {
    let host = Arc::new(host());
    let (instance, mut sound) = running(&host, gain());
    let mut rig = Rig::new(&sound, &FORMAT);
    let stop = Arc::new(AtomicBool::new(false));
    // A busy machine: threads spinning on every core but one, and one
    // sending a value at a frame of every block it can.
    let spinning: Vec<_> = (0..std::thread::available_parallelism().map_or(2, |n| n.get().saturating_sub(1)).max(2))
        .map(|_| {
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || {
                let mut x = 0u64;
                while !stop.load(Ordering::Relaxed) {
                    x = std::hint::black_box(x.wrapping_mul(6364136223846793005).wrapping_add(1));
                }
            })
        })
        .collect();
    let sent = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let sender = {
        let (host, stop, sent) = (Arc::clone(&host), Arc::clone(&stop), Arc::clone(&sent));
        std::thread::spawn(move || {
            let mut n = 0u64;
            while !stop.load(Ordering::Relaxed) {
                let value = Normalized::new((n % 100) as f64 / 100.0);
                host.set_value_at(instance, ParameterId::Number(0), value, n * 37).unwrap();
                n += 1;
                sent.store(n, Ordering::Relaxed);
            }
        })
    };
    // Warm: the first block starts the plug-in processing.
    rig.clear_inputs(BLOCK);
    rig.run(&mut sound, &Block::new(0, BLOCK, SampleRate::constant(RATE)));
    // At least 2,000 blocks, and on until 10,000 values have been sent
    // into them (or 200,000 blocks: the sender never ran).
    let blocks = architect::rt::assert_no_alloc(|| {
        let mut n = 1u64;
        while n < 2_000 || (sent.load(Ordering::Relaxed) < 10_000 && n < 200_000) {
            rig.clear_inputs(BLOCK);
            rig.run(&mut sound, &Block::new(n * u64::from(BLOCK), BLOCK, SampleRate::constant(RATE)));
            n += 1;
        }
        n
    });
    stop.store(true, Ordering::Relaxed);
    sender.join().unwrap();
    spinning.into_iter().for_each(|spinning| spinning.join().unwrap());
    let sent = sent.load(Ordering::Relaxed);
    assert!(sent >= 10_000, "values were sent meanwhile: {sent} in {blocks} blocks");
}

#[test]
fn a_queue_full_of_late_values_is_played_over_two_blocks_without_allocating() {
    let host = host();
    let (instance, mut sound) = running(&host, gain());
    let mut rig = Rig::new(&sound, &FORMAT);
    rig.clear_inputs(BLOCK);
    rig.run(&mut sound, &Block::new(0, BLOCK, SampleRate::constant(RATE)));
    let parameters = host.parameters(instance).unwrap();
    // A queue's worth, all due already: more than one block takes.
    for n in 0..4096u32 {
        let db = if n == 4095 { -6.0 } else { -60.0 + f64::from(n % 60) };
        host.set_value_at(instance, ParameterId::Number(0), parameters[0].normalize(db), 0)
            .unwrap();
    }
    architect::rt::assert_no_alloc(|| {
        for n in 1..4u64 {
            rig.clear_inputs(BLOCK);
            rig.input::<Audio>(0).unwrap().channel_mut(0).fill(0.5);
            rig.run(&mut sound, &Block::new(n * u64::from(BLOCK), BLOCK, SampleRate::constant(RATE)));
        }
    });
    let out = rig.output::<Audio>(0).unwrap().channel(0);
    assert_eq!(
        out[BLOCK as usize - 1],
        0.5 * sound::gain_factor(-6.0, false),
        "the last value sent is the one held"
    );
    assert_eq!(host.dropped(instance), Ok(0), "none dropped: the rest waited a block");
}

#[test]
fn a_gesture_at_its_editor_comes_back_as_its_own_change() {
    let host = host();
    let instance = host.instantiate(gain()).unwrap();
    host.open_editor(instance).unwrap();
    let changes = host.changes(instance).unwrap();
    let gain = ParameterId::Number(0);
    let to = host.parameters(instance).unwrap()[0].normalize(-12.0);
    assert_eq!(
        changes,
        vec![
            ParameterChange::Begin { parameter: gain.clone() },
            ParameterChange::Value {
                parameter: gain.clone(),
                value: to
            },
            ParameterChange::End { parameter: gain.clone() },
        ]
    );
    assert_eq!(host.value(instance, gain), Ok(to));
}

#[test]
fn saving_an_active_editor_without_another_block_flushes_its_gesture_once() {
    let host = host();
    let (instance, mut sound) = running(&host, gain());
    run(&mut sound, &vec![0.0; BLOCK as usize], 0);
    host.open_editor(instance).unwrap();
    let state = host.save_state(instance).unwrap();
    let changes = host.changes(instance).unwrap();
    assert_eq!(changes.len(), 3);
    let expected = host.parameters(instance).unwrap()[0].normalize(-12.0);
    let restored = host.instantiate(gain()).unwrap();
    host.load_state(restored, state).unwrap();
    assert_eq!(host.value(restored, ParameterId::Number(0)), Ok(expected));
    run(&mut sound, &vec![0.0; BLOCK as usize], BLOCK as u64);
    assert!(host.changes(instance).unwrap().is_empty());
}

#[test]
fn a_gesture_while_it_plays_comes_back_from_its_block() {
    let host = host();
    let (instance, mut sound) = running(&host, gain());
    host.open_editor(instance).unwrap();
    run(&mut sound, &vec![0.0; BLOCK as usize], 0);
    let changes = host.changes(instance).unwrap();
    assert_eq!(changes.len(), 3, "{changes:?}");
    assert!(matches!(changes[1], ParameterChange::Value { .. }));
}

#[test]
fn a_plugin_that_aborts_is_blocked_by_the_scan_and_the_scan_completes() {
    let bundles = test_plugins::bundles();
    let host = host_of(vec![bundles.crashing.clone(), bundles.good.clone()]);
    let report = host.scan(vec![Format::Clap]);
    let crash = PluginId::new(Format::Clap, test_plugins::CRASH);
    let found: Vec<&str> = report.found.iter().map(|descriptor| descriptor.id.id.as_str()).collect();
    assert_eq!(
        found,
        [test_plugins::GAIN_DELAY, test_plugins::SYNTH],
        "the scan carried on past it"
    );
    assert!(
        report
            .failed
            .iter()
            .any(|failure| failure.why.contains(test_plugins::CRASH) && failure.why.contains("crashed")),
        "{:?}",
        report.failed
    );
    assert!(matches!(host.health(crash.clone()), Health::Blocked { why } if why.contains("abort")));
    assert!(matches!(host.instantiate(crash.clone()), Err(PluginError::Blocked { .. })));
    // Scanned again, it's left alone.
    let again = host.scan(vec![Format::Clap]);
    assert_eq!(again.blocked, [crash]);
    assert!(again.failed.is_empty(), "{:?}", again.failed);
}

#[test]
fn what_a_scan_finds_says_what_each_plugin_is() {
    let host = host();
    let effect = host.describe(gain()).unwrap();
    assert!(!effect.instrument);
    assert_eq!(
        (
            effect.ports.audio_in.len(),
            effect.ports.audio_out[0].channels,
            effect.ports.midi_in
        ),
        (1, 2, false)
    );
    assert_eq!(effect.vendor, "FastTrackStudio");
    let instrument = host.describe(synth()).unwrap();
    assert!(instrument.instrument && instrument.ports.midi_in && instrument.ports.audio_in.is_empty());
    assert!(instrument.path.unwrap().ends_with(".clap"));
}

#[test]
fn a_released_instance_whose_sound_is_still_in_a_graph_goes_when_the_sound_does() {
    let host = host();
    let (instance, mut sound) = running(&host, gain());
    host.release(instance).unwrap();
    assert_eq!(host.instance(instance), Err(PluginError::NoSuchInstance { id: instance }));
    // Its sound still runs (silent: it's no longer asked to process) until dropped.
    let out = run(&mut sound, &vec![1.0; BLOCK as usize], 0);
    assert!(out.iter().all(|sample| *sample == 0.0));
    drop(sound);
    assert_eq!(host.release(instance), Err(PluginError::NoSuchInstance { id: instance }));
}

#[test]
fn a_replacement_takes_the_open_editor_with_it() {
    use plugin_host::Reloading as _;
    let windows = Arc::new(plugin_host_fake::windows::FakeWindows::default());
    let host = host_with_windows(&windows);
    let (instance, mut sound) = running(&host, gain());
    let token = host.open_editor(instance).unwrap();
    run(&mut sound, &vec![0.5; BLOCK as usize], 0);
    host.set_value(
        instance,
        ParameterId::Number(0),
        host.parameters(instance).unwrap()[0].normalize(-6.),
    )
    .unwrap();
    run(&mut sound, &vec![0.5; BLOCK as usize], u64::from(BLOCK));
    let report = host.reload(host.describe(gain()).unwrap().path.unwrap()).unwrap();
    assert_eq!(report.reloaded, 1, "{report:?}");
    let opened = windows.windows();
    assert_eq!(opened.len(), 2);
    assert!(!opened[0].open && opened[1].open);
    assert_eq!(host.instance(instance).unwrap().editor, Some(token));
    let out = run(&mut sound, &vec![0.5; 2 * BLOCK as usize], 2 * u64::from(BLOCK));
    assert_eq!(out[out.len() - 1], 0.5 * sound::gain_factor(-12., false));
    host.close_editor(instance).unwrap();
    assert!(!windows.windows()[1].open);
}

#[test]
fn a_bundle_reloaded_while_its_sound_plays_takes_over_at_the_next_block_with_its_state() {
    use plugin_host::Reloading;
    let host = host();
    let (instance, mut sound) = running(&host, gain());
    let to = host.parameters(instance).unwrap()[0].normalize(-6.0);
    host.set_value(instance, ParameterId::Number(0), to).unwrap();
    run(&mut sound, &vec![0.5; 2 * BLOCK as usize], 0);
    let path = host.describe(gain()).unwrap().path.unwrap();
    let report = host.reload(path.clone()).unwrap();
    assert_eq!((report.instances, report.reloaded, report.failed.len()), (1, 1, 0), "{report:?}");
    assert_ne!(report.copy, path, "the new build is loaded from a copy");
    // The new build starts empty (its delay line), then plays the old one's gain.
    let out = run(&mut sound, &vec![0.5; 2 * BLOCK as usize], u64::from(2 * BLOCK));
    assert_eq!(out[..sound::DELAY as usize], [0.0; sound::DELAY as usize]);
    assert_eq!(out[out.len() - 1], 0.5 * sound::gain_factor(-6.0, false));
    assert_eq!(host.value(instance, ParameterId::Number(0)), Ok(to));
    assert!(host.instance(instance).unwrap().lifecycle.is_processing());
}

#[cfg(unix)]
#[test]
fn a_bundle_that_cant_be_copied_keeps_the_old_build_and_says_why() {
    use plugin_host::Reloading as _;
    // A link to the bundle, taken away as a failed build does.
    let real = &test_plugins::bundles().gain_delay;
    let folder = std::env::temp_dir().join(format!("clap-host-uncopied-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let link = folder.join(real.file_name().unwrap());
    std::os::unix::fs::symlink(real, &link).unwrap();
    let host = host_of(vec![folder.clone()]);
    let instance = host.instantiate(gain()).unwrap();
    std::fs::remove_file(&link).unwrap();
    let (path, reason) = (link.display().to_string(), std::fs::File::open(&link).unwrap_err().to_string());
    let report = host.reload(path.clone()).unwrap();
    assert_eq!((report.instances, report.reloaded, report.copy.as_str()), (1, 0, ""));
    let [(failed, why)] = report.failed.as_slice() else {
        panic!("{report:?}")
    };
    assert_eq!(*failed, instance);
    assert!(why.contains(&path) && why.contains(&reason), "{why}");
    assert!(host.instance(instance).is_ok(), "the old build is kept");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn hosted_plugin_load_goes_through_the_host_once_installed() {
    use plugin_instance::HostedPlugin;
    let bundle = test_plugins::bundles().gain_delay.clone();
    plugin_instance::hosted::install_loader(host().loader());
    let mut plugin = HostedPlugin::load(&bundle).unwrap().expect("a CLAP, not the synthetic stand-in");
    assert_eq!(plugin.descriptor().id, test_plugins::GAIN_DELAY);
    assert_eq!(plugin.params().len(), 2);
    plugin.prepare(f64::from(RATE), BLOCK).unwrap();
    assert_eq!(plugin.latency(), sound::DELAY);
    let input = noise(BLOCK as usize);
    let mut inout: Vec<f32> = input.iter().flat_map(|sample| [*sample, *sample]).collect();
    plugin.process_interleaved(&mut inout, &[], &[]).unwrap();
    let delay = sound::DELAY as usize;
    for (n, sent) in input[..input.len() - delay].iter().enumerate() {
        assert_eq!(inout[2 * (n + delay)], *sent, "frame {n}, late by its latency");
    }
}

/// A host whose editors are put in `windows`.
fn host_with_windows(windows: &Arc<plugin_host_fake::windows::FakeWindows>) -> ClapHost {
    ClapHost::new(Setup {
        folders: vec![test_plugins::bundles().good.clone()],
        helper: Some(helper()),
        editors: clap_host::main_thread::Editors {
            floating: false,
            windows: Some(Arc::clone(windows) as Arc<dyn plugin_host::EditorWindows>),
            main_loop: None,
        },
        actions: None,
        offline: false,
    })
}

#[test]
fn an_editor_is_put_in_a_window_of_its_size_and_closing_it_closes_the_window() {
    let windows = Arc::new(plugin_host_fake::windows::FakeWindows::default());
    let host = host_with_windows(&windows);
    let instance = host.instantiate(gain()).unwrap();
    let token = host.open_editor(instance).unwrap();
    assert_eq!(host.open_editor(instance), Ok(token), "open already: the same one");
    let [window] = &windows.windows()[..] else {
        panic!("{:?}", windows.windows())
    };
    assert_eq!(
        (window.title.as_str(), window.size, window.open),
        (test_plugins::GAIN_DELAY, (320, 200), true)
    );
    assert_eq!(host.instance(instance).unwrap().editor, Some(token));
    host.close_editor(instance).unwrap();
    assert!(!windows.windows()[0].open, "its window closed with it");
    assert_eq!(host.close_editor(instance), Err(PluginError::EditorClosed));
}

#[test]
fn a_window_closed_by_hand_lets_go_of_its_editor() {
    let windows = Arc::new(plugin_host_fake::windows::FakeWindows::default());
    let host = host_with_windows(&windows);
    let instance = host.instantiate(gain()).unwrap();
    host.open_editor(instance).unwrap();
    windows.close_by_hand(windows.windows()[0].id);
    // The host's main thread notices on its next round.
    let started = std::time::Instant::now();
    while host.instance(instance).unwrap().editor.is_some() {
        assert!(
            started.elapsed() < std::time::Duration::from_secs(5),
            "the editor was never let go of"
        );
        std::thread::yield_now();
    }
    assert_eq!(host.close_editor(instance), Err(PluginError::EditorClosed));
    assert_eq!(
        host.changes(instance).unwrap().last(),
        Some(&ParameterChange::State),
        "what was done in it is worth keeping"
    );
    assert_eq!(host.changes(instance), Ok(Vec::new()), "said once");
    host.open_editor(instance).unwrap();
    assert_eq!(windows.windows().len(), 2, "opened again: a new window");
}

#[test]
fn with_no_display_and_no_floating_window_there_is_no_editor() {
    let windows = Arc::new(plugin_host_fake::windows::FakeWindows::default());
    windows.refuse();
    let host = host_with_windows(&windows);
    let instance = host.instantiate(gain()).unwrap();
    assert_eq!(host.open_editor(instance), Err(PluginError::NoEditor));
    assert_eq!(host.instance(instance).unwrap().editor, None);
}

#[test]
fn with_no_display_a_plug_in_that_floats_opens_its_own_window() {
    let windows = Arc::new(plugin_host_fake::windows::FakeWindows::default());
    windows.refuse();
    let host = ClapHost::new(Setup {
        folders: vec![test_plugins::bundles().good.clone()],
        helper: Some(helper()),
        editors: clap_host::main_thread::Editors {
            floating: true,
            windows: Some(Arc::clone(&windows) as Arc<dyn plugin_host::EditorWindows>),
            main_loop: None,
        },
        actions: None,
        offline: false,
    });
    let instance = host.instantiate(gain()).unwrap();
    let token = host.open_editor(instance).unwrap();
    assert!(windows.windows().is_empty(), "no window of the host's");
    assert_eq!(host.instance(instance).unwrap().editor, Some(token));
    host.close_editor(instance).unwrap();
}

#[test]
fn in_a_main_loop_the_host_runs_its_plug_ins_there_and_keeps_its_promises() {
    let main_loop = Arc::new(plugin_host_fake::windows::FakeMainLoop::default());
    let windows = Arc::new(plugin_host_fake::windows::FakeWindows::default());
    let host = ClapHost::new(Setup {
        folders: vec![test_plugins::bundles().good.clone()],
        helper: Some(helper()),
        editors: clap_host::main_thread::Editors {
            floating: false,
            windows: Some(Arc::clone(&windows) as Arc<dyn plugin_host::EditorWindows>),
            main_loop: Some(Arc::clone(&main_loop) as Arc<dyn plugin_host::MainLoop>),
        },
        actions: None,
        offline: false,
    });
    let instance = host.instantiate(gain()).unwrap();
    host.execute(InstanceAction::Activate {
        instance,
        rate: 48_000,
        max_frames: 256,
    })
    .unwrap();
    host.open_editor(instance).unwrap();
    assert_eq!(windows.windows().len(), 1, "its editor in a window, made from the main loop");
    host.close_editor(instance).unwrap();
    host.release(instance).unwrap();
    let (hosts, steps) = main_loop.counts();
    assert_eq!(hosts, 1);
    assert!(steps > 0);
    assert_ne!(main_loop.thread(), Some(std::thread::current().id()));
}

/// A scan in the background: until it ends, a plug-in not found yet is
/// still being looked for (never a scan of its own on the caller's
/// thread); what it finds is known as it's found; its whole report is
/// what's known at its end.
#[test]
fn a_scan_in_the_background_is_waited_on_not_run_by_a_look_up() {
    let host = host();
    host.begin_scan();
    assert!(
        matches!(host.describe(gain()), Err(PluginError::Scanning { .. })),
        "not found yet, and not scanned for here"
    );
    let elsewhere = host_of(vec![test_plugins::bundles().good.clone()]).scan(vec![Format::Clap]);
    assert!(elsewhere.found.iter().any(|found| found.id == gain()), "{elsewhere:?}");
    host.adopt_some(elsewhere.clone());
    assert_eq!(host.describe(gain()).map(|found| found.id), Ok(gain()), "known as it's found");
    let without_gain = plugin_host::ScanReport {
        found: elsewhere.found.into_iter().filter(|found| found.id != gain()).collect(),
        ..plugin_host::ScanReport::default()
    };
    host.end_scan(without_gain);
    assert!(
        matches!(host.describe(gain()), Err(PluginError::NoSuchPlugin { .. })),
        "the whole report is what's known, with no scan of its own after"
    );
    assert_eq!(host.describe(synth()).map(|found| found.id), Ok(synth()));
}
