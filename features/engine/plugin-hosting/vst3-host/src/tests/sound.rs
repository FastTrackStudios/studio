//! A VST3 instance's sound, against the VST3 test plug-in: the processor
//! contract's promises, its sound worked out by hand, the song position it
//! is told (a call per run of the timeline, so a loop wrap is a call of
//! its own), and a block that never touches the allocator while values
//! are set from another thread.

architect::rt::count_allocations!();

use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

use crate::{Setup, Vst3Host};
use audio::Audio;
use parameters::{Normalized, ParameterId};
use plugin_host::{Format, InstanceAction, InstanceId, PluginHost, PluginId};
use processor::{Format as Buffers, Processor, Rig};
use test_plugins::sound;
use time::{Block, SampleRate, Samples};
use transport::{Timeline, TimelineEvent};

const RATE: u32 = 48_000;
const BLOCK: u32 = 256;
const BUFFERS: Buffers = Buffers {
    max_frames: BLOCK,
    channels: 2,
    events: 64,
};

fn host() -> Vst3Host {
    Vst3Host::new(host_setup())
}

fn host_setup() -> Setup {
    Setup {
        folders: vec![test_plugins::vst3().folder.clone()],
        editors: false,
        windows: None,
        find: None,
        main_loop: None,
        offline: false,
    }
}

fn gain_delay() -> PluginId {
    PluginId::new(Format::Vst3, test_plugins::VST3_GAIN_DELAY)
}

/// An instance, active and processing, and its sound.
fn running(host: &Vst3Host, max_frames: u32) -> (InstanceId, crate::Vst3Processor) {
    let instance = host.instantiate(gain_delay()).unwrap();
    host.execute(InstanceAction::Activate {
        instance,
        rate: RATE,
        max_frames,
    })
    .unwrap();
    host.execute(InstanceAction::StartProcessing { instance }).unwrap();
    (instance, host.processor(instance, RATE as f32).unwrap())
}

mod sound_of_a_hosted_vst3 {
    use super::*;

    processor_conformance::suite!(|| {
        // The host outlives every test's processor.
        let host: &'static Vst3Host = Box::leak(Box::new(host()));
        running(host, processor_conformance::FORMAT.max_frames).1
    });
}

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

fn timeline_event(offset: u32, position: i64, playing: bool) -> TimelineEvent {
    TimelineEvent {
        offset,
        position: Samples(position),
        playing,
        bpm: 120.0,
        quarters_past: 0.0,
        metronome: false,
        rate: 1.0,
        fraction: 0.0,
        looping: Default::default(),
        meter: Default::default(),
    }
}

#[test]
fn its_sound_is_its_input_its_latency_late_at_its_gain() {
    let host = host();
    let (instance, mut sound) = running(&host, BLOCK);
    assert_eq!(sound.latency(), sound::DELAY);
    let gain = ParameterId::Number(0);
    let minus_six = host.text_value(instance, gain.clone(), "-6 dB".into()).unwrap();
    host.set_value(instance, gain, minus_six).unwrap();
    let factor = sound::gain_factor(-6.0, false);
    let input = noise(8 * BLOCK as usize);
    let mut rig = Rig::new(&sound, &BUFFERS);
    let mut heard = Vec::new();
    for (n, chunk) in input.chunks(BLOCK as usize).enumerate() {
        rig.clear_inputs(BLOCK);
        let buffer = rig.input::<Audio>(0).unwrap();
        buffer.channel_mut(0).copy_from_slice(chunk);
        buffer.channel_mut(1).copy_from_slice(chunk);
        rig.run(
            &mut sound,
            &Block::new(n as u64 * u64::from(BLOCK), BLOCK, SampleRate::constant(RATE)),
        );
        heard.extend_from_slice(rig.output::<Audio>(0).unwrap().channel(0));
    }
    let delay = sound::DELAY as usize;
    assert!(heard[..delay].iter().all(|sample| *sample == 0.0), "nothing before its latency");
    for (n, (heard, sent)) in heard[delay..].iter().zip(&input).enumerate() {
        assert!((heard - sent * factor).abs() < 1e-6, "frame {n}: {heard} against {}", sent * factor);
    }
}

