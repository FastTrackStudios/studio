//! The ports over a computer made here ([`fake::Computer`]): the contract's
//! promises, a device plugged in and out, a message in reaching the audio
//! thread's reader at the frame the stamping rule gives, a message out
//! leaving when it's due. Nothing waits and nothing is timed: a message has
//! arrived when it's been sent. The same over the computer's own driver is
//! `tests/system.rs`.

use std::sync::{Arc, Mutex};

use midi_device::{Direction, MidiDevice, MidiDeviceAction, MidiDeviceError, MidiState, PortId, PortInfo};

use crate::{Clock, MidiPorts, fake};

/// The ports, their computer, and the devices a test has plugged into it.
struct Rig {
    ports: MidiPorts,
    computer: fake::Computer,
    made: Mutex<Vec<(PortId, Made)>>,
}

enum Made {
    /// An input to the ports.
    Source(fake::Source),
    /// An output of the ports.
    Destination(#[expect(dead_code, reason = "held: dropping it unplugs it")] fake::Destination),
}

/// What reached a destination.
type Heard = Arc<Mutex<Vec<Vec<u8>>>>;

impl Rig {
    fn new() -> Rig {
        Rig::with_clock(Clock::manual(0))
    }

    fn with_clock(clock: Clock) -> Rig {
        let computer = fake::Computer::new();
        Rig::of(computer.ports("studio tests", clock).unwrap(), computer)
    }

    /// Ports whose sender the test steps ([`MidiPorts::send_due`]).
    fn stepped(clock: Clock) -> Rig {
        let computer = fake::Computer::new();
        Rig::of(computer.stepped("studio tests", clock).unwrap(), computer)
    }

    fn of(ports: MidiPorts, computer: fake::Computer) -> Rig {
        Rig {
            ports,
            computer,
            made: Mutex::default(),
        }
    }

    fn plug(&self, port: PortInfo) -> PortId {
        self.plug_hearing(port, Heard::default())
    }

    /// Plug `port` in, an output keeping what reaches it in `heard`; the
    /// id the ports give it (another of its name may be in already).
    fn plug_hearing(&self, port: PortInfo, heard: Heard) -> PortId {
        let ids = || -> Vec<PortId> {
            self.state()
                .ports
                .into_iter()
                .filter(|known| known.name == port.name && known.direction == port.direction)
                .map(|known| known.id)
                .collect()
        };
        let before = ids();
        let made = match port.direction {
            Direction::Input => Made::Source(self.computer.source("Device", &port.name)),
            Direction::Output => Made::Destination(
                self.computer
                    .destination("Device", &port.name, move |bytes| heard.lock().unwrap().push(bytes.to_vec())),
            ),
        };
        let id = ids()
            .into_iter()
            .find(|id| !before.contains(id))
            .expect("listed as soon as it's plugged in");
        self.made.lock().unwrap().push((id.clone(), made));
        id
    }

    fn unplug(&self, port: &PortId) {
        self.made.lock().unwrap().retain(|(id, _)| id != port);
        assert!(self.state().port(port).is_none(), "gone as soon as it's unplugged");
    }

