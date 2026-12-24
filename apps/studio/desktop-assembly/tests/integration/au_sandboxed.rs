//! An Audio Unit through Studio's hosting, as a Signal chain's block
//! resolves it (`effect_making::Hosting`): Apple's AUDelay (on every Mac),
//! made in a sandbox of its own (a mix's default), heard through the
//! graph's processor, and killed mid-play: its slot passes dry and the
//! instance reads crashed.

#[cfg(target_os = "macos")]
#[test]
#[ignore = "integration: a real sandboxed plug-in child process and Apple's AUDelay (macOS only)"]
fn an_au_plays_sandboxed_through_studios_hosting_and_a_kill_leaves_its_slot_dry() {
    use std::{
        process::Command,
        time::{Duration, Instant},
    };

    use audio::Audio;
    use parameters::Normalized;
    use plugin_host::{Format, InstanceAction, Lifecycle, PluginHost as _, PluginId};
    use processor::{Format as Buffers, Rig};
    use time::{Block, SampleRate};

    const RATE: u32 = 48_000;
    const BLOCK: u32 = 256;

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

    // The helper beside the tests, where Studio looks for it.
    test_plugins::binary("sandboxed-plugin", "sandboxed-plugin");
    let clap = clap_host::ClapHost::new(clap_host::Setup::default());
    let hosting = studio_assembly::effects::routed(&clap, Vec::new(), None, effect_making::Rendering::Live, false);
    let host = &hosting.host;
    let id = PluginId::new(Format::Au, "aufx.dely.appl");
    assert!(host.describe(id.clone()).unwrap().name.contains("AUDelay"));
    let before = sandboxed_children();
    let instance = host.instantiate(id).unwrap();
    let children: Vec<u32> = sandboxed_children().into_iter().filter(|child| !before.contains(child)).collect();
    assert_eq!(children.len(), 1, "a mix sandboxes it: one child for it");
    // Fully wet: what comes out is the delay's alone (its echo, a second on).
    let parameters = host.parameters(instance).unwrap();
    let mix = parameters
        .iter()
        .find(|parameter| parameter.name.to_lowercase().contains("dry"))
        .expect("a dry/wet mix")
        .id
        .clone();
    host.set_value(instance, mix, Normalized::new(1.0)).unwrap();
    host.execute(InstanceAction::Activate {
        instance,
        rate: RATE,
        max_frames: BLOCK,
    })
    .unwrap();
    host.execute(InstanceAction::StartProcessing { instance }).unwrap();
    let mut sound = (hosting.sound)(instance, RATE as f32, effect_making::Rendering::Live).unwrap();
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
    // Its child's sound: silence (the delay empty, which a dry slot never
    // is), then the echo.
    let (mut silence, mut n) = (false, 0);
    loop {
        let heard = block(n);
        n += 1;
        silence |= heard.abs() < 1e-4;
        if silence && heard > 0.1 {
            break;
        }
        assert!(n < 2_000, "its sound never came back from its child (last heard {heard})");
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
