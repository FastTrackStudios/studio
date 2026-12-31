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
//! - **In a test**, [`fake::Computer`] stands in for midir and the OS: the
//!   same ports over devices the test plugs in, with nothing to wait for.
//!
//! The callback and the audio thread never allocate, lock or wait: their
//! queues are preallocated rings, an input's settings one atomic word,
//! and a queue replaced when an input is opened again is handed back to
//! the control side to be freed. (midir itself allocates for a sysex
//! split over packets; sysex isn't carried.)

pub mod clock;
mod driver;
pub mod fake;
pub mod ids;
pub mod lead;
pub mod live;
mod naming;
pub mod queues;
pub mod settings;
pub mod stamp;
mod system;
pub mod track_out;

use std::collections::BTreeMap;
use std::sync::{
    Arc, Mutex, MutexGuard, PoisonError,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::thread::JoinHandle;
use std::time::Duration;

use driver::{Driver, Found, InputPort, Listing, OpenInput, OpenOutput, OutputPort};
use midi_device::{Direction, InputSettings, MidiDevice, MidiDeviceAction, MidiDeviceError, MidiState, PortId, PortInfo};

pub use clock::Clock;
pub use queues::{Arrivals, INPUT_SLOTS, InputReader, OUTPUT_SLOTS, OutputWriter, QUEUE_LEN, Stamped};
pub use track_out::Patch;

/// The input slot the virtual keyboard's messages come in on: the last, so
/// the hardware's keep the slots they had.
pub const KEYBOARD_SLOT: usize = INPUT_SLOTS - 1;

/// How long the sender thread rests between looks at its queue.
const SENDER_REST: Duration = Duration::from_micros(500);

/// The opened outputs: the sender's and the control side's.
type Outputs = Arc<Mutex<Opened>>;

/// The outputs, by slot.
struct Opened {
    connections: Vec<Option<Box<dyn OpenOutput>>>,
    /// How many times each has been opened.
    openings: Vec<u32>,
    /// The patch each channel was put on ahead of its song, and until when
    /// (µs) that song's own is taken for the same one.
    ahead: Vec<[Option<(Patch, u64)>; 16]>,
}

/// How long after a patch goes ahead its song may say it again unheard: a
/// synth told twice loads it twice. Past the longest lead and what the
/// sound card holds back.
const AHEAD_US: u64 = 3_000_000;

impl Opened {
    fn none() -> Opened {
        Opened {
            connections: (0..OUTPUT_SLOTS).map(|_| None).collect(),
            openings: vec![0; OUTPUT_SLOTS],
            ahead: vec![[None; 16]; OUTPUT_SLOTS],
        }
    }

    /// Whether `bytes`, due at `now_us`, only says again what went ahead.
    fn went_ahead(&mut self, slot: usize, bytes: [u8; 3], now_us: u64) -> bool {
        let [status, first, value] = bytes;
        if !(0x80..0xf0).contains(&status) {
            return false;
        }
        let Some(ahead) = self.ahead.get_mut(slot).map(|channels| &mut channels[usize::from(status & 0x0f)]) else {
            return false;
        };
        let Some((patch, until)) = *ahead else { return false };
        let (over, same) = match (status & 0xf0, first) {
            _ if now_us > until => (true, false),
            (0xb0, 0) => (patch.high != Some(value), patch.high == Some(value)),
            (0xb0, 32) => (patch.low != Some(value), patch.low == Some(value)),
            (0xc0, program) => (true, program == patch.program),
            (0x90, _) => (value > 0, false),
            _ => (false, false),
        };
        if over {
            *ahead = None;
        }
        same
    }
}

/// The computer's MIDI ports.
pub struct MidiPorts {
    driver: Box<dyn Driver>,
    client: String,
    clock: Clock,
    inner: Mutex<Inner>,
    outputs: Outputs,
    reader: Mutex<Option<InputReader>>,
    writer: Mutex<Option<OutputWriter>>,
    dropped_in: Arc<AtomicU64>,
    dropped_out: Arc<AtomicU64>,
    arrived: Arc<AtomicU64>,
    /// What the audio thread sends, and patches, are kept in.
    held: Arc<AtomicBool>,
    sending: Sending,
    /// Inputs listened to on the control side (a surface, a clock
    /// followed), by port: kept while it's unplugged, heard again after.
    listening: Mutex<BTreeMap<PortId, Listener>>,
    listened: Arc<AtomicU64>,
}

/// Everyone who hears one port: a footswitch, a surface and a followed
/// clock may be one box. One whose receiver is dropped goes at the next
/// message.
type Hearers = Arc<Mutex<Vec<std::sync::mpsc::Sender<(u64, Vec<u8>)>>>>;

/// Who hears an input on the control side.
struct Listener {
    to: Hearers,
    /// Its connection, and the handle it was made by; none while the port
    /// is unplugged.
    open: Option<(String, OpenInput)>,
}

/// Who sends the audio thread's messages when they're due.
enum Sending {
    /// A thread of its own, looking every [`SENDER_REST`].
    Thread {
        stop: Arc<AtomicBool>,
        thread: Option<JoinHandle<()>>,
    },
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
            let (mut outputs, slot) = (lock(&self.outputs), usize::from(message.slot));
            if !outputs.went_ahead(slot, message.bytes, now_us)
                && let Some(Some(connection)) = outputs.connections.get_mut(slot)
            {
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
    /// A writer cannot address an output until its first slot exists.
    /// Slots persist across disconnects, so once started we must keep
    /// draining even if every physical port goes away.
    start_sender: Option<std::sync::mpsc::Sender<()>>,
    settings: [Arc<AtomicU64>; INPUT_SLOTS],
    connections: BTreeMap<usize, OpenInput>,
    /// The handle each open port was opened by. A port plugged out and in
    /// again between two listings has its id again and another handle: what
    /// was opened by the old one is dead.
    opened_by: BTreeMap<PortId, String>,
    handing: queues::Handing,
    /// The virtual keyboard's end of its queue: what a note played into it
    /// arrives through.
    keyboard: Arrivals,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn driver_error(why: impl std::fmt::Display) -> MidiDeviceError {
    MidiDeviceError::Driver { why: why.to_string() }
}

/// The ports present now, each with its id and what opens it.
struct Listed {
    inputs: Vec<(PortInfo, Box<dyn InputPort>)>,
    outputs: Vec<(PortInfo, Box<dyn OutputPort>)>,
}

impl MidiPorts {
    /// The ports, as the MIDI client `client`, stamping by `clock`; a
    /// thread of their own sends the audio thread's messages when due.
    pub fn new(client: &str, clock: Clock) -> Result<MidiPorts, MidiDeviceError> {
        MidiPorts::on(Box::new(system::System), client, clock, true)
    }

    /// The same, sending the audio thread's messages only when
    /// [`MidiPorts::send_due`] is called: a test steps it with its clock.
    pub fn stepped(client: &str, clock: Clock) -> Result<MidiPorts, MidiDeviceError> {
        MidiPorts::on(Box::new(system::System), client, clock, false)
    }

    /// The ports `driver` lists.
    pub(crate) fn on(driver: Box<dyn Driver>, client: &str, clock: Clock, threaded: bool) -> Result<MidiPorts, MidiDeviceError> {
        let (reader, mut handing) = queues::reader();
        let (dropped_in, arrived) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        let settings: [Arc<AtomicU64>; INPUT_SLOTS] = std::array::from_fn(|_| Arc::new(AtomicU64::new(0)));
        // The virtual keyboard: its queue handed to the audio thread now,
        // its port listed and on.
        let (keyboard, queue) = queues::input_queue(settings[KEYBOARD_SLOT].clone(), clock.clone(), dropped_in.clone(), arrived.clone());
        handing
            .to_audio
            .push(queues::Handoff {
                slot: KEYBOARD_SLOT,
                queue,
            })
            .map_err(|_| driver_error("the audio thread's hand-over is full"))?;
        let keys = PortInfo::virtual_keyboard();
        let mut state = MidiState::default().plugged(keys.clone());
        state.inputs.insert(
            keys.id.clone(),
            InputSettings {
                enabled: true,
                ..InputSettings::default()
            },
        );
        let dropped_out = Arc::new(AtomicU64::new(0));
        let held = Arc::new(AtomicBool::new(false));
        let (writer, outgoing) = queues::writer(dropped_out.clone(), held.clone());
        let outputs: Outputs = Arc::new(Mutex::new(Opened::none()));
        let sender = Sender {
            outgoing,
            outputs: outputs.clone(),
        };
        let mut start_sender = None;
        let sending = if threaded {
            let stop = Arc::new(AtomicBool::new(false));
            let (looking, clock) = (stop.clone(), clock.clone());
            let (start, ready) = std::sync::mpsc::channel();
            start_sender = Some(start);
            let thread = std::thread::Builder::new()
                .name("midi out".into())
                .spawn(move || {
                    if ready.recv().is_ok() {
                        send_when_due(sender, &looking, &clock);
                    }
                })
                .map_err(driver_error)?;
            Sending::Thread {
                stop,
                thread: Some(thread),
            }
        } else {
            Sending::Stepped(Mutex::new(sender))
        };
        let ports = MidiPorts {
            driver,
            client: client.to_string(),
            clock,
            inner: Mutex::new(Inner {
                state,
                present: Default::default(),
                input_slots: BTreeMap::from([(keys.id, KEYBOARD_SLOT)]),
                output_slots: BTreeMap::new(),
                start_sender,
                settings,
                connections: BTreeMap::new(),
                opened_by: BTreeMap::new(),
                handing,
                keyboard,
            }),
            outputs,
            reader: Mutex::new(Some(reader)),
            writer: Mutex::new(Some(writer)),
            dropped_in,
            dropped_out,
            arrived,
            held,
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

    /// Keep in everything the song sends (notes, clock, timecode, patches),
    /// or let it out again: another computer sends it meanwhile. What a
    /// person sends ([`send`](Self::send): a surface's lights) still goes.
    pub fn hold(&self, held: bool) {
        self.held.store(held, Ordering::Relaxed);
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

    /// Which opening of output `slot` this is: another once its port was
    /// plugged in again, or turned off and on.
    pub fn opening(&self, slot: usize) -> u32 {
        lock(&self.outputs).openings.get(slot).copied().unwrap_or_default()
    }

    /// How many times an output has been opened, whichever.
    pub fn openings(&self) -> u32 {
        lock(&self.outputs).openings.iter().sum()
    }

    /// Put `channel` (0 to 15) of output `slot` on `patch` now. `ahead` of
    /// a song about to land: the song saying the same as it does isn't sent
    /// again.
    pub fn send_patch(&self, slot: usize, channel: u8, patch: Patch, ahead: bool) {
        if self.held.load(Ordering::Relaxed) {
            return;
        }
        let mut outputs = lock(&self.outputs);
        let Some(Some(connection)) = outputs.connections.get_mut(slot) else {
            return;
        };
        for bytes in patch.messages(channel & 0x0f) {
            let _ = connection.send(&bytes[..stamp::message_len(bytes[0])]);
        }
        outputs.ahead[slot][usize::from(channel & 0x0f)] = ahead.then(|| (patch, self.clock.now_us() + AHEAD_US));
    }

    /// Hear `port` on the control side: each message (sysex too), stamped
    /// with the clock as it arrives, sent to `to`. Apart from the audio
    /// thread's inputs, and whatever the input's settings say: a control
    /// surface, a clock followed. This path allocates (it isn't the
    /// audio thread's). Whoever listens to it already goes on hearing it.
    pub fn listen(&self, port: &PortId, to: std::sync::mpsc::Sender<(u64, Vec<u8>)>) -> Result<(), MidiDeviceError> {
        let listed = self.list()?;
        let (_, found) = listed
            .inputs
            .iter()
            .find(|(info, _)| info.id == *port)
            .ok_or_else(|| MidiDeviceError::NoSuchPort { port: port.clone() })?;
        let handle = handle_of(&lock(&self.inner).present.0, port).unwrap_or_default();
        let mut listening = lock(&self.listening);
        if let Some(listener) = listening.get(port).filter(|listener| listener.open.is_some()) {
            lock(&listener.to).push(to);
            return Ok(());
        }
        // One waiting for its port to be opened again hears it from here.
        let hearers = listening.get(port).map(|listener| listener.to.clone()).unwrap_or_default();
        let connection = self.open_listener(found.as_ref(), hearers.clone())?;
        lock(&hearers).push(to);
        listening.insert(
            port.clone(),
            Listener {
                to: hearers,
                open: Some((handle, connection)),
            },
        );
        Ok(())
    }

    /// `port` opened, each message stamped and sent to each of `to`.
    fn open_listener(&self, port: &dyn InputPort, to: Hearers) -> Result<OpenInput, MidiDeviceError> {
        let (clock, count) = (self.clock.clone(), self.listened.clone());
        let hear = move |bytes: &[u8]| {
            let at = clock.now_us();
            let mut to = lock(&to);
            to.retain(|to| to.send((at, bytes.to_vec())).is_ok());
            if !to.is_empty() {
                count.fetch_add(1, Ordering::Release);
            }
        };
        port.open(&self.client, "studio listens", Box::new(hear))
    }

    /// Every listener whose port went closed, and each whose port is back
    /// heard again. One that won't open is tried at the next listing.
    fn listen_again(&self, present: &BTreeMap<String, PortId>, listed: &Listed) {
        for (id, listener) in lock(&self.listening).iter_mut() {
            let now = handle_of(present, id);
            if listener.open.as_ref().map(|(handle, _)| handle) == now.as_ref() {
                continue;
            }
            listener.open = None;
            let port = listed.inputs.iter().find(|(info, _)| info.id == *id);
            if let (Some(handle), Some((_, port))) = (now, port) {
                listener.open = self
                    .open_listener(port.as_ref(), listener.to.clone())
                    .ok()
                    .map(|connection| (handle, connection));
            }
        }
    }

    /// Which plugging-in of `port` is listed now: another after it was
    /// plugged out and in again; none while it's out.
    pub fn plugged_as(&self, port: &PortId) -> Option<String> {
        let inner = lock(&self.inner);
        handle_of(&inner.present.0, port).or_else(|| handle_of(&inner.present.1, port))
    }

    /// Stop hearing `port` on the control side (the receiver is dropped
    /// with it). Heard by others too, it stays open for them.
    pub fn unlisten(&self, port: &PortId) {
        let mut listening = lock(&self.listening);
        if listening.get(port).is_some_and(|listener| lock(&listener.to).len() > 1) {
            return;
        }
        listening.remove(port);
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
    /// ([`ids::assign`]); the ids remembered for the next listing.
    fn list(&self) -> Result<Listed, MidiDeviceError> {
        let Listing { inputs, outputs } = self.driver.list(&self.client)?;
        let mut inner = lock(&self.inner);
        let (inputs, present_in) = identify(Direction::Input, inputs, &inner.present.0);
        let (outputs, present_out) = identify(Direction::Output, outputs, &inner.present.1);
        inner.present = (present_in, present_out);
        Ok(Listed { inputs, outputs })
    }

    /// List the ports again: those that appeared plugged in, those gone
    /// unplugged (closed, their settings kept); then every port opened or
    /// closed as its settings say.
    pub fn rescan(&self) -> Result<(), MidiDeviceError> {
        let listed = self.list()?;
        let mut inner = lock(&self.inner);
        let present: Vec<&PortId> = listed
            .inputs
            .iter()
            .map(|(info, _)| &info.id)
            .chain(listed.outputs.iter().map(|(info, _)| &info.id))
            .collect();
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
                lock(&self.outputs).connections[slot] = None;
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
        self.listen_again(&inner.present.0, &listed);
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
            let handle = handle_of(&inner.present.0, &info.id);
            if inner.opened_by.get(&info.id) != handle.as_ref() {
                inner.connections.remove(&slot);
            }
            match (settings.enabled, inner.connections.contains_key(&slot)) {
                (true, false) => match self.open_input(inner, slot, port.as_ref()) {
                    Ok(connection) => {
                        inner.connections.insert(slot, connection);
                        inner.opened_by.extend(handle.map(|handle| (info.id.clone(), handle)));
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
                    if let Some(start) = inner.start_sender.take() {
                        let _ = start.send(());
                    }
                    slot
                }
                None if enabled => {
                    problems.push(format!("{}: only {OUTPUT_SLOTS} outputs can be open", info.name));
                    continue;
                }
                None => continue,
            };
            let mut outputs = lock(&self.outputs);
            let handle = handle_of(&inner.present.1, &info.id);
            if inner.opened_by.get(&info.id) != handle.as_ref() {
                outputs.connections[slot] = None;
            }
            match (enabled, outputs.connections[slot].is_some()) {
                (true, false) => match port.open(&self.client, "studio out") {
                    Ok(connection) => {
                        outputs.connections[slot] = Some(connection);
                        outputs.openings[slot] += 1;
                        outputs.ahead[slot] = [None; 16];
                        inner.opened_by.extend(handle.map(|handle| (info.id.clone(), handle)));
                    }
                    Err(why) => problems.push(format!("{}: {why}", info.name)),
                },
                (false, true) => outputs.connections[slot] = None,
                _ => {}
            }
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(MidiDeviceError::Driver { why: problems.join("; ") })
        }
    }

    /// Open `port` into a new queue for `slot`, handed to the audio thread.
    fn open_input(&self, inner: &mut Inner, slot: usize, port: &dyn InputPort) -> Result<OpenInput, MidiDeviceError> {
        let (mut arrivals, queue) = queues::input_queue(
            inner.settings[slot].clone(),
            self.clock.clone(),
            self.dropped_in.clone(),
            self.arrived.clone(),
        );
        let connection = port.open(&self.client, "studio in", Box::new(move |bytes| arrivals.arrive(bytes)))?;
        inner
            .handing
            .to_audio
            .push(queues::Handoff { slot, queue })
            .map_err(|_| driver_error("the audio thread hasn't taken the inputs opened before"))?;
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
            if let MidiDeviceAction::VirtualNote {
                note,
                velocity,
                channel,
                on,
            } = action
            {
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
        let connection = slot
            .and_then(|slot| outputs.connections[slot].as_mut())
            .ok_or_else(|| driver_error(format!("{} isn't open", port.0)))?;
        connection.send(&message)
    }
}

/// The driver's handle on port `id`, while it's plugged in.
fn handle_of(present: &BTreeMap<String, PortId>, id: &PortId) -> Option<String> {
    present.iter().find(|(_, held)| *held == id).map(|(handle, _)| handle.clone())
}

/// The lowest input slot no port holds, the keyboard's aside.
fn free_slot(slots: &BTreeMap<PortId, usize>) -> Option<usize> {
    (0..KEYBOARD_SLOT).find(|slot| !slots.values().any(|held| held == slot))
}

/// Each found port's [`PortInfo`] (its id by [`ids::assign`]) with what
/// opens it, and the ids by the driver's handle.
#[expect(clippy::type_complexity, reason = "the two halves of one listing, taken apart at once by `list`")]
fn identify<P: ?Sized>(
    direction: Direction,
    ports: Vec<Found<P>>,
    before: &BTreeMap<String, PortId>,
) -> (Vec<(PortInfo, Box<P>)>, BTreeMap<String, PortId>) {
    let keys: Vec<(&str, &str)> = ports
        .iter()
        .map(|found| (found.handle.as_str(), found.naming.lasting.as_str()))
        .collect();
    let assigned = ids::assign(direction, &keys, before);
    let present = keys
        .iter()
        .map(|(handle, _)| (*handle).to_string())
        .zip(assigned.iter().cloned())
        .collect();
    let listed = assigned
        .into_iter()
        .zip(ports)
        .map(|(id, found)| {
            let info = PortInfo {
                id,
                name: found.naming.shown,
                direction,
                virtual_port: false,
            };
            (info, found.port)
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
            // Close the channel before joining an unused sender.
            lock(&self.inner).start_sender.take();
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
    #[cfg(unix)]
    mod system;

    use super::*;

    /// A message's whole way, once everything is made: it arrives, the
    /// audio thread reads its block and hands it to a track's tap; one goes
    /// out. None of it allocates or frees.
    #[test]
    fn the_callback_s_and_the_audio_thread_s_work_allocates_nothing() {
        let clock = Clock::manual(0);
        let on = settings::pack(midi_device::InputSettings {
            enabled: true,
            ..Default::default()
        });
        let (mut arrivals, queue) = queues::input_queue(Arc::new(AtomicU64::new(on)), clock.clone(), Arc::default(), Arc::default());
        let (reader, mut handing) = queues::reader();
        assert!(handing.to_audio.push(queues::Handoff { slot: 0, queue }).is_ok());
        let (mut midi_in, mut control) = live::midi_in();
        assert!(control.give_reader(reader, clock.clone()));
        let (_, mut node, _) = control.tap(live::Route { slot: None, channel: None }, live::Heard::Always).unwrap();
        let (mut writer, _outgoing) = queues::writer(Arc::default(), Arc::default());
        midi_in.block(480, 48_000);
        let format = processor::Format {
            max_frames: 480,
            channels: 2,
            events: 64,
        };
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

    /// A keyboard whose cable goes with a chord and the pedal held: both
    /// are let go. Keys hit while the sound was gone don't sound when it's
    /// back.
    #[test]
    fn what_a_keyboard_held_is_let_go_when_it_goes_and_late_keys_are_dropped() {
        let clock = Clock::manual(0);
        let on = settings::pack(midi_device::InputSettings {
            enabled: true,
            ..Default::default()
        });
        let plug = || queues::input_queue(Arc::new(AtomicU64::new(on)), clock.clone(), Arc::default(), Arc::default());
        let (mut keys, queue) = plug();
        let (reader, mut handing) = queues::reader();
        assert!(handing.to_audio.push(queues::Handoff { slot: 0, queue }).is_ok());
        let (mut midi_in, mut control) = live::midi_in();
        assert!(control.give_reader(reader, clock.clone()));
        let (_, mut node, _) = control.tap(live::Route { slot: None, channel: None }, live::Heard::Always).unwrap();
        let (mut organ, queue) = plug();
        assert!(handing.to_audio.push(queues::Handoff { slot: 1, queue }).is_ok());
        let format = processor::Format {
            max_frames: 480,
            channels: 2,
            events: 64,
        };
        let mut rig = processor::Rig::new(&node, &format);
        let block = time::Block::new(0, 480, time::SampleRate::constant(48_000));
        let mut heard = |at: u64| {
            clock.set(at);
            midi_in.block(480, 48_000);
            rig.clear_inputs(480);
            rig.run(&mut node, &block);
            let out = rig.output::<midi::Midi>(0).unwrap();
            out.iter().map(|event| event.bytes).collect::<Vec<_>>()
        };
        assert!(heard(1_000).is_empty());
        organ.arrive(&[0x90, 36, 100]);
        for message in [[0x90, 60, 100], [0x91, 64, 100], [0xb0, 64, 127], [0x90, 67, 100], [0x80, 67, 0]] {
            keys.arrive(&message);
        }
        assert_eq!(heard(10_000).len(), 6);
        keys.arrive(&[0xe0, 0, 0x50]);
        keys.arrive(&[0x90, 69, 100]);
        drop(keys);
        assert_eq!(
            heard(20_000),
            [
                [0xe0, 0, 0x50],
                [0x90, 69, 100],
                [0x80, 60, 0],
                [0x80, 69, 0],
                [0x81, 64, 0],
                [0xb0, 64, 0],
                [0xe0, 0, 0x40]
            ],
            "hit as it went, ended after"
        );
        assert!(heard(30_000).is_empty(), "said once, the other keyboard's note still held");

        let (mut keys, queue) = plug();
        assert!(handing.to_audio.push(queues::Handoff { slot: 0, queue }).is_ok());
        assert!(heard(40_000).is_empty());
        keys.arrive(&[0x90, 60, 100]);
        assert_eq!(heard(50_000), [[0x90, 60, 100]]);
        // The sound card is gone for ten seconds: the key let go, others hit.
        for message in [[0x80, 60, 0], [0x90, 61, 100], [0x90, 62, 100]] {
            keys.arrive(&message);
        }
        clock.set(9_900_000);
        keys.arrive(&[0x90, 72, 100]);
        assert_eq!(heard(10_000_000), [[0x80, 60, 0], [0x90, 72, 100]], "only what's played now");
    }
}
