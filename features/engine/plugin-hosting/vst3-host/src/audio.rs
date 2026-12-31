//! A VST3 instance's sound: a [`Processor`] that calls the plug-in's
//! `IAudioProcessor::process` on the audio thread.
//!
//! - **A call per run of the timeline.** A block is split where its
//!   timeline jumps (a locate, a loop wrap), so each call's first frame is
//!   exactly its `ProcessContext` position and no call straddles a jump.
//! - **Values** set on the control side cross lock-free slots and land on
//!   the next block's first frame; automation lands on its own frame. Each
//!   reaches the plug-in as a point in that call's parameter changes.
//! - **Notes** reach it as note events, on their frames.
//! - **Nothing allocates** in `process`: every buffer, the parameter
//!   queues, the event list and the context are made with the processor,
//!   for the activation's longest block.

use std::cell::{Cell, RefCell};

use audio::Audio;
use midi::Midi;
use plugin_host::Ports;
use processor::{Direction, Inputs, Outputs, Port, Processor};
use time::Block;
use transport::{Follow, Run, Timeline};
use vst3::{
    Class, ComPtr, ComWrapper,
    Steinberg::{
        Vst::{
            AudioBusBuffers, AudioBusBuffers__type0, Event, Event_::EventTypes_, IAudioProcessor, IAudioProcessorTrait, IEventList,
            IEventListTrait, IParamValueQueue, IParamValueQueueTrait, IParameterChanges, IParameterChangesTrait, NoteOffEvent, NoteOnEvent,
            ParamID, ParamValue, ProcessContext, ProcessContext_::StatesAndFlags_, ProcessData, ProcessModes_, SymbolicSampleSizes_,
        },
        int32, kInvalidArgument, kResultFalse, kResultOk, tresult,
    },
};

/// Points one parameter can take in one call.
const POINTS: usize = 64;
/// Parameters that can change in one call.
const QUEUES: usize = 64;
/// Notes in one call.
const NOTES: usize = 256;
/// Values waiting for their block.
const WAITING: usize = 1024;
/// Runs of the timeline in one block (one per locate or wrap).
const RUNS: usize = 16;

/// One parameter's points in a call.
struct Queue {
    id: Cell<ParamID>,
    points: RefCell<Vec<(int32, ParamValue)>>,
}

impl Class for Queue {
    type Interfaces = (IParamValueQueue,);
}

impl IParamValueQueueTrait for Queue {
    unsafe fn getParameterId(&self) -> ParamID {
        self.id.get()
    }

    unsafe fn getPointCount(&self) -> int32 {
        self.points.borrow().len() as int32
    }

    unsafe fn getPoint(&self, index: int32, offset: *mut int32, value: *mut ParamValue) -> tresult {
        let points = self.points.borrow();
        let Some((at, point)) = usize::try_from(index).ok().and_then(|index| points.get(index)) else {
            return kInvalidArgument;
        };
        // SAFETY: the plug-in's out-parameters.
        unsafe {
            *offset = *at;
            *value = *point;
        }
        kResultOk
    }

    unsafe fn addPoint(&self, _: int32, _: ParamValue, _: *mut int32) -> tresult {
        kResultFalse
    }
}

/// A call's parameter changes: queues made once, filled each call.
struct Changes {
    queues: Vec<ComWrapper<Queue>>,
    used: Cell<usize>,
}

impl Class for Changes {
    type Interfaces = (IParameterChanges,);
}

impl Changes {
    fn new() -> Changes {
        Changes {
            queues: (0..QUEUES)
                .map(|_| {
                    ComWrapper::new(Queue {
                        id: Cell::new(0),
                        points: RefCell::new(Vec::with_capacity(POINTS)),
                    })
                })
                .collect(),
            used: Cell::new(0),
        }
    }

    fn clear(&self) {
        for queue in &self.queues[..self.used.get()] {
            queue.points.borrow_mut().clear();
        }
        self.used.set(0);
    }

