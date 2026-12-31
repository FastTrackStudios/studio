//! A hosted instance's sound: a [`Processor`] the assembly puts in the
//! graph. It owns the plug-in's audio-thread half (clack's
//! `PluginAudioProcessor`), so CLAP's audio-thread calls (`start_processing`,
//! `process`, `stop_processing`, `tail.get`) are made where `process` runs,
//! and nowhere else.
//!
//! `process` allocates nothing, takes no lock and never waits: every buffer
//! (the plug-in's port buffers, the event lists, the values waiting for
//! their frame) is made when the processor is, sized for the activation's
//! longest block. Values come in on a lock-free queue, each with the clock
//! position it lands on, and are placed on that frame of the block it falls
//! in; notes and MIDI come on the `midi` port. What the plug-in changes
//! itself goes out on another queue. A block the plug-in says failed
//! silences it for good ([`crate::ClapHost`] reports it crashed).
//!
//! A block is cut where the transport's timeline does (a loop wrap, a
//! locate, playback starting or a tempo change): each run is a process
//! call of its own, with its own transport, so a call's first frame is
//! always exactly its song position and no call straddles a
//! discontinuity (`timeline-notes.draft/1`'s rule). While the plug-in has
//! claimed its timeline's playback, every note that still arrives is live
//! and goes in with `CLAP_EVENT_IS_LIVE`.
//!
//! When the processor is dropped its audio half goes back to the host's
//! main thread, which deactivates it there (or keeps it, still active, for
//! the next processor).

use std::sync::{Arc, atomic::Ordering, mpsc::Sender};

use ::audio::Audio;
use architect::rt::CommandReceiver;
use clack_extensions::tail::{PluginTail, TailLength};
use clack_host::{
    events::{
        EventFlags, EventHeader, Match,
        event_types::{MidiEvent, NoteOffEvent, NoteOnEvent, ParamValueEvent, TransportEvent, TransportFlags},
    },
    prelude::*,
    utils::{BeatTime, Cookie, SecondsTime},
};
use midi::Midi;
use plugin_host::{InstanceId, Ports};
use processor::{Inputs, Outputs, Port, Processor};
use time::Block;
use transport::{Follow, Run, Timeline};

use crate::{
    handlers::{Host, mark_audio_thread},
    link::{Link, ParameterIn, ParameterOut, QUEUE, Swap},
    main_thread::Job,
};

/// Events one block can hand the plug-in: values and notes together.
const EVENTS: usize = 2048;
/// Events the plug-in may send out in one block before its buffer grows.
const EVENTS_OUT: usize = 1024;
/// Process calls one block is cut into at most (runs past it share the
/// last call): a wrap, a locate and a start in one block is three.
const RUNS: usize = 16;

/// CLAP's transport for the block that starts with `run`: its tempo, its
/// place in seconds and in beats (at its tempo, from the start: the
/// timeline carries no tempo map), whether it plays, the time signature and
/// the bar, and the loop while one is played round
/// ([`plugin_audio::song_position`], the answer every format gives).
fn transport_of(run: &Run, rate: f64) -> TransportEvent {
    let song = plugin_audio::song_position(run, rate);
    let seconds_of = |quarters: f64| {
        if song.tempo > 0.0 {
            (quarters - song.quarters_past) * 60.0 / song.tempo
        } else {
            0.0
        }
    };
    let mut flags = TransportFlags::HAS_TEMPO | TransportFlags::HAS_BEATS_TIMELINE | TransportFlags::HAS_SECONDS_TIMELINE;
    if song.playing {
        flags |= TransportFlags::IS_PLAYING;
    }
    let looping = song.looping.unwrap_or(plugin_host::LoopRange { start: 0.0, end: 0.0 });
    if song.looping.is_some() {
        flags |= TransportFlags::IS_LOOP_ACTIVE;
    }
    let (signature, bar) = match (song.meter, song.bar()) {
        (Some(meter), Some(bar)) => {
            flags |= TransportFlags::HAS_TIME_SIGNATURE;
            (meter.signature, bar)
        }
        _ => (
            plugin_host::TimeSignature {
                numerator: 0,
                denominator: 0,
            },
            plugin_host::Bar { number: 0, start: 0.0 },
        ),
    };
    TransportEvent {
        header: EventHeader::new_core(0, EventFlags::empty()),
        flags,
        song_pos_beats: BeatTime::from_float(song.beats()),
        song_pos_seconds: SecondsTime::from_float(song.seconds()),
        tempo: song.tempo,
        tempo_inc: 0.0,
        loop_start_beats: BeatTime::from_float(looping.start),
        loop_end_beats: BeatTime::from_float(looping.end),
        loop_start_seconds: SecondsTime::from_float(seconds_of(looping.start)),
        loop_end_seconds: SecondsTime::from_float(seconds_of(looping.end)),
        bar_start: BeatTime::from_float(bar.start),
        bar_number: bar.number,
        time_signature_numerator: signature.numerator,
        time_signature_denominator: signature.denominator,
    }
}

