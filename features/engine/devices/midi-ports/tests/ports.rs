//! The real backend on virtual ports (CoreMIDI on macOS, ALSA on Linux):
//! the contract's promises, a port made and dropped as a device plugged in
//! and out; a message in reaches the audio thread's reader at the frame the
//! stamping rule gives; a message out leaves when it's due. Windows' WinMM
//! can't make virtual ports: there the suite is named and ignored.
//!
//! Every test's ports carry a name of their own: the ports are the
//! computer's, shared by every test running at once.

use midi_device::{MidiDevice, MidiDeviceAction, MidiDeviceError, MidiState, PortId, PortInfo};
use midi_ports::{Clock, MidiPorts};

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
        Rig {
            ports: MidiPorts::new("studio tests", clock).expect("the MIDI driver answers"),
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

/// Wait, without sleeping, until `done` (two seconds at most).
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

    /// Make a virtual port the ports see as `port` (an input of theirs is
    /// a source made here); its id as the ports know it.
    pub fn plug(rig: &Rig, port: PortInfo) -> PortId {
        plug_hearing(rig, port, Arc::default())
    }

    /// The same, an output's destination keeping what reaches it in `heard`.
    pub fn plug_hearing(rig: &Rig, port: PortInfo, heard: Arc<Mutex<Vec<Vec<u8>>>>) -> PortId {
        let name = format!("{} {}", rig.token, port.name);
        let made = match port.direction {
            Direction::Input => Made::Source(midir::MidiOutput::new("studio test device").unwrap().create_virtual(&name).expect("a virtual source")),
            Direction::Output => Made::Destination(
                midir::MidiInput::new("studio test device")
                    .unwrap()
                    .create_virtual(&name, move |_, bytes, _| heard.lock().unwrap().push(bytes.to_vec()), ())
                    .expect("a virtual destination"),
            ),
        };
        let found = || rig.ports.state().ports.into_iter().find(|known| known.name == name && known.direction == port.direction);
        until("the port is listed", || found().is_some());
        let id = found().unwrap().id;
        rig.made.lock().unwrap().push((id.clone(), made));
        id
    }

    pub fn unplug(rig: &Rig, port: &PortId) {
        rig.made.lock().unwrap().retain(|(id, _)| id != port);
        until("the port is gone", || rig.ports.state().port(port).is_none());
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

#[cfg(unix)]
#[test]
fn a_note_out_leaves_when_it_is_due() {
    use std::sync::{Arc, Mutex};
    let clock = Clock::manual(0);
    let rig = Rig::with_clock(clock.clone());
    let heard = Arc::new(Mutex::new(Vec::new()));
    let synth = virtual_ports::plug_hearing(&rig, PortInfo::output("", "Synth"), heard.clone());
    rig.execute(MidiDeviceAction::EnableOutput { port: synth.clone(), enabled: true }).unwrap();
    let slot = rig.ports.output_slot(&synth).expect("an open output has a slot");
    let mut writer = rig.ports.take_writer().expect("the writer, once");
    // Frame 240 of a 10 ms block that started at 50 ms: due at 65 ms.
    assert!(writer.send(slot, 50_000, 480, 48_000, midi::MidiEvent::note_on(240, 0, 64, 90)));
    clock.set(64_999);
    // The sender looks every half millisecond; give it a few looks.
    let looked = std::time::Instant::now();
    until("a few looks", || looked.elapsed() > std::time::Duration::from_millis(5));
    assert!(heard.lock().unwrap().is_empty(), "not before it's due");
    clock.set(65_000);
    until("the note leaves", || !heard.lock().unwrap().is_empty());
    assert_eq!(heard.lock().unwrap().as_slice(), [vec![0x90, 64, 90]]);
}
