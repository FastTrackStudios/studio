//! The computer's MIDI ports ([`midi_device::MidiDevice`]) through `midir`:
//! CoreMIDI on macOS, ALSA on Linux, WinMM on Windows. Only an assembly
//! depends on it.
//!
//! - **Ports** are listed again whenever the state is asked for
//!   ([`MidiPorts::rescan`]): a port that appeared is plugged in, one that
//!   went is unplugged, its settings kept. A port's id is its direction
//!   and name (`in:IAC Bus 1`; a second port of the same name `… (2)`):
//!   the one thing every backend keeps when a device is plugged back in
//!   (CoreMIDI's unique ids are new for every virtual port, ALSA's client
//!   and port numbers change, WinMM has none).
//! - **An input is opened only while it's on** (WinMM's inputs are one
//!   program's at a time). Its callback ([`Arrivals::arrive`]) runs each
//!   message through the input's settings, stamps it with the [`Clock`]
//!   and queues it; the audio thread reads each block's messages from
//!   [`InputReader::read_block`] at the frame [`stamp`]'s rule gives.
//! - **Going out**, the audio thread queues a message for an output slot
//!   ([`OutputWriter::send`]); a sender thread sends it when it's due.
//!   [`MidiPorts::send`] sends now, from the control side.
//! - **Into tracks** ([`live`]): the audio thread hands each block's
//!   messages to the tracks whose MIDI input takes them, each a
//!   [`live::LiveInput`] node in the graph.
//!
//! The callback and the audio thread never allocate, lock or wait: their
//! queues are preallocated rings, an input's settings one atomic word,
//! and a queue replaced when an input is opened again is handed back to
//! the control side to be freed. (midir itself allocates for a sysex
//! split over packets; sysex isn't carried.)

pub mod clock;
pub mod lead;
pub mod live;
pub mod queues;
pub mod settings;
pub mod stamp;