    /// A point for `id`; dropped when the call has no room for it.
    fn add(&self, id: ParamID, offset: int32, value: ParamValue) -> bool {
        let used = self.used.get();
        let queue = match self.queues[..used].iter().find(|queue| queue.id.get() == id) {
            Some(queue) => queue,
            None if used < QUEUES => {
                self.queues[used].id.set(id);
                self.used.set(used + 1);
                &self.queues[used]
            }
            None => return false,
        };
        let mut points = queue.points.borrow_mut();
        points.len() < POINTS && {
            points.push((offset, value));
            true
        }
    }
}

impl IParameterChangesTrait for Changes {
    unsafe fn getParameterCount(&self) -> int32 {
        self.used.get() as int32
    }

    unsafe fn getParameterData(&self, index: int32) -> *mut IParamValueQueue {
        usize::try_from(index)
            .ok()
            .filter(|index| *index < self.used.get())
            .and_then(|index| self.queues[index].as_com_ref::<IParamValueQueue>())
            .map_or(std::ptr::null_mut(), |queue| queue.as_ptr())
    }

    unsafe fn addParameterData(&self, _: *const ParamID, _: *mut int32) -> *mut IParamValueQueue {
        std::ptr::null_mut()
    }
}

/// A call's note events.
struct Notes(RefCell<Vec<Event>>);

impl Class for Notes {
    type Interfaces = (IEventList,);
}

impl IEventListTrait for Notes {
    unsafe fn getEventCount(&self) -> int32 {
        self.0.borrow().len() as int32
    }

    unsafe fn getEvent(&self, index: int32, event: *mut Event) -> tresult {
        let events = self.0.borrow();
        let Some(found) = usize::try_from(index).ok().and_then(|index| events.get(index)) else {
            return kInvalidArgument;
        };
        // SAFETY: the plug-in's out-parameter; `Event` is plain data.
        unsafe { *event = *found };
        kResultOk
    }

    unsafe fn addEvent(&self, _: *mut Event) -> tresult {
        kResultFalse
    }
}

/// The controllers a channel's MIDI can move: its 128 controllers, then
/// channel aftertouch (VST3's `kAfterTouch`, 128) and pitch bend
/// (`kPitchBend`, 129).
pub(crate) const CONTROLLERS: usize = 130;

/// What a plug-in's MIDI controllers move (its `IMidiMapping`): REAPER
/// sends a VST3's controllers, aftertouch and pitch bend as changes of the
/// parameters they map to, on their frames, as the VST3 SDK asks of a host.
#[derive(Debug, Clone, Default)]
pub(crate) struct MidiMapping {
    /// Channel × controller: its parameter. Empty: it maps none.
    to: Vec<Option<ParamID>>,
}

impl MidiMapping {
    pub(crate) fn set(&mut self, channel: u8, controller: usize, id: ParamID) {
        if self.to.is_empty() {
            self.to = vec![None; 16 * CONTROLLERS];
        }
        if let Some(slot) = self.to.get_mut(usize::from(channel) * CONTROLLERS + controller) {
            *slot = Some(id);
        }
    }

    /// The parameter change a MIDI message makes, if it's a controller,
    /// aftertouch or pitch bend this plug-in maps: (parameter, value 0 to 1).
    pub(crate) fn change(&self, bytes: [u8; 3]) -> Option<(ParamID, ParamValue)> {
        if self.to.is_empty() {
            return None;
        }
        let [status, first, second] = bytes;
        let (controller, value) = match status & 0xf0 {
            0xb0 if first < 128 => (usize::from(first), f64::from(second) / 127.0),
            0xd0 => (128, f64::from(first) / 127.0),
            0xe0 => (129, f64::from(u16::from(second & 0x7f) << 7 | u16::from(first & 0x7f)) / 16_383.0),
            _ => return None,
        };
        let id = (*self.to.get(usize::from(status & 0x0f) * CONTROLLERS + controller)?)?;
        Some((id, value))
    }
}

