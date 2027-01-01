//! A track's MIDI out (REAPER's `I_MIDIHWOUT`): a MIDI item's note leaves
//! by the output its strip names (the n-th the computer lists), moved to
//! the channel it says, and reaches a synth plugged into a computer made
//! here (`midi_ports::fake`). The ports are stepped by the test's clock, so
//! nothing is waited for.

use super::studio_parts;
use std::sync::{Arc, Mutex};

use crate::{Config, Output};
use midi_conventions::TRIGGER_LENGTH;
use midi_device::{Direction, MidiDevice, MidiDeviceAction};
use midi_item::{MidiItem, Note, NoteId};
use midi_ports::{Clock, fake::Computer};
use mixer::{MidiOutput, MixerAction};
use project::{Project, ProjectAction};
use track::{Track, TrackAction, TrackId};
use transport::{Transport, TransportAction};

#[test]
fn a_tracks_midi_leaves_by_the_output_its_strip_names_on_its_channel() {
    let clock = Clock::manual(0);
    let computer = Computer::new();
    let ports = Arc::new(computer.stepped("studio engine tests", clock.clone()).unwrap());
    let heard = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let keep = heard.clone();
    // Another output before it: the strip names the second.
    let _other = computer.destination("studio test synth", "Other", |bytes| panic!("not this track's output: {bytes:?}"));
    let _synth = computer.destination("studio test synth", "Synth", move |bytes| keep.lock().unwrap().push(bytes.to_vec()));
    let listed = ports.state();
    let outputs: Vec<_> = listed.ports.iter().filter(|port| port.direction == Direction::Output).collect();
    let device = outputs.iter().position(|port| port.name == "Synth").expect("the synth is listed");
    ports
        .execute(MidiDeviceAction::EnableOutput {
            port: outputs[device].id.clone(),
            enabled: true,
        })
        .unwrap();

    let engine = studio_parts::start(Config {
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
                port: None,
            }),
        ])
        .unwrap();
    engine.transport.execute(TransportAction::Play).unwrap();
    let mut samples = Vec::new();
    engine.render_into(512, &mut samples).unwrap();

    clock.set(1_000_000);
    assert!(ports.send_due().is_some_and(|sent| sent >= 1), "the note was queued to leave");
    assert_eq!(heard.lock().unwrap()[0], [0x92, 60, 100], "note on, moved to channel 3");
}

/// A patch change on a track whose MIDI leaves by an output, with nothing
/// else on it: the bank and program the track names for that sound reach the
/// hardware at the item's start.
#[test]
fn a_patch_change_reaches_hardware_as_the_program_its_track_names() {
    let clock = Clock::manual(0);
    let computer = Computer::new();
    let ports = Arc::new(computer.stepped("studio engine tests", clock.clone()).unwrap());
    let heard = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let keep = heard.clone();
    let _amp = computer.destination("studio test amp", "Amp", move |bytes| keep.lock().unwrap().push(bytes.to_vec()));
    let listed = ports.state();
    let outputs: Vec<_> = listed.ports.iter().filter(|port| port.direction == Direction::Output).collect();
    let device = outputs.iter().position(|port| port.name == "Amp").expect("the amp is listed");
    ports
        .execute(MidiDeviceAction::EnableOutput {
            port: outputs[device].id.clone(),
            enabled: true,
        })
        .unwrap();
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .unwrap();
    engine.open_midi(ports.clone());
    let map = note_map::NoteMap {
        programs: vec![note_map::ProgramName {
            name: "Chorus".into(),
            program: 40,
            bank: Some(261),
            ..note_map::ProgramName::default()
        }],
        ..note_map::NoteMap::default()
    };
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Guitar"),
            }
            .into(),
            note_map::NoteMapAction::SetNoteNames {
                owner: note_map::MapOwner::Track(TrackId(1)),
                map,
            }
            .into(),
            item::ItemAction::AddItem {
                item: patch_change::PatchChange::of("Chorus").item(item::ItemId(1), TrackId(1), 0.0, 1.0),
            }
            .into(),
            ProjectAction::Mixer(MixerAction::SetMidiOutput {
                id: TrackId(1),
                output: Some(MidiOutput {
                    device: u8::try_from(device).unwrap(),
                    channel: Some(3),
                }),
                port: None,
            }),
        ])
        .unwrap();
    engine.transport.execute(TransportAction::Play).unwrap();
    engine.render_into(512, &mut Vec::new()).unwrap();
    clock.set(1_000_000);
    ports.send_due();
    let heard: Vec<u8> = heard.lock().unwrap().concat();
    assert_eq!(
        heard,
        [0xb2, 0, 2, 0xb2, 32, 5, 0xc2, 40],
        "the bank, then the program, on channel 3"
    );
}
