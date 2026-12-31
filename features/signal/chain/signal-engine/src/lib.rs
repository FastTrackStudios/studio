//! A signal chain on the engine: one [`processor::Processor`] that owns a
//! chain and runs it, as the processor-graph spike decided ("a rig is one
//! processor owning its chain", `spikes/processor-graph/DESIGN.md`). It is
//! not a sub-graph of the engine's graph.
//!
//! The chain's own processor (`signal_dsp::Processor`) already does what a
//! chain needs: it takes new graphs, backend swaps and parameter changes
//! from its [`Controller`] through a lock-free ring, gives back what it
//! replaces through a second one, cuts each block at every MIDI message,
//! host parameter change, offline-lane breakpoint and `signal_dsp::MAX_BLOCK`,
//! and compensates its own lanes. This crate puts it on the engine: it
//! copies the `in` port into the chain's buffers, hands it the block's MIDI,
//! and copies the result to `out`.
//!
//! Ports: `in` ([`Audio`], stereo), `midi` in ([`Midi`]), `out` ([`Audio`],
//! stereo). Latency: the installed chain's, as it reports it (a chain whose
//! latency differs from the one the graph read needs the node added again;
//! the engine's graph does not re-read latency while running).
//!
//! **A slot's parameters** ([`with_slot`], [`SlotParameters`]): a chain on
//! an effect slot is numbered as the Signal plug-in exposes itself: 0 the
//! input gain, 1 the output gain, 2 the bypass, 3 to 10 the eight macros,
//! then every block's parameters in chain order (layer by layer, block by
//! block, each block's own list in order). A slot's list of values is all
//! of them: one taken off goes back to what the chain's preset set (its
//! block values) or the instance's default (gain 0 dB, on, macros at 0).
//! They cross to the audio thread through atomics. An envelope
//! ([`Processor::automate`]) plays any of them by the same number, over what
//! the slot sets, until it's let go of.

mod align;
pub mod beside;
pub mod patches;
pub mod rack;
mod ringing;

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU32, Ordering},
};

use audio::{Audio, AudioBuffer};
use midi::Midi;
use parameters::Normalized;
use plugin_processors::param::ParamSpec;
use processor::{Automation, Inputs, Outputs, Port, Processor};
use signal_dsp::block::ParamChange;
use signal_dsp::engine::{Controller, HostParam};
use signal_dsp::midi::{MidiEvent, MidiMessage};
use signal_dsp::param::{MACROS, host};
use time::Block;

/// The chain's channels: a stereo in and out.
const CHANNELS: usize = 2;

/// The most MIDI messages one block carries into the chain; more are
/// dropped.
const MESSAGES: usize = 256;

/// A signal chain, run as one processor. Make it with [`new`].
pub struct SignalChain {
    chain: signal_dsp::Processor,
    /// The chain's buffers, one per channel, for the longest block.
    io: [Vec<f32>; CHANNELS],
    /// One block's MIDI, as the chain reads it.
    midi: Vec<MidiEvent>,
    /// Its slot's parameters, when it's on one.
    slot: Option<Played>,
}

/// The instance's own parameters before the blocks': input gain, output
/// gain, bypass, the macros.
pub const HOST_PARAMETERS: usize = 3 + MACROS;

/// What a slot sets its parameters to, plain, as `f32` bits by number, and
/// whether one moved since the audio thread last looked.
struct SetValues {
    values: Box<[AtomicU32]>,
    moved: AtomicBool,
}

/// A slot's parameters on the audio thread, by number.
struct Played {
    set: Arc<SetValues>,
    parameters: Box<[Playing]>,
}

struct Playing {
    parameter: SlotParameter,
    /// What an envelope holds it at, plain.
    held: Option<f32>,
    /// What the chain was last given.
    now: f32,
}

impl Played {
    /// Give `chain` each value that moved: an envelope's, else the slot's.
    /// The blocks' first, then the instance's own, whose macros move them.
    fn give(&mut self, chain: &mut signal_dsp::Processor) {
        let (own, blocks) = self.parameters.split_at_mut(HOST_PARAMETERS);
        let (set_own, set_blocks) = self.set.values.split_at(HOST_PARAMETERS);
        for (playing, set) in blocks.iter_mut().zip(set_blocks).chain(own.iter_mut().zip(set_own)) {
            let value = playing.held.unwrap_or_else(|| f32::from_bits(set.load(Ordering::Relaxed)));
            if value.to_bits() == playing.now.to_bits() {
                continue;
            }
            playing.now = value;
            match playing.parameter {
                SlotParameter::Host { n, .. } => chain.set_host_param(host_param(n).0, value),
                SlotParameter::Block { lane, block, param, .. } => chain.apply_param(lane, block, param, ParamChange::Set(value)),
            }
        }
    }
}