/// A MIDI note-on or note-off at `offset` as a VST3 event.
fn note_event(offset: u32, bytes: [u8; 3]) -> Option<Event> {
    let [status, key, velocity] = bytes;
    let channel = i16::from(status & 0x0f);
    // SAFETY: zeroed is a valid `Event` (plain data and a union of plain data).
    let mut event: Event = unsafe { std::mem::zeroed() };
    event.sampleOffset = offset as int32;
    match status & 0xf0 {
        0x90 if velocity > 0 => {
            event.r#type = EventTypes_::kNoteOnEvent as u16;
            event.__field0.noteOn = NoteOnEvent {
                channel,
                pitch: i16::from(key),
                tuning: 0.0,
                velocity: f32::from(velocity) / 127.0,
                length: 0,
                noteId: -1,
            };
        }
        0x80 | 0x90 => {
            event.r#type = EventTypes_::kNoteOffEvent as u16;
            event.__field0.noteOff = NoteOffEvent {
                channel,
                pitch: i16::from(key),
                velocity: f32::from(velocity) / 127.0,
                noteId: -1,
                tuning: 0.0,
            };
        }
        _ => return None,
    }
    Some(event)
}

/// One bus's channels: their buffers and the pointers VST3 reads.
struct Bus {
    buffers: Vec<Vec<f32>>,
    pointers: Vec<*mut f32>,
}

impl Bus {
    fn new(channels: u16, frames: usize) -> Bus {
        let mut buffers: Vec<Vec<f32>> = (0..channels.max(1)).map(|_| vec![0.0; frames]).collect();
        let pointers = buffers.iter_mut().map(|buffer| buffer.as_mut_ptr()).collect();
        Bus { buffers, pointers }
    }

    /// Point each channel `offset` frames in.
    fn point_at(&mut self, offset: usize) {
        for (pointer, buffer) in self.pointers.iter_mut().zip(&mut self.buffers) {
            *pointer = buffer[offset..].as_mut_ptr();
        }
    }
}

/// A value waiting for its block: clock position, parameter, value, and
/// whether an envelope is playing it (on a frame both land on, the
/// envelope's goes last, so it's what the plug-in plays, as REAPER's read
/// automation overrides a set value).
#[derive(Debug, Clone, Copy)]
struct Waiting {
    at: u64,
    id: ParamID,
    value: ParamValue,
    automated: bool,
}

/// The audio processor, made to be called from another thread than the
/// one that made it.
pub(crate) struct AudioHalf(pub ComPtr<IAudioProcessor>);

// SAFETY: VST3 calls `process` on the audio thread, whichever thread made
// the processor; the processor is only called from the one thread that
// holds this at a time.
unsafe impl Send for AudioHalf {}

/// A VST3 instance's sound.
pub struct Vst3Processor {
    processor: AudioHalf,
    ports: Vec<Port>,
    /// Its main's pairs among its graph inputs and outputs
    /// (`plugin_audio::main_pair_ports`).
    mains_in: Vec<usize>,
    mains_out: Vec<usize>,
    /// Graph inputs: sound, notes, timeline.
    wiring: (Option<usize>, Option<usize>, Option<usize>),
    ins: Vec<Bus>,
    outs: Vec<Bus>,
    in_buses: Vec<AudioBusBuffers>,
    out_buses: Vec<AudioBusBuffers>,
    main_in: Option<usize>,
    /// The input bus the graph's key goes into: its sidechain.
    key_in: Option<usize>,
    /// The graph input the key comes in on.
    key: Option<usize>,
    output_pairs: Vec<(usize, usize)>,
    changes: ComWrapper<Changes>,
    notes: ComWrapper<Notes>,
    takes_notes: bool,
    context: ProcessContext,
    values: std::sync::Arc<crate::objects::Values>,
    waiting: Vec<Waiting>,
    /// Each parameter by its number (a slot's), as VST3 knows it.
    parameters: Vec<ParamID>,
    follow: Follow,
    runs: Vec<Run>,
    max_frames: usize,
    latency: u32,
    rate: f64,
    steady: i64,
    /// Processing in VST3's `kOffline` mode.
    offline: bool,
    midi: MidiMapping,
}

