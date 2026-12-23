//! A track keeps its MIDI device, not a place in the list (#1633): saved
//! with its keyboard listed first and opened with it listed second, or
//! after a replug, it hears, records and plays into the same device. One
//! that isn't there is missing: never another keyboard in its place. A
//! session with a number alone opens to the device at that number.
//!
//! The computers are made here (`midi_ports::fake`) and the ports' clock is
//! the test's: nothing is waited for.

use super::studio_parts;
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::{Config, Engine, Output};
use midi_device::{Direction, MidiDevice as _, MidiDeviceAction};
use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER};
use midi_ports::{
    Clock, MidiPorts,
    fake::{Computer, Source},
};
use mixer::{Input, MidiOutput, MidiPort, MixerAction, Monitoring};
use project::{Project as _, ProjectAction};
use recording::RecorderAction;
use serde_json::json;
use track::{Track, TrackAction, TrackId};
use transport::{Transport as _, TransportAction};

const BLOCK: u32 = 512;
const TRACK: TrackId = TrackId(1);

/// An engine on a computer of its own, its MIDI ports open.
struct Studio {
    engine: Engine,
    computer: Computer,
    ports: Arc<MidiPorts>,
    clock: Clock,
    /// The test's time, µs.
    now: u64,
}

impl Studio {
    /// A studio whose computer has `keyboards` plugged in, in that order,
    /// every one turned on; and each to play.
    fn with<const N: usize>(keyboards: [&str; N]) -> (Studio, [Source; N]) {
        let (computer, clock) = (Computer::new(), Clock::manual(0));
        let sources = keyboards.map(|name| computer.source(name, name));
        let ports = Arc::new(computer.stepped("studio replug tests", clock.clone()).unwrap());
        let engine = studio_parts::start(Config {
            output: Output::Offline,
            block_frames: BLOCK,
            ..Config::default()
        })
        .unwrap();
        engine.open_midi(ports.clone());
        engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
        let studio = Studio {
            engine,
            computer,
            ports,
            clock,
            now: 0,
        };
        for name in keyboards {
            studio.turn_on(name);
        }
        (studio, sources)
    }

    fn turn_on(&self, name: &str) {
        let port = self
            .ports
            .state()
            .devices(Direction::Input)
            .find(|port| port.name == name)
            .expect("it's listed")
            .id
            .clone();
        self.run(&json!({"action": "midi_device.enable_input", "port": port, "enabled": true}));
    }

    fn run(&self, call: &serde_json::Value) {
        let action = actions::Action::from_value(serde_json::from_value(call.clone()).unwrap()).unwrap();
        self.engine
            .run(actions::Request {
                by: session::Author::LOCAL,
                action,
            })
            .unwrap();
    }

    fn act(&self, actions: Vec<ProjectAction>) {
        self.engine.project.execute_all(actions).unwrap();
    }

    /// A synth track, armed and monitored, with no input yet.
    fn add_synth_track(&self) {
        let processor = plugin_host::PluginId::parse("fts:synth").expect("format:id");
        let block = signal::Block::new("10", signal::BlockKind::from_processor(&processor, String::new()));
        let action = signal::ChainAction::AddBlock {
            layer: signal::MAIN.into(),
            block,
            at: None,
        };
        self.act(vec![
            TrackAction::AddTrack {
                track: Track::new(TRACK, "Keys"),
            }
            .into(),
            ProjectAction::Effects(effect_chains::EffectsAction {
                owner: effect_chains::Owner::Track(TRACK),
                action,
            }),
            MixerAction::SetMonitoring {
                id: TRACK,
                monitoring: Monitoring::On,
            }
            .into(),
            MixerAction::SetRecordArm { id: TRACK, armed: true }.into(),
        ]);
    }

    fn block(&self) -> bool {
        let mut samples = Vec::new();
        self.engine.render_into(u64::from(BLOCK), &mut samples).unwrap();
        samples.iter().any(|sample| *sample != 0.0)
    }

