//! A track's MIDI out (REAPER's `I_MIDIHWOUT`): a MIDI item's note leaves
//! by the output its strip names (the n-th the computer lists), moved to
//! the channel it says, and reaches a virtual port (the computer's own,
//! CoreMIDI or ALSA). The ports are stepped by the test's clock, so only
//! the port's own delivery (midir's thread) is waited for. Windows can't
//! make virtual ports.
#![cfg(unix)]

use std::sync::{Arc, Mutex};

use midi_conventions::TRIGGER_LENGTH;
use midi_device::{Direction, MidiDevice, MidiDeviceAction};
use midi_item::{MidiItem, Note, NoteId};
use midi_ports::{Clock, MidiPorts};
use midir::os::unix::VirtualInput;
use mixer::{MidiOutput, MixerAction};
use project::{Project, ProjectAction};
use studio_engine::{Config, Output};
use track::{Track, TrackAction, TrackId};
use transport::{Transport, TransportAction};

#[test]
fn a_tracks_midi_leaves_by_the_output_its_strip_names_on_its_channel() {
    let clock = Clock::manual(0);
    let ports = Arc::new(MidiPorts::stepped("studio engine tests", clock.clone()).expect("the MIDI driver answers"));
    let name = format!("studio-engine-out-{} Synth", std::process::id());
    let heard = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let keep = heard.clone();
    let _synth = midir::MidiInput::new("studio test synth")
        .unwrap()
        .create_virtual(&name, move |_, bytes, _| keep.lock().unwrap().push(bytes.to_vec()), ())
        .expect("a virtual destination");
    let listed = ports.state();
    let outputs: Vec<_> = listed.ports.iter().filter(|port| port.direction == Direction::Output).collect();
    let device = outputs.iter().position(|port| port.name == name).expect("the synth is listed");
    ports
        .execute(MidiDeviceAction::EnableOutput {
            port: outputs[device].id.clone(),
            enabled: true,
        })
        .unwrap();

    let engine = studio_engine::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .unwrap();
    engine.open_midi(ports.clone());
    let mut content = MidiItem::new();
    content.notes.insert(NoteId(0), Note::new(0, TRIGGER_LENGTH, 60, 100));
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Keys"),
            }
            .into(),
            item::ItemAction::AddItem {
                item: content.item(item::ItemId(1), TrackId(1), 0.0, 1.0),
            }
            .into(),
            ProjectAction::Mixer(MixerAction::SetMidiOutput {
                id: TrackId(1),
                output: Some(MidiOutput {
                    device: u8::try_from(device).unwrap(),
                    channel: Some(3),
                }),
            }),
        ])
        .unwrap();
    engine.transport.execute(TransportAction::Play).unwrap();
    let mut samples = Vec::new();
    engine.render_into(512, &mut samples).unwrap();

    clock.set(1_000_000);
    assert!(ports.send_due().is_some_and(|sent| sent >= 1), "the note was queued to leave");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while heard.lock().unwrap().is_empty() {
        assert!(std::time::Instant::now() < deadline, "the note didn't reach the synth");
        std::thread::yield_now();
    }
    assert_eq!(heard.lock().unwrap()[0], [0x92, 60, 100], "note on, moved to channel 3");
}