fn host_param(n: usize) -> (HostParam, ParamSpec) {
    match n {
        0 => (HostParam::InputGain, host::INPUT_GAIN),
        1 => (HostParam::OutputGain, host::OUTPUT_GAIN),
        2 => (HostParam::Bypass, host::BYPASS),
        macro_ => (HostParam::Macro((macro_ - 3) as u8), host::macro_spec(macro_ - 3)),
    }
}

/// One numbered parameter of a chain slot.
#[derive(Debug, Clone, Copy)]
pub enum SlotParameter {
    /// The instance's own (`n` in `0..HOST_PARAMETERS`).
    Host { n: usize, spec: ParamSpec },
    /// A block's, with the value the chain's preset gave it.
    Block {
        lane: usize,
        block: usize,
        param: usize,
        spec: ParamSpec,
        preset: f32,
    },
}

impl SlotParameter {
    /// The plain value it goes back to when the slot sets none.
    #[must_use]
    pub fn resting(&self) -> f32 {
        match self {
            SlotParameter::Host { spec, .. } => spec.default,
            SlotParameter::Block { preset, .. } => *preset,
        }
    }

    fn spec(&self) -> &ParamSpec {
        match self {
            SlotParameter::Host { spec, .. } | SlotParameter::Block { spec, .. } => spec,
        }
    }
}

/// A chain slot's parameters, numbered, and what sets them.
pub struct SlotParameters {
    numbered: Vec<SlotParameter>,
    controller: Mutex<Controller>,
    set: Arc<SetValues>,
}

/// `graph`'s slot parameters, in the slot's numbering.
#[must_use]
pub fn numbered(graph: &signal_dsp::Graph) -> Vec<SlotParameter> {
    let mut all: Vec<SlotParameter> = (0..HOST_PARAMETERS)
        .map(|n| SlotParameter::Host { n, spec: host_param(n).1 })
        .collect();
    for lane in 0..graph.lane_count() {
        for block in 0..graph.block_count(lane) {
            let Some(chain_block) = graph.block(lane, block) else { continue };
            let bank = chain_block.params();
            for (param, spec) in bank.specs().iter().enumerate() {
                let preset = bank.base(param).unwrap_or(spec.default);
                all.push(SlotParameter::Block {
                    lane,
                    block,
                    param,
                    spec: *spec,
                    preset,
                });
            }
        }
    }
    all
}

impl SlotParameters {
    /// The slot's parameters, numbered.
    #[must_use]
    pub fn numbered(&self) -> &[SlotParameter] {
        &self.numbered
    }

    /// Set exactly `values` (number, normalized), every other parameter
    /// at rest ([`SlotParameter::resting`]). Numbers the chain doesn't have
    /// are ignored.
    pub fn set_all(&self, values: impl IntoIterator<Item = (u32, Normalized)>) {
        let mut wanted: Vec<f32> = self.numbered.iter().map(SlotParameter::resting).collect();
        for (n, value) in values {
            if let Some(parameter) = self.numbered.get(n as usize) {
                #[allow(clippy::cast_possible_truncation)]
                let position = value.get() as f32;
                wanted[n as usize] = parameter.spec().denormalize(position);
            }
        }
        for (set, plain) in self.set.values.iter().zip(&wanted) {
            set.store(plain.to_bits(), Ordering::Relaxed);
        }
        self.set.moved.store(true, Ordering::Release);
    }

    /// Drop what the chain gave back (replaced graphs, retired commands).
    pub fn collect(&self) {
        self.controller
            .lock()
            .expect("the chain's controller isn't poisoned: nothing panics holding it")
            .collect();
    }
}

/// A chain playing `graph` on an effect slot, and its slot's parameters.
#[must_use]
pub fn with_slot(max_frames: u32, graph: signal_dsp::Graph) -> (SlotParameters, SignalChain) {
    let numbered = numbered(&graph);
    let (controller, mut chain) = new(max_frames);
    // A new chain holds no graph, so nothing is replaced.
    let _ = chain.install(graph);
    let set = Arc::new(SetValues {
        values: numbered.iter().map(|one| AtomicU32::new(one.resting().to_bits())).collect(),
        moved: AtomicBool::new(false),
    });
    let playing = numbered.iter().map(|parameter| Playing {
        parameter: *parameter,
        held: None,
        now: parameter.resting(),
    });
    chain.slot = Some(Played {
        set: Arc::clone(&set),
        parameters: playing.collect(),
    });
    let parameters = SlotParameters {
        numbered,
        controller: Mutex::new(controller),
        set,
    };
    (parameters, chain)
}

