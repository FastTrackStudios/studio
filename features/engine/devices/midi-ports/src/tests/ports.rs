//! The real backend on virtual ports (CoreMIDI on macOS, ALSA on Linux):
//! the contract's promises, a port made and dropped as a device plugged in
//! and out; a message in reaches the audio thread's reader at the frame the
//! stamping rule gives; a message out leaves when it's due. Windows' WinMM
//! can't make virtual ports: there the suite is named and ignored.
//!
//! Every test's ports carry a name of their own: the ports are the
//! computer's, shared by every test running at once.
//!
//! What waits, and why: a message to or from a virtual port crosses the
//! OS and is handed over on midir's own thread (it has no "deliver what's
//! pending now"), so a test waits for it, two seconds at most ([`until`]).
//! Nothing else does: the sender is stepped by the test's clock
//! ([`MidiPorts::stepped`]), and on ALSA a port is listed as soon as it's
//! made and gone as soon as it's dropped (the kernel's sequencer does both
//! before the call returns). CoreMIDI tells its server, so there the
//! listing is waited for too (not checked here: this machine is Linux).

use midi_device::{MidiDevice, MidiDeviceAction, MidiDeviceError, MidiState, PortId, PortInfo};
use crate::{Clock, MidiPorts};

/// The ports, and the virtual ports a test has made (dropping one is a
/// device unplugged).
struct Rig {
    ports: MidiPorts,
    token: String,
    #[cfg(unix)]
    made: std::sync::Mutex<Vec<(PortId, Made)>>,
}

#[cfg(unix)]
enum Made {
    /// A source: an input to the ports.
    Source(midir::MidiOutputConnection),
    /// A destination: an output of the ports, and what reached it.
    Destination(#[allow(dead_code)] midir::MidiInputConnection<()>),
}

fn token() -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    format!("studio-test-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))
}

impl Rig {
    fn new() -> Rig {
        Rig::with_clock(Clock::monotonic())
    }

    fn with_clock(clock: Clock) -> Rig {
        Rig::of(MidiPorts::new("studio tests", clock).expect("the MIDI driver answers"))
    }

    /// Ports whose sender the test steps ([`MidiPorts::send_due`]).
    #[cfg(unix)]
    fn stepped(clock: Clock) -> Rig {
        Rig::of(MidiPorts::stepped("studio tests", clock).expect("the MIDI driver answers"))
    }

    fn of(ports: MidiPorts) -> Rig {
        Rig {
            ports,
            token: token(),
            #[cfg(unix)]
            made: std::sync::Mutex::default(),
        }
    }
}

impl MidiDevice for Rig {
    fn name(&self) -> String {
        self.ports.name()
    }
    fn state(&self) -> MidiState {
        self.ports.state()
    }
    fn execute(&self, action: MidiDeviceAction) -> Result<(), MidiDeviceError> {
        self.ports.execute(action)
    }
    fn send(&self, port: PortId, message: Vec<u8>) -> Result<(), MidiDeviceError> {
        self.ports.send(port, message)
    }
}

/// Wait, without sleeping, until `done` (two seconds at most): only for
/// what midir's own thread hands over.
fn until(what: &str, done: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while !done() {
        assert!(std::time::Instant::now() < deadline, "{what}: not within two seconds");
        std::thread::yield_now();
    }
}

#[cfg(unix)]
mod virtual_ports {
    use std::sync::{Arc, Mutex};

    use midi_device::Direction;
    use midir::os::unix::{VirtualInput, VirtualOutput};

    use super::*;

    /// A port's coming or going as the ports list it: at once on ALSA;
    /// CoreMIDI's server tells this process a little later.
    pub fn listed(what: &str, done: impl Fn() -> bool) {
        if cfg!(target_os = "linux") {
            assert!(done(), "{what}");
        } else {
            until(what, done);
        }
    }

    /// Make a virtual port the ports see as `port` (an input of theirs is
    /// a source made here); its id as the ports know it.
    pub fn plug(rig: &Rig, port: PortInfo) -> PortId {
        plug_hearing(rig, port, Arc::default())
    }

    /// The same, an output's destination keeping what reaches it in `heard`.
    pub fn plug_hearing(rig: &Rig, port: PortInfo, heard: Arc<Mutex<Vec<Vec<u8>>>>) -> PortId {
        let name = format!("{} {}", rig.token, port.name);
        plug_named(rig, &name, port.direction, heard)
    }

