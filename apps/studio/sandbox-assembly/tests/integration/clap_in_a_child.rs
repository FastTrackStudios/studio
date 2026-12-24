//! A CLAP plug-in built in this workspace (`test-plugins`' gain-and-delay),
//! hosted in the real child program (`sandboxed-plugin`): the plug-in
//! host's promises, its sound heard through the engine's processor, and
//! the child killed mid-play leaving its slot passing dry, reported.

use std::{
    path::PathBuf,
    process::Command,
    sync::Arc,
    time::{Duration, Instant},
};

use audio::Audio;
use clap_host::ClapHost;
use plugin_audio::PluginSound;
use plugin_host::{Format, Health, InstanceAction, InstanceId, Latency, Lifecycle, PluginHost, PluginId};
use plugin_sandbox::{SandboxHost, Setup, launch::Program};
use processor::{Format as Buffers, Processor, Rig};
use test_plugins::sound;
use time::{Block, SampleRate};

const RATE: u32 = 48_000;
const BLOCK: u32 = 256;

fn gain_delay() -> PluginId {
    PluginId::new(Format::Clap, test_plugins::GAIN_DELAY)
}

fn program() -> PathBuf {
    test_plugins::binary("sandboxed-plugin", "sandboxed-plugin")
}

/// Plug-ins found in the test bundles (scanned out of process), each
/// instance in a `sandboxed-plugin` of its own.
fn sandbox() -> SandboxHost {
    let catalog = ClapHost::new(clap_host::Setup {
        folders: vec![test_plugins::bundles().good.clone()],
        helper: Some(test_plugins::binary("clap-host", "clap-scan")),
        editors: clap_host::main_thread::Editors::default(),
        actions: None,
        offline: false,
    });
    SandboxHost::new(Setup {
        launch: Arc::new(Program {
            program: program(),
            offline: false,
        }),
        catalog: Arc::new(catalog),
        wait: plugin_sandbox::Wait::Live {
            deadline: Duration::from_millis(50),
        },
        // A child's first start can wait on a cold disk.
        answer_within: Duration::from_secs(20),
        regions: std::env::temp_dir(),
        most_processes: plugin_sandbox::MOST_PROCESSES,
        actions: None,
    })
}

mod promises {
    use super::*;

    plugin_host_conformance::suite!(sandbox, gain_delay());
}

fn running(host: &SandboxHost) -> (InstanceId, Box<dyn Processor>) {
    let instance = host.instantiate(gain_delay()).unwrap();
    host.execute(InstanceAction::Activate {
        instance,
        rate: RATE,
        max_frames: BLOCK,
    })
    .unwrap();
    host.execute(InstanceAction::StartProcessing { instance }).unwrap();
    (instance, host.sound(instance, RATE as f32).unwrap())
}

/// One block of `level` on both channels; the left channel's last sample.
fn block(rig: &mut Rig, sound: &mut dyn Processor, n: u64, level: f32) -> f32 {
    rig.clear_inputs(BLOCK);
    let input = rig.input::<Audio>(0).unwrap();
    input.channel_mut(0).fill(level);
    input.channel_mut(1).fill(level);
    rig.run(sound, &Block::new(n * u64::from(BLOCK), BLOCK, SampleRate::constant(RATE)));
    rig.output::<Audio>(0).unwrap().channel(0)[BLOCK as usize - 1]
}

#[cfg(unix)]
#[test]
#[ignore = "integration: a real sandboxed plug-in child process (sandboxed-plugin) and the test plug-ins, built in this workspace"]
fn a_clap_plugin_plays_in_its_child_and_a_kill_mid_play_leaves_its_slot_dry() {
    let host = sandbox();
    let (instance, mut sound) = running(&host);
    let gain = host.parameters(instance).unwrap()[0].clone();
    host.set_value(instance, gain.id.clone(), gain.normalize(-12.0)).unwrap();
    assert_eq!(host.instance(instance).unwrap().latency, Latency(sound::DELAY));
    assert_eq!(sound.latency(), sound::DELAY);
    let mut rig = Rig::new(
        &*sound,
        &Buffers {
            max_frames: BLOCK,
            channels: 2,
            events: 64,
        },
    );
    // Its sound: the input at -12 dB (a block may pass dry while the child
    // warms up: it's not the engine's to wait for).
    let wet = 0.5 * sound::gain_factor(-12.0, false);
    let mut n = 0;
    while block(&mut rig, &mut *sound, n, 0.5) != wet {
        n += 1;
        assert!(n < 20_000, "the plug-in's sound never came back");
    }

    let pid = host.process_id(instance).unwrap().expect("a process");
    let killed = Command::new("kill").args(["-9", &pid.to_string()]).status().unwrap();
    assert!(killed.success());
    let started = Instant::now();
    let why = loop {
        block(&mut rig, &mut *sound, n, 0.5);
        n += 1;
        if let Lifecycle::Crashed { why } = host.instance(instance).unwrap().lifecycle {
            break why;
        }
        assert!(started.elapsed() < Duration::from_secs(10), "the kill was never seen");
    };
    assert!(why.contains("signal 9"), "{why}");
    let started = Instant::now();
    for _ in 0..100 {
        assert_eq!(block(&mut rig, &mut *sound, n, 0.5), 0.5, "dry, as if bypassed");
        n += 1;
    }
    assert!(started.elapsed() < Duration::from_millis(500), "no block waited for the dead child");
    let started = Instant::now();
    while !matches!(host.health(gain_delay()), Health::Crashing { crashes: 1, .. }) {
        assert!(started.elapsed() < Duration::from_secs(10), "the crash never reached its health");
        std::thread::yield_now();
    }
}