/// The plug-in's own port buffers: one list of channels per port, each
/// channel the activation's longest block.
struct Buffers {
    ports: Vec<Vec<Vec<f32>>>,
    /// Which port the graph's sound goes through.
    main: Option<usize>,
    /// Which port the graph's key goes through: its sidechain.
    key: Option<usize>,
}

impl Buffers {
    fn new(ports: &[plugin_host::AudioPort], frames: usize) -> Buffers {
        Buffers {
            ports: ports
                .iter()
                .map(|port| vec![vec![0.0; frames]; usize::from(port.channels.max(1))])
                .collect(),
            main: ports.iter().position(|port| port.main).or((!ports.is_empty()).then_some(0)),
            key: None,
        }
    }

    fn channels(&self) -> usize {
        self.ports.iter().map(Vec::len).sum()
    }
}

/// The plug-in and its control queue travel together. A flush only
/// delivers untimed changes. Later events keep their original clock.
pub(crate) struct Active {
    pub audio: PluginAudioProcessor<Host>,
    pub values: CommandReceiver<ParameterIn>,
    pub later: Vec<ParameterIn>,
}

/// A hosted instance's sound ([`crate::ClapHost::sound`]).
pub struct HostedProcessor {
    instance: InstanceId,
    audio: Option<Box<Active>>,
    /// A rebuilt instance's half, to run from the next block, and where the
    /// old one goes back.
    swap_in: rtrb::Consumer<Swap>,
    swap_out: rtrb::Producer<PluginAudioProcessor<Host>>,
    link: Arc<Link>,
    ports: Vec<Port>,
    /// A main wider than a pair: the graph's port numbers of its pairs past
    /// the first (`main2`, …), in and out.
    main_pairs_in: Vec<usize>,
    main_pairs_out: Vec<usize>,
    /// The graph's port numbers: (sound in, notes in, key in), the live
    /// notes', and the timeline's.
    inputs: (Option<usize>, Option<usize>, Option<usize>),
    live: Option<usize>,
    timeline: Option<usize>,
    /// The block's runs of the timeline: a process call, and CLAP's
    /// transport, each.
    follow: Follow,
    runs: Vec<Run>,
    /// The instance's FastTrackStudio extensions: whether its timeline's
    /// playback is claimed (every note is then live).
    fts: Arc<crate::fts::Fts>,
    max_frames: usize,
    ins: Buffers,
    outs: Buffers,
    in_ports: AudioPorts,
    out_ports: AudioPorts,
    events_in: EventBuffer,
    events_out: EventBuffer,
    /// Values taken off the queue that land in a later block, in time order.
    waiting: Vec<ParameterIn>,
    /// Each parameter by its number (an effect slot's), with CLAP's id for
    /// it: what automation sets ([`Processor::automate`]).
    parameters: Vec<(u32, parameters::Parameter)>,
    changes: rtrb::Producer<ParameterOut>,
    tail: Option<PluginTail>,
    /// Notes as CLAP note events (else as MIDI 1.0 bytes).
    clap_notes: bool,
    /// Frames processed since it started: CLAP's steady time.
    steady: u64,
    /// What the plug-in said of its last block, for its slot's sleep.
    status: processor::sleep::Status,
    /// The latency it plays: its instance's, as activated.
    latency: u32,
    /// What the graph last compensated for it (`None`: run by hand, never
    /// put in a graph).
    granted: Option<u32>,
    /// A rebuilt instance with another latency, waiting for the graph to
    /// compensate that latency: swapped in on the block it does, so it and
    /// every path around it move together.
    pending: Option<Swap>,
    back: Sender<Job>,
}