// SAFETY: its raw pointers point into its own buffers, and its COM objects
// are its own (`Changes`, `Notes`) or the processor (`AudioHalf`): all of
// it moves to the audio thread together and is used there only.
unsafe impl Send for Vst3Processor {}

/// What the processor is made from (on the host's main thread).
pub(crate) struct Making {
    pub processor: AudioHalf,
    pub ports: Ports,
    pub parameters: Vec<ParamID>,
    pub values: std::sync::Arc<crate::objects::Values>,
    pub max_frames: u32,
    pub rate: f64,
    pub latency: u32,
    /// Processing in VST3's `kOffline` mode.
    pub offline: bool,
    /// What its MIDI controllers move.
    pub midi: MidiMapping,
}

/// Which of `channels` channels feeds channel `channel`: itself, or a
/// mono one's only channel; none past the end otherwise.
fn side_of(channels: usize, channel: usize) -> Option<usize> {
    match channels {
        0 => None,
        1 => Some(0),
        _ => (channel < channels).then_some(channel),
    }
}

fn buses_of(ports: &[plugin_host::AudioPort], frames: usize) -> (Vec<Bus>, Option<usize>) {
    let buses = ports.iter().map(|port| Bus::new(port.channels, frames)).collect();
    let main = ports.iter().position(|port| port.main).or((!ports.is_empty()).then_some(0));
    (buses, main)
}

fn bus_buffers(buses: &mut [Bus]) -> Vec<AudioBusBuffers> {
    buses
        .iter_mut()
        .map(|bus| AudioBusBuffers {
            numChannels: bus.pointers.len() as int32,
            silenceFlags: 0,
            __field0: AudioBusBuffers__type0 {
                channelBuffers32: bus.pointers.as_mut_ptr(),
            },
        })
        .collect()
}

impl Vst3Processor {
    pub(crate) fn new(making: Making) -> Vst3Processor {
        let frames = making.max_frames as usize;
        let ports = plugin_audio::vst3_ports(&making.ports);
        let input = |name: &str| {
            ports
                .iter()
                .filter(|port| port.direction == Direction::Input)
                .position(|port| port.name == name)
        };
        let (mut ins, main_in) = buses_of(&making.ports.audio_in, frames);
        let (mut outs, _) = buses_of(&making.ports.audio_out, frames);
        Vst3Processor {
            processor: making.processor,
            mains_in: plugin_audio::main_pair_ports(&ports, Direction::Input),
            mains_out: plugin_audio::main_pair_ports(&ports, Direction::Output),
            wiring: (
                input(plugin_audio::SOUND_IN),
                input(plugin_audio::NOTES),
                input(plugin_audio::TIMELINE),
            ),
            in_buses: bus_buffers(&mut ins),
            out_buses: bus_buffers(&mut outs),
            ins,
            outs,
            main_in,
            key_in: making.ports.key_input(),
            key: input(plugin_audio::KEY),
            output_pairs: plugin_audio::output_pairs(&making.ports),
            changes: ComWrapper::new(Changes::new()),
            notes: ComWrapper::new(Notes(RefCell::new(Vec::with_capacity(NOTES)))),
            takes_notes: making.ports.midi_in,
            // SAFETY: zeroed is a valid `ProcessContext` (plain data).
            context: unsafe { std::mem::zeroed() },
            values: making.values,
            offline: making.offline,
            midi: making.midi,
            waiting: Vec::with_capacity(WAITING),
            parameters: making.parameters,
            follow: Follow::default(),
            runs: Vec::with_capacity(RUNS),
            max_frames: frames,
            latency: making.latency,
            rate: making.rate,
            steady: 0,
            ports,
        }
    }