    /// Whether the track sounds when `keyboard` plays a note: its note-off
    /// sent, and its sound died away, before this returns.
    fn hears(&mut self, keyboard: &mut Source) -> bool {
        self.clock.set(self.now + 1_000);
        assert!(!self.block(), "silent before the note");
        self.clock.set(self.now + 3_500);
        keyboard.send(&[0x90, 60, 100]);
        self.clock.set(self.now + 11_000);
        let heard = (0..2).filter(|_| self.block()).count() > 0;
        self.clock.set(self.now + 13_500);
        keyboard.send(&[0x80, 60, 0]);
        self.clock.set(self.now + 21_000);
        let died = (0..2_000).any(|_| !self.block());
        assert!(died, "the note ends");
        self.now += 30_000;
        heard
    }

    /// Whether the track says its MIDI input isn't there.
    fn misses_input(&self) -> bool {
        let state = self.engine.project.state();
        let listed = self.engine.listed_midi_ports().expect("the ports are open");
        listed.misses_input(state.mixer.strip(TRACK).input, state.mixer.ports(TRACK).input.as_ref())
    }
}

/// The song with a synth track, its input the keyboard at number 0, set by
/// number alone as an agent sets it, saved in `folder` on a computer with
/// `keyboards`.
fn saved_with(keyboards: [&str; 2], folder: &Path) {
    let (mut studio, [mut first, mut second]) = Studio::with(keyboards);
    studio.engine.new_session(folder).unwrap();
    studio.add_synth_track();
    studio.run(&json!({"action": "mixer.set_input", "id": 1, "input": {"midi": {"device": 0}}}));
    assert!(!studio.hears(&mut second), "the other keyboard isn't its input");
    assert!(studio.hears(&mut first));
    studio.run(&json!({"action": "project_file.save_session"}));
}

fn open(studio: &Studio, folder: &Path) {
    studio.run(&json!({"action": "project_file.open_session", "path": folder.display().to_string()}));
}

#[test]
fn a_track_hears_the_same_keyboard_in_whichever_order_they_are_listed() {
    let folder = tempfile::tempdir().unwrap();
    let song = folder.path().join("Song");
    saved_with(["Keystation", "Launchpad"], &song);

    for order in [["Keystation", "Launchpad"], ["Launchpad", "Keystation"]] {
        let (mut studio, mut sources) = Studio::with(order);
        open(&studio, &song);
        let state = studio.engine.project.state();
        assert_eq!(
            state.mixer.strip(TRACK).input,
            Some(Input::Midi {
                device: Some(0),
                channel: None
            }),
            "the number it was saved with"
        );
        assert_eq!(
            state.mixer.ports(TRACK).input,
            Some(MidiPort::new("in:Keystation:Keystation", "Keystation"))
        );
        let heard: Vec<&str> = order
            .iter()
            .zip(&mut sources)
            .filter_map(|(name, source)| studio.hears(source).then_some(*name))
            .collect();
        assert_eq!(heard, ["Keystation"], "listed {order:?}");
        assert!(!studio.misses_input());
    }
}

#[test]
fn an_unplugged_keyboard_is_missing_not_replaced_and_is_heard_again_when_it_is_back() {
    let (mut studio, [keystation, mut launchpad]) = Studio::with(["Keystation", "Launchpad"]);
    studio.add_synth_track();
    studio.run(&json!({"action": "mixer.set_input", "id": 1, "input": {"midi": {"device": 0}}}));
    assert!(!studio.misses_input());

    // Gone: the Launchpad is number 0 now.
    drop(keystation);
    studio.engine.midi_state();
    assert!(studio.misses_input(), "said on the track");
    assert!(!studio.hears(&mut launchpad), "not another keyboard in its place");

    // Back, listed after the Launchpad.
    let mut keystation = studio.computer.source("Keystation", "Keystation");
    let listed: Vec<String> = studio
        .engine
        .midi_state()
        .devices(Direction::Input)
        .map(|port| port.name.clone())
        .collect();
    assert_eq!(listed, ["Launchpad", "Keystation"]);
    assert!(!studio.misses_input());
    assert!(!studio.hears(&mut launchpad));
    assert!(studio.hears(&mut keystation));
}

