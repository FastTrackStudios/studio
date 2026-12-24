//! FastTrackStudio's CLAP extensions across the sandbox, with the real
//! child program and the timeline test plug-in: the timeline the engine
//! gives reaches the plug-in in its child, its revision moves there, the
//! plug-in's calls of the engine's actions come back across the pipes, and
//! its claim of the timeline's playback reaches the engine.

use std::{sync::Arc, time::Duration};

use audio::Audio;
use clap_extensions::{ExtError, host::HostActions};
use clap_host::ClapHost;
use plugin_audio::PluginSound;
use plugin_host::{Format, InstanceAction, PluginHost, PluginId, TimelineFeed, TimelineNote, TrackTimeline};
use plugin_sandbox::{SandboxHost, Setup, Wait, launch::Program};
use processor::{Format as Buffers, Processor, Rig};
use time::{Block, SampleRate};

const RATE: u32 = 48_000;
const BLOCK: u32 = 256;

/// The engine's actions, as far as this test needs: `echo` gives back what
/// it was given.
struct Echo;

impl HostActions for Echo {
    fn list(&self) -> Result<String, ExtError> {
        Ok(r#"[{"id": "echo", "description": "what it was given"}]"#.into())
    }

    fn describe(&self, id: &str) -> Result<String, ExtError> {
        Err(ExtError::NotFound(id.into()))
    }

    fn run(&self, id: &str, args_json: &str) -> Result<String, ExtError> {
        if id == "echo" {
            Ok(args_json.into())
        } else {
            Err(ExtError::NotFound(id.into()))
        }
    }
}

fn sandbox() -> SandboxHost {
    let catalog = ClapHost::new(clap_host::Setup {
        folders: vec![test_plugins::bundles().reading.clone()],
        helper: Some(test_plugins::binary("clap-host", "clap-scan")),
        editors: clap_host::main_thread::Editors::default(),
        actions: None,
        offline: false,
    });
    SandboxHost::new(Setup {
        launch: Arc::new(Program {
            program: test_plugins::binary("sandboxed-plugin", "sandboxed-plugin"),
            offline: false,
        }),
        catalog: Arc::new(catalog),
        wait: Wait::Offline,
        answer_within: Duration::from_secs(20),
        regions: std::env::temp_dir(),
        most_processes: plugin_sandbox::MOST_PROCESSES,
        actions: Some(Arc::new(Echo)),
    })
}

fn notes(count: usize) -> TrackTimeline {
    TrackTimeline {
        end_qn: count as f64,
        notes: (0..count)
            .map(|n| TimelineNote {
                start_qn: n as f64,
                end_qn: n as f64 + 0.5,
                channel: 0,
                key: 60,
                velocity: 100,
                release_velocity: 64,
                ..TimelineNote::default()
            })
            .collect(),
        ..TrackTimeline::default()
    }
}

/// One block: what the plug-in wrote (notes read plus 100 times the echo,
/// revision now).
fn block(rig: &mut Rig, sound: &mut dyn Processor, n: u64) -> (f32, f32) {
    rig.clear_inputs(BLOCK);
    rig.run(sound, &Block::new(n * u64::from(BLOCK), BLOCK, SampleRate::constant(RATE)));
    let out = rig.output::<Audio>(0).unwrap();
    (out.channel(0)[0], out.channel(1)[0])
}

#[test]
#[ignore = "integration: a real sandboxed plug-in child process (sandboxed-plugin) and the test plug-ins, built in this workspace"]
fn a_sandboxed_plugin_reads_its_timeline_calls_the_engine_and_claims_its_playback() {
    let host = sandbox();
    let instance = host.instantiate(PluginId::new(Format::Clap, test_plugins::TIMELINE)).unwrap();
    host.set_timeline(instance, Some(notes(3))).unwrap();
    host.execute(InstanceAction::Activate {
        instance,
        rate: RATE,
        max_frames: BLOCK,
    })
    .unwrap();
    host.execute(InstanceAction::StartProcessing { instance }).unwrap();
    assert!(host.playback_claimed(instance).unwrap(), "the claim crossed back");
    let mut sound = host.sound(instance, RATE as f32).unwrap();
    let mut rig = Rig::new(
        &*sound,
        &Buffers {
            max_frames: BLOCK,
            channels: 2,
            events: 16,
        },
    );
    assert_eq!(block(&mut rig, &mut *sound, 0), (703.0, 1.0), "3 notes, the echo of 7, revision 1");
    host.set_timeline(instance, Some(notes(4))).unwrap();
    assert_eq!(block(&mut rig, &mut *sound, 1).1, 2.0, "a new timeline's revision, in the child");
    host.release(instance).unwrap();
}