    /// `value` waiting for clock position `at`, in time order.
    fn wait(&mut self, waiting: Waiting) {
        if self.waiting.len() < self.waiting.capacity() {
            // After everything earlier; on its own frame, a set value after
            // the set values there and before the automation.
            let place = self.waiting.partition_point(|already| {
                already.at < waiting.at || (already.at == waiting.at && (waiting.automated || !already.automated))
            });
            self.waiting.insert(place, waiting);
        }
    }

    /// The block's runs of the timeline (one with no context, without one).
    fn take_runs(&mut self, inputs: &Inputs<'_>, frames: u32) {
        self.runs.clear();
        if let Some(timeline) = self.wiring.2.and_then(|port| inputs.get::<Timeline>(port)) {
            let runs = &mut self.runs;
            self.follow.block(timeline, frames, |run| {
                if runs.len() < runs.capacity() {
                    runs.push(run);
                }
            });
        }
    }

    /// The context of a call starting with `run`, from its song position.
    fn set_context(&mut self, run: Option<&Run>) {
        let Some(run) = run else {
            self.context.state = 0;
            return;
        };
        let song = plugin_audio::song_position(run, self.rate);
        let mut state = StatesAndFlags_::kTempoValid | StatesAndFlags_::kProjectTimeMusicValid;
        if song.playing {
            state |= StatesAndFlags_::kPlaying;
        }
        if let Some(bar) = song.bar() {
            state |= StatesAndFlags_::kBarPositionValid | StatesAndFlags_::kTimeSigValid;
            self.context.barPositionMusic = bar.start;
        }
        if let Some(meter) = song.meter {
            self.context.timeSigNumerator = i32::from(meter.signature.numerator);
            self.context.timeSigDenominator = i32::from(meter.signature.denominator);
        }
        if let Some(looping) = song.looping {
            state |= StatesAndFlags_::kCycleActive | StatesAndFlags_::kCycleValid;
            self.context.cycleStartMusic = looping.start;
            self.context.cycleEndMusic = looping.end;
        }
        self.context.state = state as u32;
        self.context.sampleRate = self.rate;
        self.context.projectTimeSamples = song.frame;
        self.context.projectTimeMusic = song.beats();
        self.context.tempo = song.tempo;
        self.context.continousTimeSamples = self.steady;
    }

    /// The call for frames `from..from + frames` of the block.
    fn call(&mut self, block: &Block, inputs: &Inputs<'_>, from: usize, frames: usize) {
        for bus in self.ins.iter_mut().chain(self.outs.iter_mut()) {
            bus.point_at(from);
        }
        self.changes.clear();
        let mut batch = [(0, 0); QUEUES];
        let count = if from == 0 { self.values.take(&mut batch) } else { 0 };
        for &(index, bits) in &batch[..count] {
            self.changes.add(self.values.id(index), 0, f64::from_bits(bits));
        }
        let end = block.start + (from + frames) as u64;
        let mut taken = 0;
        for waiting in self.waiting.iter().take_while(|waiting| waiting.at < end) {
            // A value whose time has passed lands on this call's first frame.
            let at = waiting.at.saturating_sub(block.start + from as u64) as int32;
            self.changes.add(waiting.id, at, waiting.value);
            taken += 1;
        }
        self.waiting.drain(..taken);
        {
            let mut notes = self.notes.0.borrow_mut();
            notes.clear();
            let wanted = self.wiring.1.filter(|_| self.takes_notes).and_then(|port| inputs.get::<Midi>(port));
            for note in wanted.into_iter().flat_map(|notes| notes.iter()) {
                let offset = note.offset as usize;
                if !(from..from + frames).contains(&offset) {
                    continue;
                }
                // A controller it maps moves its parameter; a note is an event.
                if let Some((id, value)) = self.midi.change(note.bytes) {
                    self.changes.add(id, (offset - from) as int32, value);
                } else if notes.len() < notes.capacity() {
                    notes.extend(note_event((offset - from) as u32, note.bytes));
                }
            }
        }
        let changes = self
            .changes
            .as_com_ref::<IParameterChanges>()
            .map_or(std::ptr::null_mut(), |changes| changes.as_ptr());
        let events = self
            .notes
            .as_com_ref::<IEventList>()
            .map_or(std::ptr::null_mut(), |events| events.as_ptr());
        let context: *mut ProcessContext = if self.context.state == 0 {
            std::ptr::null_mut()
        } else {
            &mut self.context
        };
        let mut data = ProcessData {
            processMode: if self.offline {
                ProcessModes_::kOffline
            } else {
                ProcessModes_::kRealtime
            } as int32,
            symbolicSampleSize: SymbolicSampleSizes_::kSample32 as int32,
            numSamples: frames as int32,
            numInputs: self.in_buses.len() as int32,
            numOutputs: self.out_buses.len() as int32,
            inputs: self.in_buses.as_mut_ptr(),
            outputs: self.out_buses.as_mut_ptr(),
            inputParameterChanges: changes,
            outputParameterChanges: std::ptr::null_mut(),
            inputEvents: events,
            outputEvents: std::ptr::null_mut(),
            processContext: context,
        };
        // SAFETY: a live processor, set up and processing; every pointer in
        // `data` is ours and valid for `frames` frames from `from` (the
        // buses were pointed there above) for the length of the call.
        let result = unsafe { self.processor.0.process(&mut data) };
        if count != 0 {
            self.values.finish(&batch[..count], result == kResultOk);
        }
        self.steady += frames as i64;
    }
}

