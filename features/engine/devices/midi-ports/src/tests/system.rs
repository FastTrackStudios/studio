//! The computer's own driver, on virtual ports (CoreMIDI on macOS, ALSA on
//! Linux): what `tests/ports.rs` can't show, that midir and the OS list,
//! open and carry as [`crate::fake`] says they do. Windows' WinMM can't
//! make virtual ports.
//!
//! **Skipped where there's no sequencer** (Linux without a `/dev/snd/seq`
//! this process may open: a CI runner, a container). Each test that skips
//! says so on the program's own stderr, which libtest doesn't keep to itself,
//! and `scripts/ci-tests.py` reports it from there. Where there is one, a
//! driver that won't answer fails them.
//!
//! Every test's ports carry a name of their own: the ports are the
//! computer's, shared by every test running at once. A message crosses the
//! OS and is handed over on midir's own thread, so a test waits for it,
//! two seconds at most ([`until`]). ALSA lists a port as soon as it's made
//! and drops it at once; CoreMIDI tells its server, so there the listing is
//! waited for too.

use std::sync::{Arc, Mutex};

use midi_device::{Direction, MidiDevice as _, MidiDeviceAction, PortId, PortInfo};
use midir::os::unix::{VirtualInput, VirtualOutput};

use crate::{Clock, MidiPorts};

/// Whether this process can reach a sequencer; when not, that `test` skips
/// is said.
fn sequencer(test: &str) -> bool {
    if !cfg!(target_os = "linux") {
        return true;
    }
    let opened = std::fs::OpenOptions::new().read(true).write(true).open("/dev/snd/seq");
    if let Err(why) = &opened {
        // Written straight out: `eprintln!` is kept by libtest and shown only for a failure.
        let said = format!("skipped: tests::system::{test}: no ALSA sequencer here (/dev/snd/seq: {why})\n");
        let _ = std::io::Write::write_all(&mut std::io::stderr(), said.as_bytes()); // Nobody to tell if it can't be said.
    }
    opened.is_ok()
}

/// Wait, without sleeping, until `done` (two seconds at most).
fn until(what: &str, done: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while !done() {
        assert!(std::time::Instant::now() < deadline, "{what}: not within two seconds");
        std::thread::yield_now();
    }
}

fn ports() -> MidiPorts {
    MidiPorts::new("studio tests", Clock::monotonic()).expect("the MIDI driver answers")
}

fn token() -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    format!("studio-test-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))
}

/// The virtual ports a test has made: dropping one unplugs it.
#[derive(Default)]
struct Devices {
    token: String,
    made: Mutex<Vec<(PortId, Made)>>,
}

enum Made {
    Source(midir::MidiOutputConnection),
    Destination(#[expect(dead_code, reason = "held: dropping it unplugs it")] midir::MidiInputConnection<()>),
}

type Heard = Arc<Mutex<Vec<Vec<u8>>>>;

impl Devices {
    fn new() -> Devices {
        Devices {
            token: token(),
            ..Devices::default()
        }
    }

    /// `port` plugged in under this test's own name for it; the id `ports`
    /// give it.
    fn plug(&self, ports: &MidiPorts, port: PortInfo, heard: Heard) -> PortId {
        let name = format!("{} {}", self.token, port.name);
        let made = match port.direction {
            Direction::Input => Made::Source(
                midir::MidiOutput::new("studio test device")
                    .unwrap()
                    .create_virtual(&name)
                    .expect("a virtual source"),
            ),
            Direction::Output => Made::Destination(
                midir::MidiInput::new("studio test device")
                    .unwrap()
                    .create_virtual(&name, move |_, bytes, _| heard.lock().unwrap().push(bytes.to_vec()), ())
                    .expect("a virtual destination"),
            ),
        };
        let id = || {
            ports
                .state()
                .ports
                .into_iter()
                .find(|known| known.name == name && known.direction == port.direction)
                .map(|known| known.id)
        };
        until("the port is listed", || id().is_some());
        let id = id().unwrap();
        self.made.lock().unwrap().push((id.clone(), made));
        id
    }

