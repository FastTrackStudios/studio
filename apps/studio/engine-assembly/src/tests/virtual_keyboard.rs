//! The virtual keyboard is a MIDI input like a device: notes played into
//! it with `midi_device.virtual_note` (the action a play surface and an
//! agent send) are heard through an armed synth track whose input is the
//! keyboard, and recorded into a MIDI take on the frames the ports'
//! stamping rule gives. A track taking another channel of the keyboard
//! hears and records none of them.
//!
//! The ports' clock is the test's, so where the notes land is worked out,
//! not timed; the computer is one made here, with no device plugged in.

use super::studio_parts;
use std::sync::Arc;

use crate::{Config, Engine, Output};
use midi_device::MidiDevice as _;
use midi_item::MidiItem;
use midi_ports::{Clock, fake::Computer};
use mixer::{Input, MixerAction, Monitoring};
use project::{Project, ProjectAction};
use recording::RecorderAction;
use track::{Track, TrackAction, TrackId};
use transport::{Transport, TransportAction};

const BLOCK: u32 = 512;

fn block(engine: &Engine) -> Vec<f32> {
    let mut samples = Vec::new();
    engine.render_into(u64::from(BLOCK), &mut samples).unwrap();
    samples.into_iter().step_by(2).collect()
}

/// Block `id` running the built-in synth.
fn synth(id: u64) -> signal::Block {
    let processor = plugin_host::PluginId::parse("fts:synth").expect("format:id");
    let mut block = signal::Block::new(id.to_string(), signal::BlockKind::from_processor(&processor, String::new()));
    block.name = "fts:synth".into();
    block
}

/// Track `id`, a synth on it, its input the virtual keyboard on `channel`
/// (every one when none), armed and monitored on auto.
fn keyboard_track(id: u64, channel: Option<u8>) -> Vec<ProjectAction> {
    let track = TrackId(id);
    let block = signal::ChainAction::AddBlock {
        layer: signal::MAIN.into(),
        block: synth(id * 10),
        at: None,
    };
    vec![
        TrackAction::AddTrack {
            track: Track::new(track, "Keys"),
        }
        .into(),
        ProjectAction::Effects(effect_chains::EffectsAction {
            owner: effect_chains::Owner::Track(track),
            action: block,
        }),
        ProjectAction::Mixer(MixerAction::SetInput {
            id: track,
            input: Some(Input::Midi {
                device: Some(mixer::VIRTUAL_KEYBOARD),
                channel,
            }),
            port: None,
        }),
        ProjectAction::Mixer(MixerAction::SetMonitoring {
            id: track,
            monitoring: Monitoring::Auto,
        }),
        ProjectAction::Mixer(MixerAction::SetRecordArm { id: track, armed: true }),
    ]
}

/// A note into the keyboard, as `session do` sends it.
fn play(engine: &Engine, note: u8, on: bool) {
    let body: action_call::Value = serde_json::from_value(serde_json::json!({
        "action": "midi_device.virtual_note", "note": note, "velocity": 100, "channel": 1, "on": on,
    }))
    .unwrap();
    engine
        .run(actions::Request {
            by: session::Author::LOCAL,
            action: actions::Action::from_value(body).unwrap(),
        })
        .expect("played");
}

#[test]
fn notes_played_into_the_virtual_keyboard_are_heard_and_recorded_on_an_armed_track() {
    let folder = tempfile::tempdir().unwrap();
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: BLOCK,
        ..Config::default()
    })
    .unwrap();
    engine.new_session(folder.path()).unwrap();
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    let clock = Clock::manual(0);
    let ports = Arc::new(Computer::new().ports("studio keyboard tests", clock.clone()).unwrap());
    assert!(
        ports
            .state()
            .port(&midi_device::PortId(midi_device::VIRTUAL_KEYBOARD.into()))
            .is_some(),
        "the keyboard is listed with the ports"
    );
    engine.open_midi(ports.clone());
    engine
        .project
        .execute_all(keyboard_track(1, None).into_iter().chain(keyboard_track(2, Some(2))).collect())
        .unwrap();
    engine.run_recorder(RecorderAction::StartRecording, session::Author::LOCAL).unwrap();

    // Block 0 (frames 0 to 512) rendered at 1 ms. Middle C at 3.5 ms: in
    // the window that opened at 1 ms, 2.5 ms on, so 120 frames into block
    // 1: device frame 632.
    clock.set(1_000);
    assert!(block(&engine).iter().all(|sample| *sample == 0.0));
    clock.set(3_500);
    play(&engine, 60, true);
    clock.set(11_000);
    let heard: Vec<f32> = (0..4).flat_map(|_| block(&engine)).collect();
    assert!(heard.iter().any(|sample| *sample != 0.0), "heard through its synth while recording");
    // The note-off 10 ms on: frame 2,680.
    clock.set(13_500);
    play(&engine, 60, false);
    clock.set(21_000);
    for _ in 0..4 {
        block(&engine);
    }
    engine.run_recorder(RecorderAction::StopRecording, session::Author::LOCAL).unwrap();

    let state = engine.project.state();
    let notes = |track: u64| -> Vec<(u8, i64, i64)> {
        state
            .items
            .on(TrackId(track))
            .filter_map(MidiItem::of)
            .flat_map(|content| {
                content
                    .notes
                    .values()
                    .map(|note| (note.pitch, note.start, note.length))
                    .collect::<Vec<_>>()
            })
            .collect()
    };
    // At 120 bpm a frame is 0.04 ticks: 632 is tick 25.28, 2,680 is 107.2.
    assert_eq!(notes(1), [(60, 25, 82)], "the keyboard's note, on its stamped frames");
    assert_eq!(notes(2), [], "channel 2 of the keyboard took none of channel 1's");
}

#[test]
fn a_note_with_the_ports_shut_or_out_of_range_is_refused() {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: BLOCK,
        ..Config::default()
    })
    .unwrap();
    let note = |channel: u8| {
        actions::Action::MidiDevice(midi_device::MidiDeviceAction::VirtualNote {
            note: 60,
            velocity: 100,
            channel,
            on: true,
        })
    };
    let refused = engine.run(actions::Request {
        by: session::Author::LOCAL,
        action: note(1),
    });
    assert!(
        matches!(
            refused,
            Err(actions::Refusal::MidiDevice(midi_device::MidiDeviceError::Driver { .. }))
        ),
        "no ports, nothing to play into: {refused:?}"
    );
    engine.open_midi(Arc::new(Computer::new().ports("studio keyboard tests", Clock::manual(0)).unwrap()));
    let refused = engine.run(actions::Request {
        by: session::Author::LOCAL,
        action: note(17),
    });
    assert!(
        matches!(
            refused,
            Err(actions::Refusal::MidiDevice(midi_device::MidiDeviceError::BadChannel {
                channel: 17
            }))
        ),
        "{refused:?}"
    );
}