impl Processor for Vst3Processor {
    fn name(&self) -> &'static str {
        "hosted VST3"
    }

    fn ports(&self) -> &[Port] {
        &self.ports
    }

    fn latency(&self) -> u32 {
        self.latency
    }

    fn automation(&self, _: u32) -> processor::Automation {
        processor::Automation::Steps(processor::HOSTED_STEP)
    }

    fn automate(&mut self, at: u64, index: u32, value: f64) {
        if let Some(id) = self.parameters.get(index as usize).copied() {
            self.wait(Waiting {
                at,
                id,
                value,
                automated: true,
            });
        }
    }

    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let frames = (block.frames as usize).min(self.max_frames);
        // The graph's sound into the main input (its pairs past the first
        // from their own ports), its key into the sidechain; every other
        // input silent. A mono graph buffer feeds both sides of its pair.
        let key = self.key.and_then(|port| inputs.get::<Audio>(port));
        for (index, bus) in self.ins.iter_mut().enumerate() {
            for (channel, buffer) in bus.buffers.iter_mut().enumerate() {
                let (from, side) = if Some(index) == self.main_in {
                    (
                        self.mains_in.get(channel / 2).and_then(|port| inputs.get::<Audio>(*port)),
                        channel % 2,
                    )
                } else if Some(index) == self.key_in {
                    (key, channel)
                } else {
                    (None, 0)
                };
                match from.and_then(|from| side_of(from.channels(), side).map(|side| from.channel(side))) {
                    Some(from) => buffer[..frames].copy_from_slice(&from[..frames]),
                    None => buffer[..frames].fill(0.0),
                }
            }
        }
        self.take_runs(inputs, frames as u32);
        if self.runs.is_empty() {
            self.set_context(None);
            self.call(block, inputs, 0, frames);
        } else {
            for index in 0..self.runs.len() {
                let run = self.runs[index];
                self.set_context(Some(&run));
                self.call(block, inputs, run.offset as usize, run.frames as usize);
            }
        }
        for (&port, &(bus, first)) in self.mains_out.iter().zip(&self.output_pairs) {
            let Some(out) = outputs.get_mut::<Audio>(port) else { continue };
            let produced = &self.outs[bus].buffers;
            for (side, buffer) in out.channels_mut().enumerate() {
                let frames = frames.min(buffer.len());
                match side_of(produced.len(), first + side) {
                    Some(channel) => buffer[..frames].copy_from_slice(&produced[channel][..frames]),
                    None => buffer[..frames].fill(0.0),
                }
            }
        }
    }
}
