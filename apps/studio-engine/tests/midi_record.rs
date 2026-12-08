//! MIDI from a port is recorded and heard: a virtual keyboard (the
//! computer's own virtual port, CoreMIDI or ALSA: no hardware) plays into
//! an armed synth track while recording. The notes become a MIDI take on
//! the frames the ports' stamping rule gives (the clock is the test's, so
//! where they land is worked out, not timed), and the track hears them
//! through its synth meanwhile (monitoring on auto: heard while
//! recording). A note from another port isn't the track's. Windows can't
//! make virtual ports.
#![cfg(unix)]

use std::sync::Arc;

use midi_device::{Direction, MidiDevice, MidiDeviceAction};
use midi_item::MidiItem;
use midi_ports::{Clock, MidiPorts};
use midir::os::unix::VirtualOutput;
use mixer::{Input, MixerAction, Monitoring};
use project::{Project, ProjectAction};
use recording::RecorderAction;
use studio_engine::{Config, Engine, Output};
use track::{Track, TrackAction, TrackId};
use transport::{Transport, TransportAction};

const BLOCK: u32 = 512;

/// A virtual keyboard named `name`, enabled on `ports`; its device number.
fn keyboard(ports: &MidiPorts, name: &str) -> (midir::MidiOutputConnection, u8) {
    let keyboard = midir::MidiOutput::new("studio test keyboard")
        .unwrap()
        .create_virtual(name)
        .expect("a virtual source");
    ports.rescan().unwrap();
    let listed = ports.state();
    let inputs: Vec<_> = listed.ports.iter().filter(|port| port.direction == Direction::Input).collect();
    let device = inputs.iter().position(|port| port.name == name).expect("the keyboard is listed");
    ports
        .execute(MidiDeviceAction::EnableInput {
            port: inputs[device].id.clone(),
            enabled: true,
        })
        .unwrap();
    (keyboard, u8::try_from(device).unwrap())
}

fn block(engine: &Engine) -> Vec<f32> {
    let mut samples = Vec::new();
    engine.render_into(u64::from(BLOCK), &mut samples).unwrap();
    samples.into_iter().step_by(2).collect()
}

/// Wait (bounded) until the ports have taken in `count` messages.
fn arrived(ports: &MidiPorts, count: u64) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while ports.arrived() < count {
        assert!(std::time::Instant::now() < deadline, "the message didn't arrive");
        std::thread::yield_now();
    }
}

/// Block `id` running `effect` (`fts:synth`, `clap:…`), called `name`.
fn effect_block(id: u64, effect: &str, name: &str) -> signal::Block {
    let processor = plugin_host::PluginId::parse(effect).expect("format:id");
    let mut block = signal::Block::new(id.to_string(), signal::BlockKind::from_processor(&processor, String::new()));
    block.name = name.into();
    block
}

/// `block` added at the end of `owner`'s chain.
fn add_block(owner: effect_chains::Owner, block: signal::Block) -> ProjectAction {
    let action = signal::ChainAction::AddBlock {
        layer: signal::MAIN.into(),
        block,
        at: None,
    };
    ProjectAction::Effects(effect_chains::EffectsAction { owner, action })
}

#[test]
fn notes_played_on_a_port_while_recording_become_a_midi_take_on_their_stamped_frames_and_are_heard() {
    let folder = tempfile::tempdir().unwrap();
    let engine = studio_engine::start(Config {
        output: Output::Offline,
        block_frames: BLOCK,
        ..Config::default()
    })
    .unwrap();
    engine.new_session(folder.path()).unwrap();
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    let clock = Clock::manual(0);
    let ports = Arc::new(MidiPorts::new("studio record tests", clock.clone()).expect("the MIDI driver answers"));
    let id = format!("studio-record-test-{}", std::process::id());
    let (mut keys, device) = keyboard(&ports, &format!("{id} Keys"));
    let (mut other, _) = keyboard(&ports, &format!("{id} Pads"));
    engine.open_midi(ports.clone());
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Keys"),
            }
            .into(),
            add_block(effect_chains::Owner::Track(TrackId(1)), effect_block(10, "fts:synth", "fts:synth")),
            ProjectAction::Mixer(MixerAction::SetInput {
                id: TrackId(1),
                input: Some(Input::Midi {
                    device: Some(device),
                    channel: None,
                }),
            }),
            ProjectAction::Mixer(MixerAction::SetMonitoring {
                id: TrackId(1),
                monitoring: Monitoring::Auto,
            }),
            ProjectAction::Mixer(MixerAction::SetRecordArm {
                id: TrackId(1),
                armed: true,
            }),
        ])
        .unwrap();
    engine.run_recorder(RecorderAction::StartRecording, session::Author::LOCAL).unwrap();

    // Block 0 (frames 0 to 512) rendered at 1 ms. Middle C at 3.5 ms, and
    // a note on the other port: in the window that opened at 1 ms, 2.5 ms
    // on, so 120 frames into block 1: device frame 632.
    clock.set(1_000);
    assert!(block(&engine).iter().all(|sample| *sample == 0.0));
    clock.set(3_500);
    keys.send(&[0x90, 60, 100]).unwrap();
    other.send(&[0x90, 67, 100]).unwrap();
    arrived(&ports, 2);
    clock.set(11_000);
    let heard: Vec<f32> = (0..4).flat_map(|_| block(&engine)).collect();
    assert!(heard.iter().any(|sample| *sample != 0.0), "heard through its synth while recording");
    // The note-off 10 ms on: frame 632 + 480 = 1,112 of the window after
    // block 4 (rendered by 21 ms), 120 frames into block 5: frame 2,680.
    clock.set(13_500);
    keys.send(&[0x80, 60, 0]).unwrap();
    arrived(&ports, 3);
    clock.set(21_000);
    for _ in 0..4 {
        block(&engine);
    }
    engine.run_recorder(RecorderAction::StopRecording, session::Author::LOCAL).unwrap();

    let state = engine.project.state();
    let take = state.items.on(TrackId(1)).next().expect("a MIDI take");
    let content = MidiItem::of(take).unwrap();
    let notes: Vec<(u8, i64, i64)> = content.notes.values().map(|note| (note.pitch, note.start, note.length)).collect();
    // At 120 bpm a frame is 1920/48000 = 0.04 ticks: 632 is tick 25.28,
    // 2,680 is tick 107.2.
    assert_eq!(notes, [(60, 25, 82)], "only this port's note, on its stamped frames");
}