/// What a processor is made from (on the main thread, from the instance).
pub(crate) struct Making {
    pub instance: InstanceId,
    pub audio: PluginAudioProcessor<Host>,
    pub swap_in: rtrb::Consumer<Swap>,
    pub swap_out: rtrb::Producer<PluginAudioProcessor<Host>>,
    pub link: Arc<Link>,
    pub ports: Ports,
    pub max_frames: u32,
    pub values: CommandReceiver<ParameterIn>,
    pub changes: rtrb::Producer<ParameterOut>,
    pub tail: Option<PluginTail>,
    pub clap_notes: bool,
    pub fts: Arc<crate::fts::Fts>,
    pub back: Sender<Job>,
}

impl HostedProcessor {
    /// Whether a block failed: it's silent for good.
    pub fn failed(&self) -> bool {
        self.link.failed.load(Ordering::Acquire)
    }

    pub(crate) fn new(making: Making) -> HostedProcessor {
        let parameters = making.link.numbered();
        let frames = making.max_frames as usize;
        let ports = plugin_audio::with_main_pairs(plugin_audio::ports_with_live(&making.ports), &making.ports);
        let ins = Buffers {
            key: making.ports.key_input(),
            ..Buffers::new(&making.ports.audio_in, frames)
        };
        let outs = Buffers::new(&making.ports.audio_out, frames);
        let input = |name: &str| {
            ports
                .iter()
                .filter(|port| port.direction == processor::Direction::Input)
                .position(|port| port.name == name)
        };
        let inputs = (input(plugin_audio::SOUND_IN), input(plugin_audio::NOTES), input(plugin_audio::KEY));
        let live = input(plugin_audio::LIVE);
        let timeline = input(plugin_audio::TIMELINE);
        let output = |name: &str| {
            ports
                .iter()
                .filter(|port| port.direction == processor::Direction::Output)
                .position(|port| port.name == name)
        };
        let main_pairs_in: Vec<usize> = plugin_audio::MAIN_PAIRS.iter().map_while(|name| input(name)).collect();
        let main_pairs_out: Vec<usize> = plugin_audio::MAIN_PAIRS.iter().map_while(|name| output(name)).collect();
        let active = Box::new(Active {
            audio: making.audio,
            values: making.values,
            later: Vec::new(),
        });
        const { assert!(crossbeam_utils::atomic::AtomicCell::<Option<Box<Active>>>::is_lock_free()) };
        making.link.parked.store(Some(active));
        HostedProcessor {
            instance: making.instance,
            audio: None,
            swap_in: making.swap_in,
            swap_out: making.swap_out,
            latency: making.link.latency.load(Ordering::Acquire),
            link: making.link,
            ports,
            main_pairs_in,
            main_pairs_out,
            inputs,
            live,
            timeline,
            follow: Follow::default(),
            runs: Vec::with_capacity(RUNS),
            fts: making.fts,
            max_frames: frames,
            in_ports: AudioPorts::with_capacity(ins.channels(), ins.ports.len()),
            out_ports: AudioPorts::with_capacity(outs.channels(), outs.ports.len()),
            ins,
            outs,
            events_in: EventBuffer::with_capacity(EVENTS),
            events_out: EventBuffer::with_capacity(EVENTS_OUT),
            waiting: Vec::with_capacity(QUEUE),
            parameters,
            changes: making.changes,
            tail: making.tail,
            clap_notes: making.clap_notes,
            steady: 0,
            status: processor::sleep::Status::Continue,
            granted: None,
            pending: None,
            back: making.back,
        }
    }

