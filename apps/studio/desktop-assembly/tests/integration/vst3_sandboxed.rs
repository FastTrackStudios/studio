//! A VST3 plug-in through Studio's hosting, as a Signal chain's block
//! resolves it (`effect_making::Hosting`): found by the scan out of
//! process, made in a sandbox of its own (a mix's default), heard through
//! the graph's processor, and killed mid-play: its slot passes dry and the
//! instance reads crashed.

use std::{
    process::Command,
    time::{Duration, Instant},
};

use audio::Audio;
use plugin_host::{Format, InstanceAction, Lifecycle, PluginHost as _, PluginId};
use processor::{Format as Buffers, Rig};
use test_plugins::sound;
use time::{Block, SampleRate};

const RATE: u32 = 48_000;
const BLOCK: u32 = 256;

fn hosting() -> effect_making::Hosting {
    // The helper beside the tests, where Studio looks for it.
    test_plugins::binary("sandboxed-plugin", "sandboxed-plugin");
    let clap = clap_host::ClapHost::new(clap_host::Setup::default());
    studio_assembly::effects::routed(
        &clap,
        vec![test_plugins::vst3().folder.clone()],
        None,
        effect_making::Rendering::Live,
        false,
    )
}

/// This process's children running `sandboxed-plugin serve`.
fn sandboxed_children() -> Vec<u32> {
    let listed = Command::new("pgrep")
        .args(["-P", &std::process::id().to_string(), "-f", "sandboxed-plugin serve"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&listed.stdout)
        .lines()
        .filter_map(|line| line.trim().parse().ok())
        .collect()
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "integration: a real sandboxed plug-in child process and the VST3 test plug-in, built in this workspace"]
fn a_vst3_plays_sandboxed_through_studios_hosting_and_a_kill_leaves_its_slot_dry() {
    let hosting = hosting();
    let host = &hosting.host;
    let id = PluginId::new(Format::Vst3, test_plugins::VST3_GAIN_DELAY);
    assert_eq!(host.describe(id.clone()).unwrap().name, "FTS Test VST3 Gain Delay");
    let before = sandboxed_children();
    let instance = host.instantiate(id.clone()).unwrap();
    let children: Vec<u32> = sandboxed_children().into_iter().filter(|child| !before.contains(child)).collect();
    assert_eq!(children.len(), 1, "a mix sandboxes it: one child for it");
    let gain = host.parameters(instance).unwrap()[0].id.clone();
    let minus_twelve = host.text_value(instance, gain.clone(), "-12 dB".into()).unwrap();
    host.set_value(instance, gain, minus_twelve).unwrap();
    host.execute(InstanceAction::Activate {
        instance,
        rate: RATE,
        max_frames: BLOCK,
    })
    .unwrap();
    host.execute(InstanceAction::StartProcessing { instance }).unwrap();
    let mut sound = (hosting.sound)(instance, RATE as f32, effect_making::Rendering::Live).unwrap();
    assert_eq!(sound.latency(), sound::DELAY);
    let mut rig = Rig::new(
        &*sound,
        &Buffers {
            max_frames: BLOCK,
            channels: 2,
            events: 64,
        },
    );
    let mut block = |n: u64| {
        rig.clear_inputs(BLOCK);
        let input = rig.input::<Audio>(0).unwrap();
        input.channel_mut(0).fill(0.5);
        input.channel_mut(1).fill(0.5);
        rig.run(&mut *sound, &Block::new(n * u64::from(BLOCK), BLOCK, SampleRate::constant(RATE)));
        rig.output::<Audio>(0).unwrap().channel(0)[BLOCK as usize - 1]
    };
    let wet = 0.5 * sound::gain_factor(-12.0, false);
    let mut n = 0;
    while (block(n) - wet).abs() > 1e-5 {
        n += 1;
        assert!(n < 20_000, "its sound never came back from its child");
    }
    assert!(
        Command::new("kill")
            .args(["-9", &children[0].to_string()])
            .status()
            .unwrap()
            .success()
    );
    let started = Instant::now();
    while !matches!(host.instance(instance).unwrap().lifecycle, Lifecycle::Crashed { .. }) {
        block(n);
        n += 1;
        assert!(started.elapsed() < Duration::from_secs(10), "the kill was never seen");
    }
    for _ in 0..50 {
        assert_eq!(block(n), 0.5, "dry, the show going on");
        n += 1;
    }
}