#[test]
fn a_loop_wrap_mid_block_is_a_call_of_its_own_with_its_own_position() {
    let host = host();
    let (instance, mut sound) = running(&host, BLOCK);
    host.set_value(instance, ParameterId::Number(1), Normalized::new(1.0)).unwrap();
    let mut rig = Rig::new(&sound, &BUFFERS);
    rig.clear_inputs(BLOCK);
    let timeline = rig.input::<Timeline>(1).unwrap();
    timeline.push(timeline_event(0, 9_000, true));
    timeline.push(timeline_event(100, 1_000, true));
    rig.run(&mut sound, &Block::new(0, BLOCK, SampleRate::constant(RATE)));
    let (tempo, position) = (
        rig.output::<Audio>(0).unwrap().channel(0).to_vec(),
        rig.output::<Audio>(0).unwrap().channel(1).to_vec(),
    );
    assert!(tempo.iter().all(|tempo| *tempo == 120.0), "playing at 120");
    assert!(position[..100].iter().all(|at| *at == 9_000.0), "the first call starts at 9000");
    assert!(position[100..].iter().all(|at| *at == 1_000.0), "the wrap's call starts at 1000");
    // Stopped: the next block says so, and carries on from where it was.
    rig.clear_inputs(BLOCK);
    rig.input::<Timeline>(1).unwrap().push(timeline_event(0, 2_000, false));
    rig.run(&mut sound, &Block::new(u64::from(BLOCK), BLOCK, SampleRate::constant(RATE)));
    assert_eq!(rig.output::<Audio>(0).unwrap().channel(0)[0], -120.0);
    assert_eq!(rig.output::<Audio>(0).unwrap().channel(1)[0], 2_000.0);
}

#[test]
fn a_value_set_before_its_sound_was_made_is_heard_from_the_first_block() {
    let host = host();
    let instance = host.instantiate(gain_delay()).unwrap();
    let gain = ParameterId::Number(0);
    let minus_twelve = host.text_value(instance, gain.clone(), "-12 dB".into()).unwrap();
    host.set_value(instance, gain, minus_twelve).unwrap();
    host.execute(InstanceAction::Activate {
        instance,
        rate: RATE,
        max_frames: BLOCK,
    })
    .unwrap();
    host.execute(InstanceAction::StartProcessing { instance }).unwrap();
    let mut sound = host.processor(instance, RATE as f32).unwrap();
    let mut rig = Rig::new(&sound, &BUFFERS);
    rig.clear_inputs(BLOCK);
    rig.input::<Audio>(0).unwrap().channel_mut(0).fill(0.5);
    rig.run(&mut sound, &Block::new(0, BLOCK, SampleRate::constant(RATE)));
    let heard = rig.output::<Audio>(0).unwrap().channel(0)[BLOCK as usize - 1];
    assert!((heard - 0.5 * sound::gain_factor(-12.0, false)).abs() < 1e-6, "{heard}");
}

#[test]
fn with_no_timeline_it_is_told_no_context() {
    let host = host();
    let (instance, mut sound) = running(&host, BLOCK);
    host.set_value(instance, ParameterId::Number(1), Normalized::new(1.0)).unwrap();
    let mut rig = Rig::new(&sound, &BUFFERS);
    rig.clear_inputs(BLOCK);
    rig.run(&mut sound, &Block::new(0, BLOCK, SampleRate::constant(RATE)));
    assert_eq!(rig.output::<Audio>(0).unwrap().channel(0)[0], -1.0);
}

#[test]
fn a_block_never_allocates_while_values_are_set_from_another_thread() {
    let host = Arc::new(host());
    let (instance, mut sound) = running(&host, BLOCK);
    let mut rig = Rig::new(&sound, &BUFFERS);
    rig.clear_inputs(BLOCK);
    rig.run(&mut sound, &Block::new(0, BLOCK, SampleRate::constant(RATE)));
    let (stop, sent) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU64::new(0)));
    let sender = {
        let (host, stop, sent) = (Arc::clone(&host), Arc::clone(&stop), Arc::clone(&sent));
        std::thread::spawn(move || {
            let mut n = 0u64;
            while !stop.load(Ordering::Relaxed) {
                host.set_value(instance, ParameterId::Number(0), Normalized::new((n % 100) as f64 / 100.0))
                    .unwrap();
                n += 1;
                sent.store(n, Ordering::Relaxed);
            }
        })
    };
    let blocks = architect::rt::assert_no_alloc(|| {
        let mut n = 1u64;
        while n < 2_000 || (sent.load(Ordering::Relaxed) < 2_000 && n < 200_000) {
            rig.clear_inputs(BLOCK);
            let timeline = rig.input::<Timeline>(1).unwrap();
            timeline.push(timeline_event(0, (n * u64::from(BLOCK)) as i64, true));
            sound.automate(n * u64::from(BLOCK) + 7, 0, 0.5);
            rig.run(&mut sound, &Block::new(n * u64::from(BLOCK), BLOCK, SampleRate::constant(RATE)));
            n += 1;
        }
        n
    });
    stop.store(true, Ordering::Relaxed);
    sender.join().unwrap();
    assert!(
        sent.load(Ordering::Relaxed) >= 2_000,
        "values were sent meanwhile, in {blocks} blocks"
    );
}