    /// Rebuilt instances in from this block on: one at the latency it plays
    /// (or with no graph compensating it) straight away, one with another
    /// latency once the graph has granted that latency. The old audio half
    /// is stopped here (its audio thread) and sent back to be deactivated.
    fn take_swaps(&mut self) {
        while let Ok(new) = self.swap_in.pop() {
            if let Some(replaced) = self.pending.take() {
                self.give_back(replaced.audio);
            }
            self.pending = Some(new);
        }
        let due = self
            .pending
            .as_ref()
            .is_some_and(|new| new.latency == self.latency || self.granted.is_none_or(|granted| granted == new.latency));
        if due && let Some(new) = self.pending.take() {
            self.tail = new.tail;
            self.latency = new.latency;
            let old = std::mem::replace(&mut self.audio.as_mut().unwrap().audio, new.audio);
            self.give_back(old);
        }
    }

    /// An audio half that's done here, stopped and sent back.
    fn give_back(&mut self, mut old: PluginAudioProcessor<Host>) {
        old.ensure_processing_stopped();
        if let Err(rtrb::PushError::Full(old)) = self.swap_out.push(old) {
            // Never: as many go back as came in. Kept, not freed here.
            std::mem::forget(old);
        }
    }

    /// Take every value off the queue into `waiting`, in time order.
    fn take_values(&mut self) {
        let active = self.audio.as_mut().unwrap();
        self.link.immediate.store(false, Ordering::Release);
        while self.waiting.len() < self.waiting.capacity() {
            let Some(value) = active.later.pop().or_else(|| active.values.pop()) else {
                break;
            };
            let at = value.place(&self.waiting);
            self.waiting.insert(at, value);
        }
    }

    /// The values and notes of frames `from..from + frames` of the block
    /// into `events_in`, in time order and at offsets from `from`; values
    /// first on a shared frame. At most [`EVENTS`]: values past that wait
    /// for the next call (on its first frame), notes past it are dropped
    /// and counted. (A sender that fell behind can hand one block
    /// thousands of values whose time has passed.) Notes on the live port
    /// are marked `CLAP_EVENT_IS_LIVE`, and so is every note when `live`
    /// (the plug-in claimed its timeline: the track's own aren't sent).
    fn fill_events(&mut self, block: &Block, from: u32, frames: u32, inputs: &Inputs<'_>, live: bool) {
        self.events_in.clear();
        let start = block.start + u64::from(from);
        let end = start + u64::from(frames);
        let due = self.waiting.partition_point(|value| value.at < end);
        // The track's notes and the live ones, merged in time order (the
        // track's first on a shared frame); a live note is marked so.
        let last_frame = block.frames.saturating_sub(1);
        let in_call = |note: &&midi::MidiEvent| (from..from + frames).contains(&note.offset.min(last_frame));
        let track = self
            .inputs
            .1
            .and_then(|port| inputs.get::<Midi>(port))
            .into_iter()
            .flat_map(|notes| notes.iter())
            .filter(in_call);
        let played = self
            .live
            .and_then(|port| inputs.get::<Midi>(port))
            .into_iter()
            .flat_map(|notes| notes.iter())
            .filter(in_call);
        let mut track = track.map(|note| (note, live)).peekable();
        let mut played = played.map(|note| (note, true)).peekable();
        let mut notes = std::iter::from_fn(move || match (track.peek(), played.peek()) {
            (Some((a, _)), Some((b, _))) if b.offset < a.offset => played.next(),
            (Some(_), _) => track.next(),
            (None, _) => played.next(),
        })
        .peekable();
        let last = frames.saturating_sub(1);
        let mut taken = 0;
        loop {
            let value_at = self.waiting[..due]
                .get(taken)
                .map(|value| (value.at.saturating_sub(start) as u32).min(last));
            let note_at = notes.peek().map(|(note, _)| (note.offset.min(last_frame) - from).min(last));
            let value_first = match (value_at, note_at) {
                (None, None) => break,
                (Some(value), Some(note)) => value <= note,
                (value, _) => value.is_some(),
            };
            if self.events_in.len() as usize >= EVENTS {
                let lost = notes.count() as u64;
                self.link.dropped.fetch_add(lost, Ordering::Relaxed);
                break;
            }
            match (value_at, note_at) {
                (Some(at), _) if value_first => {
                    let value = self.waiting[taken];
                    self.events_in.push(&ParamValueEvent::new(
                        at,
                        ClapId::new(value.id),
                        Pckn::match_all(),
                        value.value,
                        Cookie::empty(),
                    ));
                    taken += 1;
                }
                (_, Some(at)) => {
                    if let Some((note, live)) = notes.next() {
                        push_note(&mut self.events_in, self.clap_notes, at, note.bytes, live);
                    }
                }
                _ => break,
            }
        }
        self.waiting.drain(..taken);
    }