use std::collections::BTreeMap;
use std::sync::{
    Arc, Mutex, MutexGuard, PoisonError,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::thread::JoinHandle;
use std::time::Duration;

use midi_device::{Direction, MidiDevice, MidiDeviceAction, MidiDeviceError, MidiState, PortId, PortInfo};
use midir::{Ignore, MidiInput, MidiInputConnection, MidiInputPort, MidiOutput, MidiOutputConnection, MidiOutputPort};

pub use clock::Clock;
pub use queues::{Arrivals, INPUT_SLOTS, InputReader, OUTPUT_SLOTS, OutputWriter, QUEUE_LEN, Stamped};

/// How long the sender thread rests between looks at its queue.
const SENDER_REST: Duration = Duration::from_micros(500);

/// The computer's MIDI ports.
pub struct MidiPorts {
    client: String,
    clock: Clock,
    inner: Mutex<Inner>,
    outputs: Arc<Mutex<Vec<Option<MidiOutputConnection>>>>,
    reader: Mutex<Option<InputReader>>,
    writer: Mutex<Option<OutputWriter>>,
    dropped_in: Arc<AtomicU64>,
    dropped_out: Arc<AtomicU64>,
    arrived: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    sender: Option<JoinHandle<()>>,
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

struct Inner {
    state: MidiState,
    input_slots: BTreeMap<PortId, usize>,
    output_slots: BTreeMap<PortId, usize>,
    settings: [Arc<AtomicU64>; INPUT_SLOTS],
    connections: BTreeMap<usize, MidiInputConnection<Arrivals>>,
    handing: queues::Handing,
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

/// Whether port names end in ALSA's client and port numbers.
const ALSA: bool = cfg!(target_os = "linux");

/// A port's name without the client and port numbers ALSA ends it with
/// (`Keystation:Keystation MIDI 1 24:0`): they change when it's plugged
/// in again. Other backends' names are kept whole.
fn lasting_name(name: &str, alsa: bool) -> &str {
    if !alsa {
        return name;
    }
    let Some((rest, numbers)) = name.rsplit_once(' ') else { return name };
    let numbered = numbers
        .split_once(':')
        .is_some_and(|(client, port)| !client.is_empty() && !port.is_empty() && client.chars().chain(port.chars()).all(|c| c.is_ascii_digit()));
    if numbered { rest } else { name }
}

/// Ids for ports in the order they're listed: direction and lasting name
/// ([`lasting_name`]), a second of the same name numbered.
fn ids(direction: Direction, names: &[String]) -> Vec<PortId> {
    ids_of(direction, names, ALSA)
}

fn ids_of(direction: Direction, names: &[String], alsa: bool) -> Vec<PortId> {
    let prefix = match direction {
        Direction::Input => "in",
        Direction::Output => "out",
    };
    let mut seen: BTreeMap<&str, u32> = BTreeMap::new();
    names
        .iter()
        .map(|name| {
            let name = lasting_name(name, alsa);
            let count = seen.entry(name).or_insert(0);
            *count += 1;
            match *count {
                1 => PortId(format!("{prefix}:{name}")),
                n => PortId(format!("{prefix}:{name} ({n})")),
            }
        })
        .collect()
}

impl MidiPorts {
    /// The ports, as the MIDI client `client`, stamping by `clock`.
    pub fn new(client: &str, clock: Clock) -> Result<MidiPorts, MidiDeviceError> {
        let (reader, handing) = queues::reader();
        let dropped_out = Arc::new(AtomicU64::new(0));
        let (writer, outgoing) = queues::writer(dropped_out.clone());
        let outputs = Arc::new(Mutex::new((0..OUTPUT_SLOTS).map(|_| None).collect::<Vec<_>>()));
        let stop = Arc::new(AtomicBool::new(false));
        let sender = {
            let (outputs, stop, clock) = (outputs.clone(), stop.clone(), clock.clone());
            std::thread::Builder::new()
                .name("midi out".into())
                .spawn(move || send_when_due(outgoing, &outputs, &stop, &clock))
                .map_err(driver)?
        };
        let ports = MidiPorts {
            client: client.to_string(),
            clock,
            inner: Mutex::new(Inner {
                state: MidiState::default(),
                input_slots: BTreeMap::new(),
                output_slots: BTreeMap::new(),
                settings: std::array::from_fn(|_| Arc::new(AtomicU64::new(0))),
                connections: BTreeMap::new(),
                handing,
            }),
            outputs,
            reader: Mutex::new(Some(reader)),
            writer: Mutex::new(Some(writer)),
            dropped_in: Arc::new(AtomicU64::new(0)),
            dropped_out,
            arrived: Arc::new(AtomicU64::new(0)),
            stop,
            sender: Some(sender),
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

    fn list(&self) -> Result<Listed, MidiDeviceError> {
        let input = MidiInput::new(&self.client).map_err(driver)?;
        let output = MidiOutput::new(&self.client).map_err(driver)?;
        let in_ports = input.ports();
        let out_ports = output.ports();
        let in_names: Vec<String> = in_ports.iter().map(|port| input.port_name(port).unwrap_or_default()).collect();
        let out_names: Vec<String> = out_ports.iter().map(|port| output.port_name(port).unwrap_or_default()).collect();
        let info = |id: PortId, name: &String, direction| PortInfo {
            id,
            name: name.clone(),
            direction,
            virtual_port: false,
        };
        Ok(Listed {
            inputs: ids(Direction::Input, &in_names)
                .into_iter()
                .zip(&in_names)
                .zip(in_ports)
                .map(|((id, name), port)| (info(id, name, Direction::Input), port))
                .collect(),
            outputs: ids(Direction::Output, &out_names)
                .into_iter()
                .zip(&out_names)
                .zip(out_ports)
                .map(|((id, name), port)| (info(id, name, Direction::Output), port))
                .collect(),
        })
    }

    /// List the ports again: those that appeared plugged in, those gone
    /// unplugged (closed, their settings kept); then every port opened or
    /// closed as its settings say.
    pub fn rescan(&self) -> Result<(), MidiDeviceError> {
        let listed = self.list()?;
        let mut inner = lock(&self.inner);
        let present: Vec<&PortId> = listed.inputs.iter().map(|(info, _)| &info.id).chain(listed.outputs.iter().map(|(info, _)| &info.id)).collect();
        let gone: Vec<PortId> = inner.state.ports.iter().map(|port| port.id.clone()).filter(|id| !present.contains(&id)).collect();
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
        let mut problems = Vec::new();
        for (info, port) in &listed.inputs {
            let settings = inner.state.input(&info.id);
            let slot = match inner.input_slots.get(&info.id) {
                Some(slot) => Some(*slot),
                None if settings.enabled && inner.input_slots.len() < INPUT_SLOTS => {
                    let slot = inner.input_slots.len();
                    inner.input_slots.insert(info.id.clone(), slot);
                    Some(slot)
                }
                None if settings.enabled => {
                    problems.push(format!("{}: only {INPUT_SLOTS} inputs can be open", info.name));
                    None
                }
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

/// The sender thread: each queued message sent to its output when due.
fn send_when_due(mut outgoing: rtrb::Consumer<queues::Outgoing>, outputs: &Mutex<Vec<Option<MidiOutputConnection>>>, stop: &AtomicBool, clock: &Clock) {
    while !stop.load(Ordering::Acquire) {
        let now = clock.now_us();
        while let Ok(message) = outgoing.peek() {
            if message.due_us > now {
                break;
            }
            let message = *message;
            let _ = outgoing.pop();
            let len = stamp::message_len(message.bytes[0]);
            if let Some(Some(connection)) = lock(outputs).get_mut(usize::from(message.slot)) {
                let _ = connection.send(&message.bytes[..len]);
            }
        }
        std::thread::sleep(SENDER_REST);
    }
}

impl Drop for MidiPorts {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(sender) = self.sender.take() {
            let _ = sender.join();
        }
    }
}

#[cfg(test)]
architect::rt::count_allocations!();

#[cfg(test)]
mod tests {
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

    #[test]
    fn a_port_s_id_is_its_direction_and_lasting_name() {
        let alsa = ["Midi Through:Midi Through Port-0 14:0", "Keystation:Keystation MIDI 1 24:0", "Keystation:Keystation MIDI 1 28:0"].map(String::from);
        let ids: Vec<String> = ids_of(Direction::Input, &alsa, true).into_iter().map(|id| id.0).collect();
        assert_eq!(ids, ["in:Midi Through:Midi Through Port-0", "in:Keystation:Keystation MIDI 1", "in:Keystation:Keystation MIDI 1 (2)"]);
        let elsewhere = ["IAC Driver Bus 1", "Ratio 3:2", "IAC Driver Bus 1"].map(String::from);
        let ids: Vec<String> = ids_of(Direction::Output, &elsewhere, false).into_iter().map(|id| id.0).collect();
        assert_eq!(ids, ["out:IAC Driver Bus 1", "out:Ratio 3:2", "out:IAC Driver Bus 1 (2)"], "kept whole off ALSA");
    }
}