    /// `message` sent by the device plugged in as `port`.
    fn play(&self, port: &PortId, message: &[u8]) {
        let mut made = self.made.lock().unwrap();
        let Some((_, Made::Source(source))) = made.iter_mut().find(|(id, _)| id == port) else {
            panic!("no source {port:?}")
        };
        source.send(message);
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

midi_device_conformance::suite!(Rig::new, Rig::plug, Rig::unplug);

#[test]
fn a_note_in_reaches_the_audio_thread_at_the_frame_the_rule_gives() {
    let clock = Clock::manual(1_000);
    let rig = Rig::with_clock(clock.clone());
    let keys = rig.plug(PortInfo::input("", "Keys"));
    rig.play(&keys, &[0x90, 59, 100]);
    rig.execute(MidiDeviceAction::EnableInput {
        port: keys.clone(),
        enabled: true,
    })
    .unwrap();
    rig.execute(MidiDeviceAction::MapInputChannel {
        port: keys.clone(),
        to: Some(2),
    })
    .unwrap();
    let slot = rig.ports.input_slot(&keys).expect("an open input has a slot");
    let mut reader = rig.ports.take_reader().expect("the reader, once");
    // The block before: its window opens at 1 ms.
    reader.read_block(1_000, 480, 48_000, |_, event| panic!("{event:?} played before the input was on"));
    clock.set(3_500);
    rig.play(&keys, &[0x90, 60, 100]);
    assert_eq!(rig.ports.arrived(), 1);
    let mut got = Vec::new();
    reader.read_block(11_000, 480, 48_000, |slot, event| got.push((slot, event)));
    assert_eq!(
        got,
        [(slot, midi::MidiEvent::note_on(120, 1, 60, 100))],
        "2.5 ms into the window, moved to channel 2"
    );
    rig.execute(MidiDeviceAction::EnableInput {
        port: keys.clone(),
        enabled: false,
    })
    .unwrap();
    rig.play(&keys, &[0x80, 60, 0]);
    assert_eq!(rig.ports.arrived(), 1, "off: the port is closed");
}

/// The virtual keyboard is listed beside the hardware and on, a note
/// played into it reaches the audio thread on its slot at the frame the
/// rule gives, as a device's would, and its settings are kept: turned off,
/// it lets nothing through. The note is queued before `execute` returns.
#[test]
fn a_note_played_into_the_virtual_keyboard_reaches_the_audio_thread_like_a_device_s() {
    use crate::KEYBOARD_SLOT;
    use midi_device::VIRTUAL_KEYBOARD;
    let clock = Clock::manual(1_000);
    let rig = Rig::with_clock(clock.clone());
    let keyboard = PortId(VIRTUAL_KEYBOARD.into());
    let state = rig.state();
    assert!(
        state.port(&keyboard).is_some_and(|port| port.virtual_port),
        "listed, as a port the ports make"
    );
    assert!(state.input(&keyboard).enabled, "on from the start");
    assert_eq!(rig.ports.input_slot(&keyboard), Some(KEYBOARD_SLOT));
    let mut reader = rig.ports.take_reader().expect("the reader, once");
    reader.read_block(1_000, 480, 48_000, |_, _| {});
    clock.set(3_500);
    let note = |on: bool| MidiDeviceAction::VirtualNote {
        note: 60,
        velocity: 90,
        channel: 3,
        on,
    };
    rig.execute(note(true)).unwrap();
    assert_eq!(rig.ports.arrived(), 1, "queued as it was played");
    let mut got = Vec::new();
    reader.read_block(11_000, 480, 48_000, |slot, event| got.push((slot, event)));
    assert_eq!(
        got,
        [(KEYBOARD_SLOT, midi::MidiEvent::note_on(120, 2, 60, 90))],
        "2.5 ms into the window, on channel 3"
    );
    clock.set(12_000);
    rig.execute(MidiDeviceAction::VirtualControl {
        controller: 64,
        value: 127,
        channel: 3,
    })
    .unwrap();
    rig.execute(MidiDeviceAction::VirtualBend { value: 8191, channel: 3 }).unwrap();
    got.clear();
    reader.read_block(21_000, 480, 48_000, |slot, event| got.push((slot, event)));
    let bytes: Vec<_> = got.iter().map(|(slot, event)| (*slot, event.bytes)).collect();
    assert_eq!(
        bytes,
        [(KEYBOARD_SLOT, [0xb2, 64, 127]), (KEYBOARD_SLOT, [0xe2, 127, 127])],
        "the pedal and the bend too"
    );
    assert_eq!(
        rig.execute(MidiDeviceAction::VirtualNote {
            note: 60,
            velocity: 90,
            channel: 0,
            on: true
        }),
        Err(MidiDeviceError::BadChannel { channel: 0 })
    );
    rig.execute(MidiDeviceAction::EnableInput {
        port: keyboard.clone(),
        enabled: false,
    })
    .unwrap();
    rig.execute(note(false)).unwrap();
    assert_eq!(rig.ports.arrived(), 4, "off: the key held still comes up");
    rig.execute(note(true)).unwrap();
    assert_eq!(rig.ports.arrived(), 4, "off: nothing else let through");
    assert!(
        rig.state().port(&keyboard).is_some(),
        "still listed after a listing: no driver unplugs it"
    );
}

#[test]
fn a_note_out_leaves_when_it_is_due() {
    let clock = Clock::manual(0);
    let rig = Rig::stepped(clock.clone());
    let heard = Heard::default();
    let synth = rig.plug_hearing(PortInfo::output("", "Synth"), heard.clone());
    rig.execute(MidiDeviceAction::EnableOutput {
        port: synth.clone(),
        enabled: true,
    })
    .unwrap();
    let slot = rig.ports.output_slot(&synth).expect("an open output has a slot");
    let mut writer = rig.ports.take_writer().expect("the writer, once");
    // Frame 240 of a 10 ms block that started at 50 ms: due at 65 ms.
    assert!(writer.send(slot, 50_000, 480, 48_000, midi::MidiEvent::note_on(240, 0, 64, 90)));
    clock.set(64_999);
    assert_eq!(rig.ports.send_due(), Some(0), "not before it's due");
    assert!(heard.lock().unwrap().is_empty());
    clock.set(65_000);
    assert_eq!(rig.ports.send_due(), Some(1), "when it's due");
    assert_eq!(rig.ports.send_due(), Some(0), "once");
    assert_eq!(*heard.lock().unwrap(), [vec![0x90, 64, 90]]);
}

/// The song landing on a patch sent ahead of it doesn't send it again: a
/// synth would load it twice. Another one is sent, and so is the same to a
/// synth plugged in since.
#[test]
fn a_patch_sent_ahead_is_not_sent_again_by_its_song() {
    use crate::Patch;
    let clock = Clock::manual(0);
    let rig = Rig::stepped(clock.clone());
    let heard = Heard::default();
    let synth = rig.plug_hearing(PortInfo::output("", "Synth"), heard.clone());
    let turn = |enabled| {
        let port = synth.clone();
        rig.execute(MidiDeviceAction::EnableOutput { port, enabled }).unwrap();
    };
    turn(true);
    let slot = rig.ports.output_slot(&synth).expect("an open output has a slot");
    let mut writer = rig.ports.take_writer().expect("the writer, once");
    let mut now = 0;
    let mut sings = |messages: &[[u8; 3]]| {
        for bytes in messages {
            let event = midi::MidiEvent {
                offset: 0,
                bytes: *bytes,
                turn: None,
            };
            assert!(writer.send(slot, now, 480, 48_000, event));
        }
        now += 100_000;
        clock.set(now);
        rig.ports.send_due();
        std::mem::take(&mut *heard.lock().unwrap())
    };
    let patch = Patch::new(Some(130), 12);
    let same = [[0xb2, 0, 1], [0xb2, 32, 2], [0xc2, 12, 0], [0x92, 60, 100]];
    let on = vec![0x92, 60, 100];
    let all = [vec![0xb2, 0, 1], vec![0xb2, 32, 2], vec![0xc2, 12], on.clone()];
    rig.ports.send_patch(slot, 2, patch, true);
    assert_eq!(sings(&[]), all[..3], "it's told at once");
    assert_eq!(sings(&same), [on.clone()]);
    assert_eq!(sings(&same), all, "once: the next is somebody's own");
    rig.ports.send_patch(slot, 2, patch, true);
    assert_eq!(
        sings(&[[0xc2, 5, 0], [0xc2, 12, 0]])[3..],
        [vec![0xc2, 5], vec![0xc2, 12]],
        "another"
    );
    rig.ports.send_patch(slot, 2, patch, false);
    assert_eq!(sings(&same).len(), 7, "not ahead of anything");
    // Turned off and on again, another synth may be there.
    rig.ports.send_patch(slot, 2, patch, true);
    let opening = rig.ports.opening(slot);
    turn(false);
    turn(true);
    assert_ne!(rig.ports.opening(slot), opening);
    assert_eq!(sings(&same)[3..], all);
}

/// Heard on the control side whatever the input's settings, sysex too,
/// each stamped as it arrives; nothing after it stops listening.
#[test]
fn a_listener_hears_every_message_stamped_until_it_stops() {
    let clock = Clock::manual(7);
    let rig = Rig::with_clock(clock.clone());
    let clicks = rig.plug(PortInfo::input("", "Clock"));
    let (to, heard) = std::sync::mpsc::channel();
    rig.ports.listen(&clicks, to).unwrap();
    rig.play(&clicks, &[0xf8]);
    clock.set(9);
    rig.play(&clicks, &[0xf0, 1, 2, 3, 0xf7]);
    assert_eq!(rig.ports.listened(), 2);
    rig.ports.unlisten(&clicks);
    rig.play(&clicks, &[0xf8]);
    assert_eq!(heard.iter().collect::<Vec<_>>(), [(7, vec![0xf8]), (9, vec![0xf0, 1, 2, 3, 0xf7])]);
    assert_eq!(rig.ports.arrived(), 0, "the input is off: nothing for the audio thread");
    let (to, _) = std::sync::mpsc::channel();
    assert_eq!(
        rig.ports.listen(&"in:gone".into(), to),
        Err(MidiDeviceError::NoSuchPort { port: "in:gone".into() })
    );
}

/// A device that plays back what it hears, on a port of its own: a message
/// sent to it has come back when `send` returns.
#[test]
fn a_device_that_loops_back_what_it_hears_is_heard() {
    let computer = fake::Computer::new();
    let ports = computer.ports("studio tests", Clock::manual(0)).unwrap();
    let mut back = computer.source("Loop", "Back");
    let _loop = computer.destination("Loop", "There", move |message| back.send(message));
    let (there, back) = (PortId::from("out:Loop:There"), PortId::from("in:Loop:Back"));
    ports
        .execute(MidiDeviceAction::EnableOutput {
            port: there.clone(),
            enabled: true,
        })
        .unwrap();
    ports
        .execute(MidiDeviceAction::EnableInput {
            port: back.clone(),
            enabled: true,
        })
        .unwrap();
    let (to, heard) = std::sync::mpsc::channel();
    ports.listen(&back, to).unwrap();
    ports.send(there, vec![0x90, 60, 100]).unwrap();
    assert_eq!(heard.try_recv(), Ok((0, vec![0x90, 60, 100])));
    assert_eq!(ports.arrived(), 1, "and for the audio thread");
}

/// Two identical devices (the same client and port names): told apart by
/// number, each keeping its id while the other is away, and getting its
/// own back when plugged in again.
#[test]
fn identical_devices_keep_distinct_ids_while_one_is_away() {
    let rig = Rig::new();
    let plug = || rig.plug(PortInfo::input("", "Twin"));
    let (first, second) = (plug(), plug());
    assert_ne!(first, second, "two ids");
    assert!(second.0.ends_with(" (2)"), "the second numbered: {second:?}");
    rig.execute(MidiDeviceAction::MapInputChannel {
        port: second.clone(),
        to: Some(9),
    })
    .unwrap();
    rig.unplug(&first);
    assert!(
        rig.state().port(&second).is_some(),
        "the second keeps its id while the first is away"
    );
    assert_eq!(rig.state().input(&second).map_to, Some(9));
    assert_eq!(plug(), first, "the first gets its own id back");
    assert_eq!(rig.state().input(&second).map_to, Some(9), "the second's settings stay its");
}

/// An input that's on is opened again when its device comes back, into the
/// slot it had: a track routed to it goes on hearing it.
#[test]
fn an_input_that_is_on_is_heard_again_after_it_was_unplugged() {
    let rig = Rig::new();
    let keys = rig.plug(PortInfo::input("", "Keys"));
    rig.execute(MidiDeviceAction::EnableInput {
        port: keys.clone(),
        enabled: true,
    })
    .unwrap();
    let slot = rig.ports.input_slot(&keys);
    rig.play(&keys, &[0x90, 60, 100]);
    rig.unplug(&keys);
    assert_eq!(rig.plug(PortInfo::input("", "Keys")), keys);
    rig.play(&keys, &[0x80, 60, 0]);
    assert_eq!(rig.ports.arrived(), 2, "before and after");
    assert_eq!(rig.ports.input_slot(&keys), slot);
}

/// A listener hears its port again after it was unplugged, and after a
/// cable knocked out and back between two listings.
#[test]
fn a_listener_hears_its_port_again_after_a_replug() {
    let rig = Rig::with_clock(Clock::manual(0));
    let pedal = rig.plug(PortInfo::input("", "Pedal"));
    let (to, heard) = std::sync::mpsc::channel();
    rig.ports.listen(&pedal, to).unwrap();
    let heard = || heard.try_iter().map(|(_, bytes)| bytes).collect::<Vec<_>>();
    rig.unplug(&pedal);
    assert_eq!(rig.plug(PortInfo::input("", "Pedal")), pedal);
    rig.play(&pedal, &[0xb0, 80, 127]);
    assert_eq!(heard(), [vec![0xb0, 80, 127]], "unplugged and back");

    let was = rig.ports.plugged_as(&pedal);
    rig.made.lock().unwrap().clear();
    let mut again = rig.computer.source("Device", "Pedal");
    rig.ports.rescan().unwrap();
    assert_ne!(rig.ports.plugged_as(&pedal), was);
    again.send(&[0xb0, 81, 127]);
    assert_eq!(heard(), [vec![0xb0, 81, 127]], "knocked out and back, never seen gone");
}

/// A clock followed from the box a surface or a pedal is on: each hears
/// it, and one letting go leaves the other.
#[test]
fn everyone_listening_to_a_port_hears_it() {
    let rig = Rig::with_clock(Clock::manual(0));
    let port = rig.plug(PortInfo::input("", "Desk"));
    let (to, surface) = std::sync::mpsc::channel();
    rig.ports.listen(&port, to).unwrap();
    let (to, clock) = std::sync::mpsc::channel();
    rig.ports.listen(&port, to).unwrap();
    rig.play(&port, &[0xf8]);
    assert_eq!((surface.try_iter().count(), clock.try_iter().count()), (1, 1));
    rig.ports.unlisten(&port);
    drop(clock);
    rig.play(&port, &[0x90, 94, 127]);
    assert_eq!(surface.try_iter().count(), 1, "the surface still hears it");
    rig.unplug(&port);
    assert_eq!(rig.plug(PortInfo::input("", "Desk")), port);
    rig.play(&port, &[0x90, 94, 127]);
    assert_eq!(surface.try_iter().count(), 1, "and after a replug");
}

/// The same of an input that's on: the track hears the keyboard put back.
#[test]
fn an_input_knocked_out_and_back_between_two_listings_is_opened_again() {
    let rig = Rig::new();
    let keys = rig.plug(PortInfo::input("", "Keys"));
    rig.execute(MidiDeviceAction::EnableInput {
        port: keys.clone(),
        enabled: true,
    })
    .unwrap();
    rig.made.lock().unwrap().clear();
    let mut again = rig.computer.source("Device", "Keys");
    rig.ports.rescan().unwrap();
    again.send(&[0x90, 60, 100]);
    assert_eq!(rig.ports.arrived(), 1);
}

#[test]
fn no_sender_timer_wakeups_until_the_first_output_slot() {
    let rig = Rig::new();
    let waiting = || crate::lock(&rig.ports.inner).start_sender.is_some();
    assert!(waiting());
    let synth = rig.plug(PortInfo::output("", "Synth"));
    for _ in 0..100 {
        rig.ports.rescan().unwrap();
    }
    assert!(waiting(), "listing outputs cannot start the half-millisecond timer");
    rig.execute(MidiDeviceAction::EnableOutput {
        port: synth.clone(),
        enabled: true,
    })
    .unwrap();
    assert!(!waiting());
    rig.unplug(&synth);
    assert!(!waiting(), "a track can still write to the old slot");
}
