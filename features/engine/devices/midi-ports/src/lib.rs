//! The computer's MIDI ports ([`midi_device::MidiDevice`]) through `midir`:
//! CoreMIDI on macOS, ALSA on Linux, WinMM on Windows. Only an assembly
//! depends on it.
//!
//! - **Ports** are listed again whenever the state is asked for
//!   ([`MidiPorts::rescan`]): a port that appeared is plugged in, one that
//!   went is unplugged, its settings kept. A port's id is its direction
//!   and lasting name ([`naming`]), the one thing every backend keeps when
//!   a device is plugged back in (CoreMIDI's unique ids are new for every
//!   virtual port, ALSA's client and port numbers change, WinMM's device
//!   paths name the USB socket): `in:IAC Bus 1` on CoreMIDI and WinMM,
//!   `in:Keystation 49:Keystation 49 MIDI 1` (client and port) on ALSA.
//!   A second port of the same lasting name is `… (2)`; a port keeps its
//!   id for as long as it stays plugged in ([`ids::assign`]), and one
//!   plugged in takes the lowest number free, so two identical devices
//!   keep apart while one of them is away.
//! - **An input is opened only while it's on** (WinMM's inputs are one
//!   program's at a time). Its callback ([`Arrivals::arrive`]) runs each
//!   message through the input's settings, stamps it with the [`Clock`]
//!   and queues it; the audio thread reads each block's messages from
//!   [`InputReader::read_block`] at the frame [`stamp`]'s rule gives.
//! - **The virtual keyboard** ([`midi_device::VIRTUAL_KEYBOARD`]): an input
//!   of its own, no driver's, listed beside the hardware and on from the
//!   start, in the last input slot ([`KEYBOARD_SLOT`]). A note played into
//!   it ([`MidiDeviceAction::VirtualNote`], [`MidiPorts::play_keyboard`])
//!   is queued as a device's message is, so it routes, monitors and
//!   records like one.
//! - **Going out**, the audio thread queues a message for an output slot
//!   ([`OutputWriter::send`]); a sender thread sends it when it's due.
//!   [`MidiPorts::send`] sends now, from the control side.
//! - **Into tracks** ([`live`]): the audio thread hands each block's
//!   messages to the tracks whose MIDI input takes them, each a
//!   [`live::LiveInput`] node in the graph.
//! - **Out of tracks** ([`track_out`]): a track's MIDI to its output, a
//!   [`track_out::TrackOut`] node sending to an output slot.
//!
//! The callback and the audio thread never allocate, lock or wait: their
//! queues are preallocated rings, an input's settings one atomic word,
//! and a queue replaced when an input is opened again is handed back to
//! the control side to be freed. (midir itself allocates for a sysex
//! split over packets; sysex isn't carried.)

pub mod clock;
pub mod ids;
pub mod lead;
pub mod live;
mod naming;
pub mod queues;
pub mod settings;
pub mod stamp;
pub mod track_out;