    /// A device called `name` plugged in (another of the same name may be
    /// in already); the id of the one plugged in now.
    pub fn plug_named(rig: &Rig, name: &str, direction: Direction, heard: Arc<Mutex<Vec<Vec<u8>>>>) -> PortId {
        let ids = || -> Vec<PortId> {
            rig.ports
                .state()
                .ports
                .into_iter()
                .filter(|known| known.name == name && known.direction == direction)
                .map(|known| known.id)
                .collect()
        };
        let before = ids();
        let made = match direction {
            Direction::Input => Made::Source(midir::MidiOutput::new("studio test device").unwrap().create_virtual(name).expect("a virtual source")),
            Direction::Output => Made::Destination(
                midir::MidiInput::new("studio test device")
                    .unwrap()
                    .create_virtual(name, move |_, bytes, _| heard.lock().unwrap().push(bytes.to_vec()), ())
                    .expect("a virtual destination"),
            ),
        };
        listed("the port is listed", || ids().len() > before.len());
        let id = ids().into_iter().find(|id| !before.contains(id)).expect("a new id");
        rig.made.lock().unwrap().push((id.clone(), made));
        id
    }

    pub fn unplug(rig: &Rig, port: &PortId) {
        rig.made.lock().unwrap().retain(|(id, _)| id != port);
        listed("the port is gone", || rig.ports.state().port(port).is_none());
    }