const PORTS: &[Port] = &[
    Port::input::<Audio>("in"),
    Port::input::<Midi>("midi"),
    Port::output::<Audio>("out"),
];

/// A chain for blocks of up to `max_frames`, and the controller that
/// installs graphs into it and changes them: empty (its input passes
/// through) until a graph is installed.
#[must_use]
pub fn new(max_frames: u32) -> (Controller, SignalChain) {
    let (controller, chain) = signal_dsp::processor_pair();
    let frames = max_frames as usize;
    let processor = SignalChain {
        chain,
        io: [vec![0.0; frames], vec![0.0; frames]],
        midi: Vec::with_capacity(MESSAGES),
        slot: None,
    };
    (controller, processor)
}

impl SignalChain {
    /// Install `graph` before this chain is added to the engine's graph,
    /// so the latency the engine reads then is this graph's. (Graphs
    /// installed through the [`Controller`] land at the start of a block,
    /// after the engine has read it.) Returns the graph it replaces.
    pub fn install(&mut self, graph: signal_dsp::Graph) -> Option<Box<signal_dsp::Graph>> {
        self.chain.install(graph)
    }

    /// The chain's own processor: its graph, for reports and tests.
    #[must_use]
    pub fn chain(&self) -> &signal_dsp::Processor {
        &self.chain
    }
}

/// A MIDI message as the chain reads it, if it reads that kind.
fn message(offset: u32, [status, data1, data2]: [u8; 3]) -> Option<MidiEvent> {
    let message = match status & 0xf0 {
        0x90 if data2 > 0 => MidiMessage::NoteOn {
            note: data1,
            velocity: data2,
        },
        0x80 | 0x90 => MidiMessage::NoteOff { note: data1 },
        0xb0 => MidiMessage::Cc { cc: data1, value: data2 },
        0xe0 => MidiMessage::PitchBend(((i16::from(data2) << 7) | i16::from(data1)) - 8192),
        _ => return None,
    };
    Some(MidiEvent {
        offset,
        channel: status & 0x0f,
        message,
    })
}

impl Processor for SignalChain {
    fn name(&self) -> &'static str {
        "signal chain"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    fn latency(&self) -> u32 {
        self.chain.latency()
    }

    fn automation(&self, _: u32) -> Automation {
        Automation::BlockStart
    }

    /// On a slot, any of its parameters, by number.
    fn automate(&mut self, _: u64, index: u32, value: f64) {
        if let Some(slot) = &mut self.slot
            && let Some(playing) = slot.parameters.get_mut(index as usize)
            && value.is_finite()
        {
            #[allow(clippy::cast_possible_truncation)]
            let position = value.clamp(0.0, 1.0) as f32;
            playing.held = Some(playing.parameter.spec().denormalize(position));
            slot.set.moved.store(true, Ordering::Release);
        }
    }

    fn release_automation(&mut self) {
        if let Some(slot) = &mut self.slot {
            for playing in &mut slot.parameters {
                playing.held = None;
            }
            slot.set.moved.store(true, Ordering::Release);
        }
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(input), Some(midi), Some(out)) = (inputs.get::<Audio>(0), inputs.get::<Midi>(1), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let frames = (block.frames as usize).min(self.io[0].len()).min(out.frames());
        for (channel, buffer) in self.io.iter_mut().enumerate() {
            let source = input.channel(channel.min(input.channels().saturating_sub(1)));
            let (into, from) = (&mut buffer[..frames], source.get(..frames).unwrap_or(&[]));
            into.fill(0.0);
            into[..from.len()].copy_from_slice(from);
        }
        self.midi.clear();
        for event in midi.iter() {
            if self.midi.len() < self.midi.capacity()
                && let Some(event) = message(event.offset, event.bytes)
            {
                self.midi.push(event);
            }
        }
        if let Some(slot) = &mut self.slot
            && slot.set.moved.swap(false, Ordering::Acquire)
        {
            slot.give(&mut self.chain);
        }
        let [left, right] = &mut self.io;
        let mut io: [&mut [f32]; CHANNELS] = [&mut left[..frames], &mut right[..frames]];
        self.chain.process(&mut io, CHANNELS, frames, &self.midi, &[]);
        copy_out(&self.io, out, frames);
    }
}

fn copy_out(io: &[Vec<f32>; CHANNELS], out: &mut AudioBuffer, frames: usize) {
    for (channel, buffer) in io.iter().enumerate().take(out.channels()) {
        if let Some(into) = out.channel_mut(channel).get_mut(..frames) {
            into.copy_from_slice(&buffer[..frames]);
        }
    }
}

#[cfg(test)]
mod tests;