/// Opened before its keyboard is plugged in, the track hears it once it
/// comes, its setting (on) kept for it.
#[test]
fn a_keyboard_plugged_in_after_the_session_opened_is_heard() {
    let folder = tempfile::tempdir().unwrap();
    let song = folder.path().join("Song");
    saved_with(["Keystation", "Launchpad"], &song);
    let (mut studio, [mut launchpad]) = Studio::with(["Launchpad"]);
    studio.run(&json!({"action": "midi_device.enable_input", "port": "in:Keystation:Keystation", "enabled": true}));
    open(&studio, &song);
    assert!(studio.misses_input());
    let mut keystation = studio.computer.source("Keystation", "Keystation");
    studio.engine.midi_state();
    assert!(!studio.misses_input());
    assert!(!studio.hears(&mut launchpad));
    assert!(studio.hears(&mut keystation));
}

/// A session from before ports were kept: the device at the number, and
/// missing past the end of the list.
#[test]
fn a_number_alone_is_the_device_at_that_number() {
    let (mut studio, [mut keystation, mut launchpad]) = Studio::with(["Keystation", "Launchpad"]);
    studio.add_synth_track();
    let numbered = |device| {
        vec![
            MixerAction::SetInput {
                id: TRACK,
                input: Some(Input::Midi {
                    device: Some(device),
                    channel: None,
                }),
                port: None,
            }
            .into(),
        ]
    };
    studio.act(numbered(1));
    assert!(!studio.hears(&mut keystation));
    assert!(studio.hears(&mut launchpad));
    assert!(!studio.misses_input());
    studio.act(numbered(5));
    assert!(studio.misses_input());
    assert!(!studio.hears(&mut launchpad));
}

#[test]
fn a_track_records_its_own_keyboard_after_the_order_changed() {
    let folder = tempfile::tempdir().unwrap();
    let song = folder.path().join("Song");
    saved_with(["Keystation", "Launchpad"], &song);
    let (studio, [mut launchpad, mut keystation]) = Studio::with(["Launchpad", "Keystation"]);
    open(&studio, &song);
    let recorder = |action| studio.engine.run_recorder(action, session::Author::LOCAL).unwrap();
    recorder(RecorderAction::StartRecording);
    studio.clock.set(1_000);
    studio.block();
    studio.clock.set(3_500);
    launchpad.send(&[0x90, 67, 100]);
    keystation.send(&[0x90, 60, 100]);
    studio.clock.set(11_000);
    studio.block();
    studio.clock.set(21_000);
    studio.block();
    recorder(RecorderAction::StopRecording);
    let state = studio.engine.project.state();
    let take = MidiItem::of(state.items.on(TRACK).next().expect("a take")).unwrap();
    assert_eq!(
        take.notes.values().map(|note| note.pitch).collect::<Vec<_>>(),
        [60],
        "the Keystation's note alone"
    );
}

/// A take is of the keyboard it was recorded from: unplugged before the
/// stop, or another picked on the track meanwhile, its notes are kept, and
/// no one else's are taken in. By its port, and by a number alone.
#[test]
fn a_take_keeps_the_notes_of_a_keyboard_unplugged_or_changed_before_it_stops() {
    let picked = |port| MixerAction::SetInput {
        id: TRACK,
        input: Some(Input::Midi {
            device: Some(0),
            channel: None,
        }),
        port,
    };
    let keystation = || Some(MidiPort::new("in:Keystation:Keystation", "Keystation"));
    let launchpad = || Some(MidiPort::new("in:Launchpad:Launchpad", "Launchpad"));
    for (port, unplugged) in [(keystation(), true), (None, true), (keystation(), false)] {
        let folder = tempfile::tempdir().unwrap();
        let (studio, [mut keys, mut pads]) = Studio::with(["Keystation", "Launchpad"]);
        studio.engine.new_session(folder.path()).unwrap();
        studio.add_synth_track();
        studio.act(vec![picked(port.clone()).into()]);
        let recorder = |action| studio.engine.run_recorder(action, session::Author::LOCAL).unwrap();
        recorder(RecorderAction::StartRecording);
        studio.clock.set(1_000);
        studio.block();
        studio.clock.set(3_500);
        keys.send(&[0x90, 60, 100]);
        pads.send(&[0x90, 67, 100]);
        studio.clock.set(11_000);
        studio.block();
        studio.clock.set(21_000);
        studio.block();
        if unplugged {
            drop(keys);
            studio.engine.midi_state();
        } else {
            studio.act(vec![picked(launchpad()).into()]);
        }
        recorder(RecorderAction::StopRecording);
        let state = studio.engine.project.state();
        let take = MidiItem::of(state.items.on(TRACK).next().expect("a take")).unwrap();
        let pitches: Vec<u8> = take.notes.values().map(|note| note.pitch).collect();
        assert_eq!(pitches, [60], "{port:?}, unplugged: {unplugged}");
    }
}