/// An offline host sets its plug-ins up to render offline (VST3's
/// `kOffline`), as REAPER does when it renders; a live one in real time.
/// The test plug-in's probe (in its component's state) says which it was
/// told. Told `kRealtime` while REAPER said `kOffline`, the Coco mix's
/// KClip3 and keyed Pro-Q 4 rendered other algorithms.
#[test]
fn an_offline_host_sets_its_plug_ins_up_to_render_offline() {
    use plugin_host::PluginHost as _;
    for offline in [false, true] {
        let host = Vst3Host::new(Setup { offline, ..host_setup() });
        let instance = host.instantiate(gain_delay()).unwrap();
        host.execute(InstanceAction::Activate {
            instance,
            rate: RATE,
            max_frames: 64,
        })
        .unwrap();
        let state = host.save_state(instance).unwrap();
        let (component, _) = state.vst3_parts().expect("a VST3's state");
        let probe = f64::from_le_bytes(component[8..16].try_into().unwrap());
        assert_eq!(probe, if offline { 1.0 } else { 0.0 }, "offline: {offline}");
    }
}

/// One instance of a live host told it's rendered offline is, as a render's
/// copy of the song is; the one beside it still plays in real time.
#[test]
fn an_instance_of_a_live_host_told_it_renders_offline_is_set_up_so() {
    use plugin_host::PluginHost as _;
    let host = Vst3Host::new(Setup {
        offline: false,
        ..host_setup()
    });
    let [live, copy] = [(), ()].map(|()| host.instantiate(gain_delay()).unwrap());
    host.set_offline(copy, true).unwrap();
    for (instance, told) in [(live, 0.0), (copy, 1.0)] {
        host.execute(InstanceAction::Activate {
            instance,
            rate: RATE,
            max_frames: 64,
        })
        .unwrap();
        let state = host.save_state(instance).unwrap();
        let (component, _) = state.vst3_parts().expect("a VST3's state");
        assert_eq!(f64::from_le_bytes(component[8..16].try_into().unwrap()), told);
    }
}

/// A separate controller, sending a real performEdit from createView.
/// Leave its gain alone after the turn. Only the component makes sound.
#[test]
fn a_split_controllers_turn_reaches_the_sound() {
    let host = Vst3Host::new(Setup {
        editors: true,
        ..host_setup()
    });
    let (instance, mut effect) = running(&host, BLOCK);
    let mut rig = Rig::new(&effect, &BUFFERS);
    let mut hear = |n: u64| {
        rig.clear_inputs(BLOCK);
        rig.input::<Audio>(0).unwrap().channel_mut(0).fill(1.0);
        rig.run(&mut effect, &Block::new(n * u64::from(BLOCK), BLOCK, SampleRate::constant(RATE)));
        rig.output::<Audio>(0).unwrap().channel(0)[sound::DELAY as usize]
    };
    assert!((hear(0) - 1.).abs() < 1e-6);
    let probe = ParameterId::Number(1);
    host.set_value(instance, probe.clone(), Normalized::new(1.)).unwrap();
    host.open_editor(instance).unwrap();
    let told = host.changes(instance).unwrap();
    assert!(
        told.iter().any(|change| matches!(
            change,
            plugin_host::ParameterChange::Value {
                parameter: ParameterId::Number(0),
                ..
            }
        )),
        "{told:?}"
    );
    // Probe would otherwise put the transport position on the outputs.
    host.set_value(instance, probe, Normalized::new(0.)).unwrap();
    let expected = sound::gain_factor(-12., false);
    // Save before the processor has run. Simulate a controller which
    // saves no parameters of its own by omitting its opaque stream.
    let stopped = host.save_state(instance).unwrap();
    let (old, ui) = stopped.vst3_parts().unwrap();
    let mut without_ui = plugin_host::State::vst3(old, &[]);
    without_ui.0.extend_from_slice(&stopped.0[8 + old.len() + ui.len()..]);
    let (other, mut copy) = running(&host, BLOCK);
    host.load_state(other, without_ui).unwrap();
    let mut reopened = Rig::new(&copy, &BUFFERS);
    reopened.clear_inputs(BLOCK);
    reopened.input::<Audio>(0).unwrap().channel_mut(0).fill(1.0);
    reopened.run(&mut copy, &Block::new(0, BLOCK, SampleRate::constant(RATE)));
    let restored = reopened.output::<Audio>(0).unwrap().channel(0)[sound::DELAY as usize];
    assert!((restored - expected).abs() < 1e-6, "reopened {restored}, wanted {expected}");
    let actual = hear(1);
    assert!((actual - expected).abs() < 1e-6, "heard {actual}, wanted {expected}");
    let state = host.save_state(instance).unwrap();
    let (component, _) = state.vst3_parts().unwrap();
    let saved = f64::from_le_bytes(component[..8].try_into().unwrap());
    assert_eq!(saved, host.value(instance, ParameterId::Number(0)).unwrap().get());
}