    /// One CLAP process call over frames `from..from + frames` of the
    /// block, with `transport`: the graph's sound into the plug-in's main
    /// input and its key into the sidechain (every other input silent, and
    /// said to be constant), its events, and its outputs into the same
    /// frames of its port buffers. What it says of the call is kept for the
    /// slot's sleep; a failed call silences it for good.
    fn call(&mut self, block: &Block, from: usize, frames: usize, transport: Option<TransportEvent>, inputs: &Inputs<'_>, live: bool) {
        self.fill_events(block, from as u32, frames as u32, inputs, live);
        self.events_out.clear();
        let sound = self.inputs.0.and_then(|port| inputs.get::<Audio>(port));
        let key = self.inputs.2.and_then(|port| inputs.get::<Audio>(port));
        let span = from..from + frames;
        for (index, port) in self.ins.ports.iter_mut().enumerate() {
            let main = Some(index) == self.ins.main;
            let source = if main {
                sound
            } else if Some(index) == self.ins.key {
                key
            } else {
                None
            };
            for (channel, buffer) in port.iter_mut().enumerate() {
                // A main wider than a pair: its channels past the first two
                // from its pairs' own ports.
                if main && channel >= 2 {
                    let pair = self
                        .main_pairs_in
                        .get(channel / 2 - 1)
                        .and_then(|port| inputs.get::<Audio>(*port))
                        .filter(|pair| channel % 2 < pair.channels());
                    match pair {
                        Some(pair) => buffer[..frames].copy_from_slice(&pair.channel(channel % 2)[span.clone()]),
                        None => buffer[..frames].fill(0.0),
                    }
                    continue;
                }
                match source.filter(|sound| sound.channels() > 0) {
                    Some(sound) => buffer[..frames].copy_from_slice(&sound.channel(channel.min(sound.channels() - 1))[span.clone()]),
                    None => buffer[..frames].fill(0.0),
                }
            }
        }
        let fed = [self.ins.main, self.ins.key];
        let Self {
            audio,
            ins,
            outs,
            in_ports,
            out_ports,
            events_in,
            events_out,
            ..
        } = self;
        let audio = &mut audio.as_mut().unwrap().audio;
        let Ok(started) = audio.ensure_processing_started() else { return };
        let input_buffers = in_ports.with_input_buffers(ins.ports.iter_mut().enumerate().map(|(index, port)| AudioPortBuffer {
            latency: 0,
            channels: AudioPortBufferType::f32_input_only(port.iter_mut().map(move |buffer| InputChannel {
                buffer: &mut buffer[..frames],
                is_constant: !fed.contains(&Some(index)),
            })),
        }));
        let mut output_buffers = out_ports.with_output_buffers(outs.ports.iter_mut().map(|port| AudioPortBuffer {
            latency: 0,
            channels: AudioPortBufferType::f32_output_only(port.iter_mut().map(|buffer| &mut buffer[span.clone()])),
        }));
        started.access_shared_handler(|shared| {
            if shared.notices.flush.swap(false, Ordering::AcqRel) {
                shared.notices.flushed.fetch_add(1, Ordering::Release);
            }
        });
        let ran = started.process(
            &input_buffers,
            &mut output_buffers,
            &events_in.as_input(),
            &mut events_out.as_output(),
            Some(self.steady),
            transport.as_ref(),
        );
        let Ok(said) = ran else {
            self.link.failed.store(true, Ordering::Release);
            self.status = processor::sleep::Status::Continue;
            return;
        };
        let tail = self.tail.map(|tail| match tail.get(&started.plugin_handle()) {
            TailLength::Finite(frames) => Some(frames),
            TailLength::Infinite => None,
        });
        if let Some(frames) = tail {
            self.link.store_tail(frames);
        }
        // CLAP's process status, for the slot's sleep: the block's is its
        // last call's. CONTINUE_IF_NOT_QUIET is taken as CONTINUE: a
        // plug-in can't yet say its quiet is honest (old Studio's
        // `com.fasttrackstudio.sleep/1`), and nice-plug says it of every
        // block. A tail with no tail extension is CLAP's "infinite".
        self.status = {
            use clack_host::process::ProcessStatus as Clap;
            use processor::sleep::{Status, Tail};
            match said {
                Clap::Continue | Clap::ContinueIfNotQuiet => Status::Continue,
                Clap::Tail => Status::Tail(tail.flatten().map_or(Tail::Infinite, Tail::Finite)),
                Clap::Sleep => Status::Sleep,
            }
        };
        self.steady += frames as u64;
        self.send_changes();
    }