    fn unplug(&self, ports: &MidiPorts, port: &PortId) {
        self.made.lock().unwrap().retain(|(id, _)| id != port);
        until("the port is gone", || ports.state().port(port).is_none());
    }
}

#[test]
fn the_computer_s_own_ports_keep_the_contract_s_promises() {
    if !sequencer("the_computer_s_own_ports_keep_the_contract_s_promises") {
        return;
    }
    use midi_device_conformance as promise;
    let devices = Devices::new();
    let plug = |ports: &MidiPorts, port: PortInfo| devices.plug(ports, port, Heard::default());
    let unplug = |ports: &MidiPorts, port: &PortId| devices.unplug(ports, port);
    // Each unplugs what it left in, so the next finds only its own.
    let clear = || devices.made.lock().unwrap().clear();
    promise::it_follows_ports_coming_and_going(ports, plug, unplug);
    clear();
    promise::it_changes_settings_by_the_rule(ports, plug, unplug);
    clear();
    promise::it_sends_only_to_an_output_that_is_on(ports, plug, unplug);
}

#[test]
fn a_message_crosses_the_os_in_and_out() {
    if !sequencer("a_message_crosses_the_os_in_and_out") {
        return;
    }
    let (ports, devices, heard) = (ports(), Devices::new(), Heard::default());
    let keys = devices.plug(&ports, PortInfo::input("", "Keys"), Heard::default());
    let synth = devices.plug(&ports, PortInfo::output("", "Synth"), heard.clone());
    ports
        .execute(MidiDeviceAction::EnableInput {
            port: keys.clone(),
            enabled: true,
        })
        .unwrap();
    ports
        .execute(MidiDeviceAction::EnableOutput {
            port: synth.clone(),
            enabled: true,
        })
        .unwrap();
    let (to, listened) = std::sync::mpsc::channel();
    ports.listen(&keys, to).unwrap();
    {
        let mut made = devices.made.lock().unwrap();
        let Some((_, Made::Source(source))) = made.iter_mut().find(|(id, _)| *id == keys) else {
            unreachable!()
        };
        source.send(&[0x90, 60, 100]).unwrap();
    }
    until("the note arrives for the audio thread", || ports.arrived() == 1);
    until("and at the listener", || ports.listened() == 1);
    assert_eq!(listened.recv().unwrap().1, [0x90, 60, 100]);
    let mut writer = ports.take_writer().expect("the writer, once");
    let slot = ports.output_slot(&synth).expect("an open output has a slot");
    assert!(writer.send(slot, 0, 480, 48_000, midi::MidiEvent::note_on(0, 0, 64, 90)));
    until("the note reaches the device", || !heard.lock().unwrap().is_empty());
    assert_eq!(*heard.lock().unwrap(), [vec![0x90, 64, 90]]);
}

/// The id a device is known by is made of names, not ALSA's numbers: the
/// same device plugged in again (its client and port numbers new) is the
/// same id, shown by its own name.
#[cfg(target_os = "linux")]
#[test]
fn on_alsa_an_id_is_client_and_port_name() {
    if !sequencer("on_alsa_an_id_is_client_and_port_name") {
        return;
    }
    let (ports, devices) = (ports(), Devices::new());
    let plug = || devices.plug(&ports, PortInfo::input("", "Pads"), Heard::default());
    let id = plug();
    assert_eq!(id.0, format!("in:studio test device:{} Pads", devices.token));
    let shown = ports.state().port(&id).unwrap().name.clone();
    assert_eq!(shown, format!("{} Pads", devices.token));
    devices.unplug(&ports, &id);
    assert_eq!(plug(), id);
    // Open, it has a connection, which ALSA lists as a port of ours.
    ports
        .execute(MidiDeviceAction::EnableInput {
            port: id.clone(),
            enabled: true,
        })
        .unwrap();
    assert!(
        ports.state().ports.iter().all(|port| !port.id.0.contains(":studio tests:")),
        "the ports' own connections aren't listed as devices"
    );
}
