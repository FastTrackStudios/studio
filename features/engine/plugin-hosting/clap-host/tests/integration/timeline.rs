//! FastTrackStudio's `host-timeline/1`, offered by the CLAP host and read by
//! the test plug-in built in this workspace: the timeline it was given, its
//! revision moving with every different one, and the claim of its playback
//! kept for the engine.

use ::audio::Audio;
use clap_host::{ClapHost, Setup};
use plugin_host::{Format, InstanceAction, PluginHost, PluginId, TempoPoint, TimelineFeed, TimelineNote, TrackTimeline};
use processor::{Format as Buffers, Processor, Rig};
use time::{Block, SampleRate};

const RATE: u32 = 48_000;
const BLOCK: u32 = 256;

fn host() -> ClapHost {
    ClapHost::new(Setup {
        folders: vec![test_plugins::bundles().reading.clone()],
        helper: Some(std::path::PathBuf::from(env!("CARGO_BIN_EXE_clap-scan"))),
        editors: clap_host::main_thread::Editors::default(),
        actions: None,
        offline: false,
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
                key: 60 + n as u8,
                velocity: 100,
                release_velocity: 64,
                ..TimelineNote::default()
            })
            .collect(),
        controls: Vec::new(),
        tempo: vec![TempoPoint {
            qn: 0.0,
            seconds: 0.0,
            bpm: 120.0,
            numerator: 4,
            denominator: 4,
            ramp: false,
        }],
        ..TrackTimeline::default()
    }
}

/// One block: what the plug-in wrote (notes read, revision now).
fn block(rig: &mut Rig, sound: &mut dyn Processor, n: u64) -> (f32, f32) {
    rig.clear_inputs(BLOCK);
    rig.run(sound, &Block::new(n * u64::from(BLOCK), BLOCK, SampleRate::constant(RATE)));
    let out = rig.output::<Audio>(0).unwrap();
    (out.channel(0)[0], out.channel(1)[0])
}

#[test]
fn a_plugin_reads_the_timeline_it_was_given_and_claims_its_playback() {
    let host = host();
    let instance = host.instantiate(PluginId::new(Format::Clap, test_plugins::TIMELINE)).unwrap();
    host.set_timeline(instance, Some(notes(3))).unwrap();
    assert!(!host.playback_claimed(instance).unwrap(), "not yet");
    host.execute(InstanceAction::Activate {
        instance,
        rate: RATE,
        max_frames: BLOCK,
    })
    .unwrap();
    host.execute(InstanceAction::StartProcessing { instance }).unwrap();
    assert!(host.playback_claimed(instance).unwrap(), "claimed as it activated");
    let mut sound = host.processor(instance).unwrap();
    let mut rig = Rig::new(
        &*sound,
        &Buffers {
            max_frames: BLOCK,
            channels: 2,
            events: 16,
        },
    );
    assert_eq!(block(&mut rig, &mut *sound, 0), (3.0, 1.0), "three notes, revision 1");
    host.set_timeline(instance, Some(notes(3))).unwrap();
    assert_eq!(block(&mut rig, &mut *sound, 1).1, 1.0, "the same timeline moves nothing");
    host.set_timeline(instance, Some(notes(5))).unwrap();
    assert_eq!(block(&mut rig, &mut *sound, 2).1, 2.0, "another moves the revision");
    host.set_timeline(instance, None).unwrap();
    assert_eq!(block(&mut rig, &mut *sound, 3).1, 0.0, "no timeline: revision 0");
}