    /// What the plug-in sent out, onto the changes queue.
    fn send_changes(&mut self) {
        for change in self.events_out.iter().filter_map(ParameterOut::of) {
            if self.changes.push(change).is_err() {
                self.link.dropped.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}

/// A MIDI 1.0 message as the plug-in takes notes; `live` sets
/// `CLAP_EVENT_IS_LIVE` on it.
fn push_note(events: &mut EventBuffer, clap_notes: bool, at: u32, bytes: [u8; 3], live: bool) {
    let [status, key, velocity] = bytes;
    let channel = u16::from(status & 0x0f);
    let key16 = u16::from(key);
    let pckn = || Pckn::new(0u16, channel, key16, Match::All);
    let flags = if live { EventFlags::IS_LIVE } else { EventFlags::empty() };
    match (clap_notes, status & 0xf0) {
        (true, 0x90) if velocity > 0 => {
            events.push(&NoteOnEvent::new(at, pckn(), f64::from(velocity) / 127.0).with_flags(flags));
        }
        (true, 0x80 | 0x90) => events.push(&NoteOffEvent::new(at, pckn(), f64::from(velocity) / 127.0).with_flags(flags)),
        _ => events.push(&MidiEvent::new(at, 0, bytes).with_flags(flags)),
    }
}

impl Processor for HostedProcessor {
    fn name(&self) -> &'static str {
        "hosted plug-in"
    }

    fn ports(&self) -> &[Port] {
        &self.ports
    }

    /// What the plug-in said of its last block (CLAP's process status).
    fn status(&self) -> processor::sleep::Status {
        self.status
    }

    fn latency(&self) -> u32 {
        self.latency
    }

    /// The graph compensates `frames` from this block: a rebuilt instance
    /// waiting at that latency plays from it.
    fn compensate(&mut self, frames: u32) {
        self.granted = Some(frames);
    }

    fn automation(&self, _: u32) -> processor::Automation {
        processor::Automation::Steps(processor::HOSTED_STEP)
    }

    /// Automation: the value on its frame, as `set_value_at` lands one
    /// (in time order among the values waiting; past ones on the next
    /// block's first frame). A full list drops it, counted.
    fn automate(&mut self, at: u64, index: u32, value: f64) {
        let Some((id, described)) = self.parameters.get(index as usize) else {
            return;
        };
        let value = ParameterIn {
            id: *id,
            value: described.plain(parameters::Normalized::new(value)),
            at,
            automated: true,
        };
        if self.waiting.len() < self.waiting.capacity() {
            let place = value.place(&self.waiting);
            self.waiting.insert(place, value);
        } else {
            self.link.dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        mark_audio_thread();
        let Some(active) = self.link.parked.take() else {
            // A stopped editor flush met the first block. Never wait for
            // the main thread, and keep the dry signal on every main pair.
            self.link.dropped.fetch_add(1, Ordering::Relaxed);
            let pairs = self
                .inputs
                .0
                .into_iter()
                .zip([0])
                .chain(self.main_pairs_in.iter().copied().zip(self.main_pairs_out.iter().copied()));
            for (from, to) in pairs {
                if let (Some(input), Some(output)) = (inputs.get::<Audio>(from), outputs.get_mut::<Audio>(to)) {
                    for ch in 0..output.channels() {
                        let samples = output.channel_mut(ch);
                        let frames = samples.len().min(block.frames as usize);
                        if input.channels() > 0 {
                            samples[..frames].copy_from_slice(&input.channel(ch.min(input.channels() - 1))[..frames]);
                        }
                    }
                }
            }
            return;
        };
        self.audio = Some(active);
        self.process_exclusive(block, inputs, outputs);
        self.link.parked.store(self.audio.take());
    }
}

impl HostedProcessor {
    fn process_exclusive(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        self.take_swaps();
        let frames = (block.frames as usize).min(self.max_frames);
        let audio = &mut self.audio.as_mut().unwrap().audio;
        let wanted =
            self.link.active.load(Ordering::Acquire) && self.link.run.load(Ordering::Acquire) && !self.link.failed.load(Ordering::Acquire);
        if !wanted {
            if audio.is_started() {
                audio.ensure_processing_stopped();
            }
            return;
        }
        if audio.ensure_processing_started().is_err() {
            self.link.failed.store(true, Ordering::Release);
            return;
        }
        self.take_values();
        // The block's runs of the timeline: one process call each. With no
        // timeline, one call and no transport.
        self.runs.clear();
        if let Some(timeline) = self.timeline.and_then(|port| inputs.get::<Timeline>(port)) {
            let runs = &mut self.runs;
            self.follow.block(timeline, frames as u32, |run| {
                if runs.len() < RUNS {
                    runs.push(run);
                } else if let Some(last) = runs.last_mut() {
                    last.frames = run.offset + run.frames - last.offset;
                }
            });
        }
        let live = self.fts.playback_claimed();
        let rate = f64::from(block.rate.hz());
        self.status = processor::sleep::Status::Continue;
        if self.runs.is_empty() {
            self.call(block, 0, frames, None, inputs, live);
        } else {
            for index in 0..self.runs.len() {
                let run = self.runs[index];
                let (from, length) = (run.offset as usize, run.frames as usize);
                let length = length.min(frames.saturating_sub(from));
                if length > 0 {
                    self.call(block, from, length, Some(transport_of(&run, rate)), inputs, live);
                }
                if self.link.failed.load(Ordering::Acquire) {
                    return;
                }
            }
        }

        // The plug-in's main output into the graph's; a mono plug-in fills
        // every channel.
        if let (Some(out), Some(main)) = (outputs.get_mut::<Audio>(0), self.outs.main) {
            let produced = &self.outs.ports[main];
            if !produced.is_empty() {
                for (channel, buffer) in out.channels_mut().enumerate() {
                    let from = &produced[channel.min(produced.len() - 1)];
                    let frames = frames.min(buffer.len());
                    buffer[..frames].copy_from_slice(&from[..frames]);
                }
            }
        }
        // A main wider than a pair: its channels past the first two onto its pairs' ports.
        if let Some(main) = self.outs.main {
            for (k, port) in self.main_pairs_out.iter().enumerate() {
                let Some(out) = outputs.get_mut::<Audio>(*port) else { continue };
                for (side, buffer) in out.channels_mut().enumerate() {
                    let frames = frames.min(buffer.len());
                    match self.outs.ports[main].get(2 + 2 * k + side) {
                        Some(from) => buffer[..frames].copy_from_slice(&from[..frames]),
                        None => buffer[..frames].fill(0.0),
                    }
                }
            }
        }
    }
}

impl Drop for HostedProcessor {
    /// The audio half goes back to the main thread, stopped here (the last
    /// thread that ran it).
    fn drop(&mut self) {
        let instance = self.instance;
        // A swap that never ran goes back as an old one would.
        let pending = self.pending.take();
        while let Ok(waiting) = self.swap_in.pop() {
            let _ = self.back.send(Box::new(move |state| state.returned(instance, waiting.audio)));
        }
        if let Some(waiting) = pending {
            let _ = self.back.send(Box::new(move |state| state.returned(instance, waiting.audio)));
        }
        let link = Arc::clone(&self.link);
        if let Some(mut active) = self.audio.take().or_else(|| link.parked.take()) {
            active.audio.ensure_processing_stopped();
            let _ = self.back.send(Box::new(move |state| state.returned(instance, active.audio)));
        } else {
            // A stopped flush has the processor. Its worker has returned
            // by the time this job runs. Stop on a symbolic audio thread.
            let _ = self.back.send(Box::new(move |state| {
                if let Some(mut active) = link.parked.take() {
                    std::thread::scope(|scope| {
                        scope.spawn(|| {
                            mark_audio_thread();
                            active.audio.ensure_processing_stopped();
                        });
                    });
                    state.returned(instance, active.audio);
                }
            }));
        }
    }
}

#[cfg(test)]
mod transport_tests {
    use super::*;

    fn run(position: i64, playing: bool, bpm: f64) -> Run {
        let event = transport::TimelineEvent {
            offset: 0,
            position: time::Samples(position),
            playing,
            bpm,
            quarters_past: 0.0,
            metronome: false,
            rate: 1.0,
            fraction: 0.0,
            meter: transport::Meter {
                numerator: 3,
                denominator: 4,
            },
            looping: playing.then_some(transport::LoopRange {
                start: time::Samples(0),
                end: time::Samples(192_000),
            }),
        };
        let mut timeline = processor::Events::with_capacity(1);
        timeline.push(event);
        let mut first = None;
        Follow::default().block(&timeline, 64, |run| {
            first.get_or_insert(run);
        });
        first.expect("a run")
    }

    #[test]
    fn a_runs_place_tempo_and_playing_are_clap_s_transport() {
        // Two seconds in at 90 bpm, playing: 3 beats.
        let playing = transport_of(&run(96_000, true, 90.0), 48_000.0);
        assert_eq!(playing.tempo, 90.0);
        assert_eq!(playing.song_pos_seconds.to_float(), 2.0);
        assert_eq!(playing.song_pos_beats.to_float(), 3.0);
        assert!(playing.flags.contains(
            TransportFlags::IS_PLAYING
                | TransportFlags::HAS_TEMPO
                | TransportFlags::HAS_BEATS_TIMELINE
                | TransportFlags::HAS_SECONDS_TIMELINE
        ));
        assert!(
            playing
                .flags
                .contains(TransportFlags::IS_LOOP_ACTIVE | TransportFlags::HAS_TIME_SIGNATURE)
        );
        // 3/4 at 90 bpm: beat 3 starts bar 1; the loop is 4 s, 6 quarters.
        assert_eq!((playing.time_signature_numerator, playing.time_signature_denominator), (3, 4));
        assert_eq!((playing.bar_number, playing.bar_start.to_float()), (1, 3.0));
        assert_eq!((playing.loop_start_beats.to_float(), playing.loop_end_beats.to_float()), (0.0, 6.0));
        assert_eq!(playing.loop_end_seconds.to_float(), 4.0);
        let stopped = transport_of(&run(0, false, 120.0), 48_000.0);
        assert!(!stopped.flags.contains(TransportFlags::IS_PLAYING));
        assert!(
            !stopped.flags.contains(TransportFlags::IS_LOOP_ACTIVE),
            "the transport loops only while playing"
        );
        assert_eq!(stopped.song_pos_beats.to_float(), 0.0);
    }
}