use std::collections::BTreeMap;
use std::sync::{
    Arc, Mutex, MutexGuard, PoisonError,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::thread::JoinHandle;
use std::time::Duration;

use midi_device::{Direction, InputSettings, MidiDevice, MidiDeviceAction, MidiDeviceError, MidiState, PortId, PortInfo};
use midir::{Ignore, MidiInput, MidiInputConnection, MidiInputPort, MidiOutput, MidiOutputConnection, MidiOutputPort};

pub use clock::Clock;
pub use queues::{Arrivals, INPUT_SLOTS, InputReader, OUTPUT_SLOTS, OutputWriter, QUEUE_LEN, Stamped};

/// The input slot the virtual keyboard's messages come in on: the last, so
/// the hardware's keep the slots they had.
pub const KEYBOARD_SLOT: usize = INPUT_SLOTS - 1;

/// How long the sender thread rests between looks at its queue.
const SENDER_REST: Duration = Duration::from_micros(500);

/// The opened outputs, by slot: the sender's and the control side's.
type Outputs = Arc<Mutex<Vec<Option<MidiOutputConnection>>>>;

/// The computer's MIDI ports.
pub struct MidiPorts {
    client: String,
    clock: Clock,
    inner: Mutex<Inner>,
    outputs: Outputs,
    reader: Mutex<Option<InputReader>>,
    writer: Mutex<Option<OutputWriter>>,
    dropped_in: Arc<AtomicU64>,
    dropped_out: Arc<AtomicU64>,
    arrived: Arc<AtomicU64>,
    sending: Sending,
    /// Inputs listened to on the control side (a surface, a clock
    /// followed), by port.
    listening: Mutex<BTreeMap<PortId, MidiInputConnection<Listener>>>,
    listened: Arc<AtomicU64>,
}

/// Where a control-side listener's messages go: stamped with the clock.
struct Listener {
    to: std::sync::mpsc::Sender<(u64, Vec<u8>)>,
    clock: Clock,
    count: Arc<AtomicU64>,
}

/// Who sends the audio thread's messages when they're due.
enum Sending {
    /// A thread of its own, looking every [`SENDER_REST`].
    Thread { stop: Arc<AtomicBool>, thread: Option<JoinHandle<()>> },
    /// Whoever calls [`MidiPorts::send_due`].
    Stepped(Mutex<Sender>),
}

/// The audio thread's queued messages, and the outputs they leave by.
struct Sender {
    outgoing: rtrb::Consumer<queues::Outgoing>,
    outputs: Outputs,
}

impl Sender {
    /// Send every queued message due by `now_us`, in order; how many.
    fn send_due(&mut self, now_us: u64) -> usize {
        let mut sent = 0;
        while let Ok(message) = self.outgoing.peek() {
            if message.due_us > now_us {
                break;
            }
            let message = *message;
            let _ = self.outgoing.pop();
            let len = stamp::message_len(message.bytes[0]);
            if let Some(Some(connection)) = lock(&self.outputs).get_mut(usize::from(message.slot)) {
                let _ = connection.send(&message.bytes[..len]);
            }
            sent += 1;
        }
        sent
    }
}

struct Inner {
    state: MidiState,
    /// Each present port's id, by the backend's handle on it while it's
    /// plugged in ([`ids::assign`]): inputs, outputs.
    present: (BTreeMap<String, PortId>, BTreeMap<String, PortId>),
    input_slots: BTreeMap<PortId, usize>,
    output_slots: BTreeMap<PortId, usize>,
    settings: [Arc<AtomicU64>; INPUT_SLOTS],
    connections: BTreeMap<usize, MidiInputConnection<Arrivals>>,
    handing: queues::Handing,
    /// The virtual keyboard's end of its queue: what a note played into it
    /// arrives through.
    keyboard: Arrivals,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn driver(why: impl std::fmt::Display) -> MidiDeviceError {
    MidiDeviceError::Driver(why.to_string())
}

/// The ports present now, each with its id and midir's handle on it.
struct Listed {
    inputs: Vec<(PortInfo, MidiInputPort)>,
    outputs: Vec<(PortInfo, MidiOutputPort)>,
}

impl MidiPorts {
    /// The ports, as the MIDI client `client`, stamping by `clock`; a
    /// thread of their own sends the audio thread's messages when due.
    pub fn new(client: &str, clock: Clock) -> Result<MidiPorts, MidiDeviceError> {
        MidiPorts::make(client, clock, true)
    }

    /// The same, sending the audio thread's messages only when
    /// [`MidiPorts::send_due`] is called: a test steps it with its clock.
    pub fn stepped(client: &str, clock: Clock) -> Result<MidiPorts, MidiDeviceError> {
        MidiPorts::make(client, clock, false)
    }

    fn make(client: &str, clock: Clock, threaded: bool) -> Result<MidiPorts, MidiDeviceError> {
        let (reader, mut handing) = queues::reader();
        let (dropped_in, arrived) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        let settings: [Arc<AtomicU64>; INPUT_SLOTS] = std::array::from_fn(|_| Arc::new(AtomicU64::new(0)));
        // The virtual keyboard: its queue handed to the audio thread now,
        // its port listed and on.
        let (keyboard, queue) = queues::input_queue(settings[KEYBOARD_SLOT].clone(), clock.clone(), dropped_in.clone(), arrived.clone());
        handing
            .to_audio
            .push(queues::Handoff { slot: KEYBOARD_SLOT, queue })
            .map_err(|_| driver("the audio thread's hand-over is full"))?;
        let keys = PortInfo::virtual_keyboard();
        let mut state = MidiState::default().plugged(keys.clone());
        state.inputs.insert(keys.id.clone(), InputSettings { enabled: true, ..InputSettings::default() });
        let dropped_out = Arc::new(AtomicU64::new(0));
        let (writer, outgoing) = queues::writer(dropped_out.clone());
        let outputs: Outputs = Arc::new(Mutex::new((0..OUTPUT_SLOTS).map(|_| None).collect()));
        let sender = Sender {
            outgoing,
            outputs: outputs.clone(),
        };
        let sending = if threaded {
            let stop = Arc::new(AtomicBool::new(false));
            let (looking, clock) = (stop.clone(), clock.clone());
            let thread = std::thread::Builder::new()
                .name("midi out".into())
                .spawn(move || send_when_due(sender, &looking, &clock))
                .map_err(driver)?;
            Sending::Thread { stop, thread: Some(thread) }
        } else {
            Sending::Stepped(Mutex::new(sender))
        };
        let ports = MidiPorts {
            client: client.to_string(),
            clock,
            inner: Mutex::new(Inner {
                state,
                present: Default::default(),
                input_slots: BTreeMap::from([(keys.id, KEYBOARD_SLOT)]),
                output_slots: BTreeMap::new(),
                settings,
                connections: BTreeMap::new(),
                handing,
                keyboard,
            }),
            outputs,
            reader: Mutex::new(Some(reader)),
            writer: Mutex::new(Some(writer)),
            dropped_in,
            dropped_out,
            arrived,
            sending,
            listening: Mutex::new(BTreeMap::new()),
            listened: Arc::new(AtomicU64::new(0)),
        };
        ports.rescan()?;
        Ok(ports)
    }

    /// The clock messages are stamped by.
    pub fn clock(&self) -> &Clock {
        &self.clock
    }

    /// Send every message the audio thread queued that's due by the clock
    /// now; how many. `None` when a thread of their own sends them
    /// ([`MidiPorts::new`]).
    pub fn send_due(&self) -> Option<usize> {
        match &self.sending {
            Sending::Stepped(sender) => Some(lock(sender).send_due(self.clock.now_us())),
            Sending::Thread { .. } => None,
        }
    }

    /// The audio thread's end of the inputs: once.
    pub fn take_reader(&self) -> Option<InputReader> {
        lock(&self.reader).take()
    }

    /// The audio thread's end of the outputs: once.
    pub fn take_writer(&self) -> Option<OutputWriter> {
        lock(&self.writer).take()
    }

    /// The slot [`InputReader::read_block`] says an input's messages came
    /// in on, once it has been on.
    pub fn input_slot(&self, port: &PortId) -> Option<usize> {
        lock(&self.inner).input_slots.get(port).copied()
    }

    /// The slot to give [`OutputWriter::send`] for an output, once it has
    /// been on.
    pub fn output_slot(&self, port: &PortId) -> Option<usize> {
        lock(&self.inner).output_slots.get(port).copied()
    }

    /// Hear `port` on the control side: each message (sysex too), stamped
    /// with the clock as it arrives, sent to `to`. Apart from the audio
    /// thread's inputs, and whatever the input's settings say: a control
    /// surface, a clock followed. This path allocates (it isn't the
    /// audio thread's). Listening again replaces the listener.
    pub fn listen(&self, port: &PortId, to: std::sync::mpsc::Sender<(u64, Vec<u8>)>) -> Result<(), MidiDeviceError> {
        let listed = self.list()?;
        let (_, found) = listed
            .inputs
            .iter()
            .find(|(info, _)| info.id == *port)
            .ok_or_else(|| MidiDeviceError::NoSuchPort { port: port.clone() })?;
        let mut input = MidiInput::new(&self.client).map_err(driver)?;
        input.ignore(Ignore::None);
        let listener = Listener {
            to,
            clock: self.clock.clone(),
            count: self.listened.clone(),
        };
        let connection = input
            .connect(found, "studio listens", |_, bytes, listener: &mut Listener| {
                let at = listener.clock.now_us();
                if listener.to.send((at, bytes.to_vec())).is_ok() {
                    listener.count.fetch_add(1, Ordering::Release);
                }
            }, listener)
            .map_err(driver)?;
        lock(&self.listening).insert(port.clone(), connection);
        Ok(())
    }

    /// Stop hearing `port` on the control side.
    pub fn unlisten(&self, port: &PortId) {
        lock(&self.listening).remove(port);
    }

    /// Messages heard by control-side listeners since the start.
    pub fn listened(&self) -> u64 {
        self.listened.load(Ordering::Acquire)
    }

    /// Play `bytes` (one message, status first) into the virtual keyboard
    /// now: through its settings, stamped, queued as a device's message
    /// is. Nothing while it's off.
    pub fn play_keyboard(&self, bytes: &[u8]) {
        lock(&self.inner).keyboard.arrive(bytes);
    }

    /// The ports and settings as last listed, without listing them again.
    pub fn listed(&self) -> MidiState {
        lock(&self.inner).state.clone()
    }

    /// Messages queued for the audio thread since the start, every input.
    pub fn arrived(&self) -> u64 {
        self.arrived.load(Ordering::Acquire)
    }

    /// Messages dropped because a queue was full: coming in, going out.
    pub fn dropped(&self) -> (u64, u64) {
        (self.dropped_in.load(Ordering::Relaxed), self.dropped_out.load(Ordering::Relaxed))
    }

    /// The ports present now, each named ([`naming`]) and given its id
    /// ([`ids::assign`]); the ids remembered for the next listing. Our own
    /// client's ports (ALSA lists the ones midir makes to connect) aren't
    /// devices and aren't listed.
    fn list(&self) -> Result<Listed, MidiDeviceError> {
        let input = MidiInput::new(&self.client).map_err(driver)?;
        let output = MidiOutput::new(&self.client).map_err(driver)?;
        let names = naming::Names::open()?;
        let named = |handle: String, full: Result<String, midir::PortInfoError>| {
            full.ok().and_then(|full| names.naming(&handle, &full, &self.client)).map(|naming| (handle, naming))
        };
        let ins: Vec<_> = input
            .ports()
            .into_iter()
            .filter_map(|port| named(port.id(), input.port_name(&port)).map(|named| (named, port)))
            .collect();
        let outs: Vec<_> = output
            .ports()
            .into_iter()
            .filter_map(|port| named(port.id(), output.port_name(&port)).map(|named| (named, port)))
            .collect();
        let mut inner = lock(&self.inner);
        let (inputs, present_in) = identify(Direction::Input, ins, &inner.present.0);
        let (outputs, present_out) = identify(Direction::Output, outs, &inner.present.1);
        inner.present = (present_in, present_out);
        Ok(Listed { inputs, outputs })
    }

    /// List the ports again: those that appeared plugged in, those gone
    /// unplugged (closed, their settings kept); then every port opened or
    /// closed as its settings say.
    pub fn rescan(&self) -> Result<(), MidiDeviceError> {
        let listed = self.list()?;
        let mut inner = lock(&self.inner);
        let present: Vec<&PortId> = listed.inputs.iter().map(|(info, _)| &info.id).chain(listed.outputs.iter().map(|(info, _)| &info.id)).collect();
        // The virtual keyboard is never unplugged: no driver lists it.
        let gone: Vec<PortId> = inner
            .state
            .ports
            .iter()
            .filter(|port| !port.is_virtual_keyboard())
            .map(|port| port.id.clone())
            .filter(|id| !present.contains(&id))
            .collect();
        for id in gone {
            inner.state = inner.state.unplugged(&id)?;
            if let Some(slot) = inner.input_slots.get(&id).copied() {
                inner.connections.remove(&slot);
            }
            if let Some(slot) = inner.output_slots.get(&id).copied() {
                lock(&self.outputs)[slot] = None;
            }
        }
        for (info, _) in &listed.inputs {
            if inner.state.port(&info.id) != Some(info) {
                inner.state = inner.state.plugged(info.clone());
            }
        }
        for (info, _) in &listed.outputs {
            if inner.state.port(&info.id) != Some(info) {
                inner.state = inner.state.plugged(info.clone());
            }
        }
        self.reconcile(&mut inner, &listed)
    }

    /// Open every port that's on and present, close every one that isn't;
    /// each open input's settings where its callback reads them.
    fn reconcile(&self, inner: &mut Inner, listed: &Listed) -> Result<(), MidiDeviceError> {
        while inner.handing.back.pop().is_ok() {}
        let keyboard = inner.state.input(&PortId(midi_device::VIRTUAL_KEYBOARD.into()));
        inner.settings[KEYBOARD_SLOT].store(settings::pack(keyboard), Ordering::Release);
        let mut problems = Vec::new();
        for (info, port) in &listed.inputs {
            let settings = inner.state.input(&info.id);
            let slot = match inner.input_slots.get(&info.id) {
                Some(slot) => Some(*slot),
                None if settings.enabled => match free_slot(&inner.input_slots) {
                    Some(slot) => {
                        inner.input_slots.insert(info.id.clone(), slot);
                        Some(slot)
                    }
                    None => {
                        problems.push(format!("{}: only {KEYBOARD_SLOT} inputs can be open", info.name));
                        None
                    }
                },
                None => None,
            };
            let Some(slot) = slot else { continue };
            inner.settings[slot].store(settings::pack(settings), Ordering::Release);
            match (settings.enabled, inner.connections.contains_key(&slot)) {
                (true, false) => match self.open_input(inner, slot, port) {
                    Ok(connection) => {
                        inner.connections.insert(slot, connection);
                    }
                    Err(why) => problems.push(format!("{}: {why}", info.name)),
                },
                (false, true) => {
                    inner.connections.remove(&slot);
                }
                _ => {}
            }
        }
        for (info, port) in &listed.outputs {
            let enabled = inner.state.output(&info.id).enabled;
            let slot = match inner.output_slots.get(&info.id) {
                Some(slot) => *slot,
                None if enabled && inner.output_slots.len() < OUTPUT_SLOTS => {
                    let slot = inner.output_slots.len();
                    inner.output_slots.insert(info.id.clone(), slot);
                    slot
                }
                None if enabled => {
                    problems.push(format!("{}: only {OUTPUT_SLOTS} outputs can be open", info.name));
                    continue;
                }
                None => continue,
            };
            let mut outputs = lock(&self.outputs);
            match (enabled, outputs[slot].is_some()) {
                (true, false) => match MidiOutput::new(&self.client).map_err(driver).and_then(|out| out.connect(port, "studio out").map_err(driver)) {
                    Ok(connection) => outputs[slot] = Some(connection),
                    Err(why) => problems.push(format!("{}: {why}", info.name)),
                },
                (false, true) => outputs[slot] = None,
                _ => {}
            }
        }
        if problems.is_empty() { Ok(()) } else { Err(MidiDeviceError::Driver(problems.join("; "))) }
    }

    /// Open `port` into a new queue for `slot`, handed to the audio thread.
    fn open_input(&self, inner: &mut Inner, slot: usize, port: &MidiInputPort) -> Result<MidiInputConnection<Arrivals>, MidiDeviceError> {
        let mut input = MidiInput::new(&self.client).map_err(driver)?;
        input.ignore(Ignore::None);
        let (arrivals, queue) = queues::input_queue(inner.settings[slot].clone(), self.clock.clone(), self.dropped_in.clone(), self.arrived.clone());
        let connection = input
            .connect(port, "studio in", |_, bytes, arrivals: &mut Arrivals| arrivals.arrive(bytes), arrivals)
            .map_err(driver)?;
        inner
            .handing
            .to_audio
            .push(queues::Handoff { slot, queue })
            .map_err(|_| driver("the audio thread hasn't taken the inputs opened before"))?;
        Ok(connection)
    }
}

impl MidiDevice for MidiPorts {
    fn name(&self) -> String {
        format!("MIDI ports ({})", self.client)
    }

    /// The ports listed again, and every port's settings.
    fn state(&self) -> MidiState {
        let _ = self.rescan();
        lock(&self.inner).state.clone()
    }

    /// The settings changed by the contract's rule, then the ports opened
    /// or closed to match. A port that won't open keeps its settings and
    /// says why (`Driver`).
    fn execute(&self, action: MidiDeviceAction) -> Result<(), MidiDeviceError> {
        {
            let mut inner = lock(&self.inner);
            inner.state = inner.state.apply(&action)?;
            // A note into the virtual keyboard: played, no port to open.
            if let MidiDeviceAction::VirtualNote { note, velocity, channel, on } = action {
                inner.keyboard.arrive(&midi_device::note_message(note, velocity, channel, on));
                return Ok(());
            }
        }
        self.rescan()
    }

    fn send(&self, port: PortId, message: Vec<u8>) -> Result<(), MidiDeviceError> {
        let slot = {
            let inner = lock(&self.inner);
            inner.state.check_send(&port, &message)?;
            inner.output_slots.get(&port).copied()
        };
        let mut outputs = lock(&self.outputs);
        let connection = slot.and_then(|slot| outputs[slot].as_mut()).ok_or_else(|| driver(format!("{} isn't open", port.0)))?;
        connection.send(&message).map_err(driver)
    }
}

/// The lowest input slot no port holds, the keyboard's aside.
fn free_slot(slots: &BTreeMap<PortId, usize>) -> Option<usize> {
    (0..KEYBOARD_SLOT).find(|slot| !slots.values().any(|held| held == slot))
}

/// Each listed port's [`PortInfo`] (its id by [`ids::assign`]) with
/// midir's handle on it, and the ids by the backend's handle.
fn identify<P>(direction: Direction, ports: Vec<((String, naming::Naming), P)>, before: &BTreeMap<String, PortId>) -> (Vec<(PortInfo, P)>, BTreeMap<String, PortId>) {
    let keys: Vec<(&str, &str)> = ports.iter().map(|((handle, naming), _)| (handle.as_str(), naming.lasting.as_str())).collect();
    let assigned = ids::assign(direction, &keys, before);
    let present = keys.iter().map(|(handle, _)| (*handle).to_string()).zip(assigned.iter().cloned()).collect();
    let listed = assigned
        .into_iter()
        .zip(ports)
        .map(|(id, ((_, naming), port))| {
            let info = PortInfo {
                id,
                name: naming.shown,
                direction,
                virtual_port: false,
            };
            (info, port)
        })
        .collect();
    (listed, present)
}

/// The sender thread: each queued message sent to its output when due.
fn send_when_due(mut sender: Sender, stop: &AtomicBool, clock: &Clock) {
    while !stop.load(Ordering::Acquire) {
        sender.send_due(clock.now_us());
        std::thread::sleep(SENDER_REST);
    }
}

impl Drop for MidiPorts {
    fn drop(&mut self) {
        if let Sending::Thread { stop, thread } = &mut self.sending {
            stop.store(true, Ordering::Release);
            if let Some(thread) = thread.take() {
                let _ = thread.join();
            }
        }
    }
}

#[cfg(test)]
architect::rt::count_allocations!();

#[cfg(test)]
mod tests {
    mod conformance;
    mod ports;

    use super::*;

    /// A message's whole way, once everything is made: it arrives, the
    /// audio thread reads its block and hands it to a track's tap; one goes
    /// out. None of it allocates or frees.
    #[test]
    fn the_callback_s_and_the_audio_thread_s_work_allocates_nothing() {
        let clock = Clock::manual(0);
        let on = settings::pack(midi_device::InputSettings { enabled: true, ..Default::default() });
        let (mut arrivals, queue) = queues::input_queue(Arc::new(AtomicU64::new(on)), clock.clone(), Arc::default(), Arc::default());
        let (reader, mut handing) = queues::reader();
        assert!(handing.to_audio.push(queues::Handoff { slot: 0, queue }).is_ok());
        let (mut midi_in, mut control) = live::midi_in();
        assert!(control.give_reader(reader, clock.clone()));
        let (_, mut node, _) = control.tap(live::Route { slot: None, channel: None }, live::Heard::Always).unwrap();
        let (mut writer, _outgoing) = queues::writer(Arc::default());
        midi_in.block(480, 48_000);
        let format = processor::Format { max_frames: 480, channels: 2, events: 64 };
        let mut rig = processor::Rig::new(&node, &format);
        let block = time::Block::new(0, 480, time::SampleRate::constant(48_000));
        architect::rt::assert_no_alloc(|| {
            clock.set(2_000);
            arrivals.arrive(&[0x90, 60, 100]);
            clock.set(10_000);
            midi_in.block(480, 48_000);
            rig.clear_inputs(480);
            rig.run(&mut node, &block);
            writer.send(0, 10_000, 480, 48_000, midi::MidiEvent::note_on(5, 0, 60, 100));
        });
        assert_eq!(rig.output::<midi::Midi>(0).unwrap().len(), 1, "the note reached the track");
    }
}
