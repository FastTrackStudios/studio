//! A hosted plug-in that restarts for a new latency while its sound plays
//! (`test-plugins`' Latency effect): the host makes a new instance with its
//! state and swaps it in under the running processor, which keeps playing
//! the old one at the old latency until the graph compensates the new
//! latency (`Processor::compensate`), and the new one from that block. Run
//! by hand (no graph granting anything), it switches at the next block.

use std::path::PathBuf;

use ::audio::Audio;
use clap_host::{ClapHost, HostedProcessor, Setup};
use parameters::ParameterId;
use plugin_host::{Format, InstanceAction, InstanceId, PluginHost, PluginId};
use processor::{Format as Buffers, Processor, Rig};
use time::{Block, SampleRate};

const RATE: u32 = 48_000;
const BLOCK: u32 = 256;
const FORMAT: Buffers = Buffers {
    max_frames: BLOCK,
    channels: 2,
    events: 64,
};

fn host() -> ClapHost {
    ClapHost::new(Setup {
        folders: vec![test_plugins::bundles().changing.clone()],
        helper: Some(PathBuf::from(env!("CARGO_BIN_EXE_clap-scan"))),
        editors: clap_host::main_thread::Editors::default(),
        actions: None,
        offline: false,
    })
}

/// The Latency effect, active and processing, and its sound.
fn running(host: &ClapHost) -> (InstanceId, HostedProcessor) {
    let instance = host.instantiate(PluginId::new(Format::Clap, test_plugins::LATENCY)).unwrap();
    host.execute(InstanceAction::Activate {
        instance,
        rate: RATE,
        max_frames: BLOCK,
    })
    .unwrap();
    host.execute(InstanceAction::StartProcessing { instance }).unwrap();
    (instance, host.sound(instance).unwrap())
}

/// One block of a click on its first frame (both sides) from clock
/// position `start`: the left side out.
fn click(sound: &mut HostedProcessor, start: u64) -> Vec<f32> {
    let mut rig = Rig::new(sound, &FORMAT);
    rig.clear_inputs(BLOCK);
    let input = rig.input::<Audio>(0).unwrap();
    input.channel_mut(0)[0] = 1.0;
    input.channel_mut(1)[0] = 1.0;
    rig.run(sound, &Block::new(start, BLOCK, SampleRate::constant(RATE)));
    rig.output::<Audio>(0).unwrap().channel(0).to_vec()
}

fn heard_at(out: &[f32]) -> Option<usize> {
    out.iter().position(|sample| *sample != 0.0)
}

/// Latency set to `frames`; the block that hands it to the plug-in (which
/// asks to restart); then the host's main thread has answered (it answers
/// after each job, one job at a time).
fn ask_for(host: &ClapHost, instance: InstanceId, sound: &mut HostedProcessor, frames: f64, start: u64) {
    let to = host.parameters(instance).unwrap()[0].normalize(frames);
    host.set_value(instance, ParameterId::Number(0), to).unwrap();
    let _ = click(sound, start);
    let _ = host.instance(instance).unwrap();
    let _ = host.instance(instance).unwrap();
}

#[test]
fn a_new_latency_plays_from_the_block_the_graph_compensates_it() {
    let host = host();
    let (instance, mut sound) = running(&host);
    assert_eq!(sound.latency(), 64);
    // In a graph: it was granted its latency when it went in.
    sound.compensate(64);
    assert_eq!(heard_at(&click(&mut sound, 0)), Some(64));

    ask_for(&host, instance, &mut sound, 128.0, u64::from(BLOCK));
    assert_eq!(
        host.instance(instance).unwrap().latency.0,
        128,
        "the new instance's latency, reported"
    );
    // Not granted yet: the old instance plays on, 64 late.
    assert_eq!(heard_at(&click(&mut sound, u64::from(2 * BLOCK))), Some(64));
    assert_eq!(sound.latency(), 64);
    // Granted: from this block, the new one, 128 late.
    sound.compensate(128);
    assert_eq!(heard_at(&click(&mut sound, u64::from(3 * BLOCK))), Some(128));
    assert_eq!(sound.latency(), 128);
    assert!(host.instance(instance).unwrap().lifecycle.is_processing());
}

#[test]
fn run_by_hand_a_new_latency_plays_from_the_next_block() {
    let host = host();
    let (instance, mut sound) = running(&host);
    ask_for(&host, instance, &mut sound, 32.0, 0);
    assert_eq!(heard_at(&click(&mut sound, u64::from(BLOCK))), Some(32));
    assert_eq!((sound.latency(), host.instance(instance).unwrap().latency.0), (32, 32));
}

#[test]
fn a_new_latency_keeps_the_instances_state() {
    let host = host();
    let (instance, mut sound) = running(&host);
    ask_for(&host, instance, &mut sound, 200.0, 0);
    let _ = click(&mut sound, u64::from(BLOCK));
    let value = host.value(instance, ParameterId::Number(0)).unwrap();
    assert_eq!(
        host.parameters(instance).unwrap()[0].plain(value),
        200.0,
        "the new instance has the old one's Latency"
    );
}