    /// The source a test sends through.
    pub fn source<R>(rig: &Rig, port: &PortId, send: impl FnOnce(&mut midir::MidiOutputConnection) -> R) -> R {
        let mut made = rig.made.lock().unwrap();
        let Some((_, Made::Source(source))) = made.iter_mut().find(|(id, _)| id == port) else { panic!("no source {port:?}") };
        send(source)
    }
}

#[cfg(unix)]
midi_device_conformance::suite!(Rig::new, virtual_ports::plug, virtual_ports::unplug);

#[cfg(not(unix))]
midi_device_conformance::suite!(
    ignore = "Windows' MIDI (WinMM) can't make virtual ports, so no port can be plugged in by a test",
    Rig::new,
    |_: &Rig, _: PortInfo| -> PortId { unreachable!() },
    |_: &Rig, _: &PortId| unreachable!()
);

#[cfg(unix)]
#[test]
fn a_note_in_reaches_the_audio_thread_at_the_frame_the_rule_gives() {
    let clock = Clock::manual(1_000);
    let rig = Rig::with_clock(clock.clone());
    let keys = virtual_ports::plug(&rig, PortInfo::input("", "Keys"));
    rig.execute(MidiDeviceAction::EnableInput { port: keys.clone(), enabled: true }).unwrap();
    rig.execute(MidiDeviceAction::MapInputChannel { port: keys.clone(), to: Some(2) }).unwrap();
    let slot = rig.ports.input_slot(&keys).expect("an open input has a slot");
    let mut reader = rig.ports.take_reader().expect("the reader, once");
    // The block before: its window opens at 1 ms.
    reader.read_block(1_000, 480, 48_000, |_, _| {});
    clock.set(3_500);
    virtual_ports::source(&rig, &keys, |source| source.send(&[0x90, 60, 100])).unwrap();
    until("the note arrives", || rig.ports.arrived() == 1);
    let mut got = Vec::new();
    reader.read_block(11_000, 480, 48_000, |slot, event| got.push((slot, event)));
    assert_eq!(got, [(slot, midi::MidiEvent::note_on(120, 1, 60, 100))], "2.5 ms into the window, moved to channel 2");
}

/// The virtual keyboard is listed beside the hardware and on, a note
/// played into it reaches the audio thread on its slot at the frame the
/// rule gives, as a device's would, and its settings are kept: turned off,
/// it lets nothing through. No driver's port and no waiting: the note is
/// queued before `execute` returns.
#[test]
fn a_note_played_into_the_virtual_keyboard_reaches_the_audio_thread_like_a_device_s() {
    use midi_device::VIRTUAL_KEYBOARD;
    use crate::KEYBOARD_SLOT;
    let clock = Clock::manual(1_000);
    let rig = Rig::with_clock(clock.clone());
    let keyboard = PortId(VIRTUAL_KEYBOARD.into());
    let state = rig.state();
    assert!(state.port(&keyboard).is_some_and(|port| port.virtual_port), "listed, as a port the ports make");
    assert!(state.input(&keyboard).enabled, "on from the start");
    assert_eq!(rig.ports.input_slot(&keyboard), Some(KEYBOARD_SLOT));
    let mut reader = rig.ports.take_reader().expect("the reader, once");
    reader.read_block(1_000, 480, 48_000, |_, _| {});
    clock.set(3_500);
    let note = |on: bool| MidiDeviceAction::VirtualNote { note: 60, velocity: 90, channel: 3, on };
    rig.execute(note(true)).unwrap();
    assert_eq!(rig.ports.arrived(), 1, "queued as it was played");
    let mut got = Vec::new();
    reader.read_block(11_000, 480, 48_000, |slot, event| got.push((slot, event)));
    assert_eq!(got, [(KEYBOARD_SLOT, midi::MidiEvent::note_on(120, 2, 60, 90))], "2.5 ms into the window, on channel 3");
    assert_eq!(
        rig.execute(MidiDeviceAction::VirtualNote { note: 60, velocity: 90, channel: 0, on: true }),
        Err(MidiDeviceError::BadChannel { channel: 0 })
    );
    rig.execute(MidiDeviceAction::EnableInput { port: keyboard.clone(), enabled: false }).unwrap();
    rig.execute(note(false)).unwrap();
    assert_eq!(rig.ports.arrived(), 1, "off: nothing let through");
    assert!(rig.state().port(&keyboard).is_some(), "still listed after a listing: no driver unplugs it");
}

#[cfg(unix)]
#[test]
fn a_note_out_leaves_when_it_is_due() {
    use std::sync::{Arc, Mutex};
    let clock = Clock::manual(0);
    let rig = Rig::stepped(clock.clone());
    let heard = Arc::new(Mutex::new(Vec::new()));
    let synth = virtual_ports::plug_hearing(&rig, PortInfo::output("", "Synth"), heard.clone());
    rig.execute(MidiDeviceAction::EnableOutput { port: synth.clone(), enabled: true }).unwrap();
    let slot = rig.ports.output_slot(&synth).expect("an open output has a slot");
    let mut writer = rig.ports.take_writer().expect("the writer, once");
    // Frame 240 of a 10 ms block that started at 50 ms: due at 65 ms.
    assert!(writer.send(slot, 50_000, 480, 48_000, midi::MidiEvent::note_on(240, 0, 64, 90)));
    clock.set(64_999);
    assert_eq!(rig.ports.send_due(), Some(0), "not before it's due");
    clock.set(65_000);
    assert_eq!(rig.ports.send_due(), Some(1), "when it's due");
    assert_eq!(rig.ports.send_due(), Some(0), "once");
    until("the note reaches the device", || !heard.lock().unwrap().is_empty());
    assert_eq!(heard.lock().unwrap().as_slice(), [vec![0x90, 64, 90]]);
}

/// Two identical devices (the same client and port names): told apart by
/// number, each keeping its id while the other is away, and getting its
/// own back when plugged in again.
#[cfg(unix)]
#[test]
fn identical_devices_keep_distinct_ids_while_one_is_away() {
    use midi_device::Direction;
    let rig = Rig::new();
    let name = format!("{} Twin", rig.token);
    let plug = || virtual_ports::plug_named(&rig, &name, Direction::Input, Default::default());
    let (first, second) = (plug(), plug());
    assert_ne!(first, second, "two ids");
    assert!(second.0.ends_with(" (2)"), "the second numbered: {second:?}");
    rig.execute(MidiDeviceAction::MapInputChannel { port: second.clone(), to: Some(9) }).unwrap();
    virtual_ports::unplug(&rig, &first);
    assert!(rig.state().port(&second).is_some(), "the second keeps its id while the first is away");
    assert_eq!(rig.state().input(&second).map_to, Some(9));
    assert_eq!(plug(), first, "the first gets its own id back");
    assert_eq!(rig.state().input(&second).map_to, Some(9), "the second's settings stay its");
}

/// The id a device is known by is made of names, not ALSA's numbers: the
/// same device plugged in again (its client and port numbers new) is the
/// same id, shown by its own name.
#[cfg(target_os = "linux")]
#[test]
fn on_alsa_an_id_is_client_and_port_name() {
    let rig = Rig::new();
    let id = virtual_ports::plug(&rig, PortInfo::input("", "Pads"));
    assert_eq!(id.0, format!("in:studio test device:{} Pads", rig.token));
    let shown = rig.state().port(&id).unwrap().name.clone();
    assert_eq!(shown, format!("{} Pads", rig.token));
    virtual_ports::unplug(&rig, &id);
    assert_eq!(virtual_ports::plug(&rig, PortInfo::input("", "Pads")), id);
    // Open, it has a connection, which ALSA lists as a port of ours.
    rig.execute(MidiDeviceAction::EnableInput { port: id.clone(), enabled: true }).unwrap();
    assert!(
        rig.state().ports.iter().all(|port| !port.id.0.contains(":studio tests:")),
        "the ports' own connections aren't listed as devices"
    );
}