/// An agent sets the input of a song that isn't open, by number: that song
/// keeps the keyboard listed there too.
#[test]
fn a_song_that_isn_t_open_keeps_the_port_too() {
    let folder = tempfile::tempdir().unwrap();
    let (closed, open) = (folder.path().join("Closed"), folder.path().join("Open"));
    let (studio, _keyboards) = Studio::with(["Keystation", "Launchpad"]);
    studio.engine.new_session(&closed).unwrap();
    studio.add_synth_track();
    studio.run(&json!({"action": "project_file.save_session"}));
    studio.engine.new_session(&open).unwrap();
    let on_closed = |call: serde_json::Value| {
        let action = actions::Action::from_value(serde_json::from_value(call).unwrap()).unwrap();
        let request = actions::Request {
            by: session::Author::LOCAL,
            action,
        };
        studio.engine.run_on(&closed.display().to_string(), request).unwrap()
    };
    on_closed(json!({"action": "mixer.set_input", "id": 1, "input": {"midi": {"device": 1}}}));
    on_closed(json!({"action": "mixer.set_midi_output", "id": 1, "output": {"device": 0}}));
    let project: project::ProjectState = serde_json::from_value(on_closed(json!({"action": "read.get_project"})).unwrap()).unwrap();
    let ports = project.mixer.ports(TRACK);
    assert_eq!(ports.input, Some(MidiPort::new("in:Launchpad:Launchpad", "Launchpad")));
    assert_eq!(ports.output, None, "no output is listed at that number");
}

#[test]
fn a_track_plays_into_the_same_synth_in_whichever_order_they_are_listed() {
    for order in [["Moog", "Juno"], ["Juno", "Moog"]] {
        let (mut studio, []) = Studio::with([]);
        let heard: Arc<Mutex<Vec<(&str, u8)>>> = Arc::default();
        let _synths = order.map(|name| {
            let heard = heard.clone();
            studio
                .computer
                .destination(name, name, move |bytes| heard.lock().unwrap().push((name, bytes[1])))
        });
        for port in studio.ports.state().devices(Direction::Output) {
            studio
                .ports
                .execute(MidiDeviceAction::EnableOutput {
                    port: port.id.clone(),
                    enabled: true,
                })
                .unwrap();
        }
        let mut part = MidiItem::new();
        part.notes.insert(NoteId(0), Note::new(0, TICKS_PER_QUARTER, 60, 100));
        studio.act(vec![
            TrackAction::AddTrack {
                track: Track::new(TRACK, "Part"),
            }
            .into(),
            item::ItemAction::AddItem {
                item: part.item(item::ItemId(1), TRACK, 0.0, 1.0),
            }
            .into(),
            MixerAction::SetMidiOutput {
                id: TRACK,
                output: Some(MidiOutput { device: 0, channel: None }),
                port: Some(MidiPort::new("out:Moog:Moog", "Moog")),
            }
            .into(),
        ]);
        studio.engine.transport.execute(TransportAction::Play).unwrap();
        studio.block();
        studio.now = 1_000_000;
        studio.clock.set(studio.now);
        studio.ports.send_due().expect("stepped by the test");
        assert_eq!(*heard.lock().unwrap(), [("Moog", 60)], "listed {order:?}");
    }
}
