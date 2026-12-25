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
//! Host values cross to the audio thread through atomics and a changed
//! mask; block values as the chain controller's commands.

mod align;
pub mod beside;
pub mod patches;
pub mod rack;
mod ringing;

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
};

use audio::{Audio, AudioBuffer};
use midi::Midi;
use parameters::Normalized;
use plugin_processors::param::ParamSpec;
use processor::{Inputs, Outputs, Port, Processor};
use signal_dsp::block::ParamChange;
use signal_dsp::engine::{Command, Controller, HostParam, HostParamEvent};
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
    /// A slot's host values, when it's on one.
    host: Option<Arc<HostValues>>,
    /// One block's host value changes, as the chain reads them.
    events: Vec<HostParamEvent>,
}

/// The instance's own parameters before the blocks': input gain, output
/// gain, bypass, the macros.
pub const HOST_PARAMETERS: usize = 3 + MACROS;

/// The host values a slot sets, as `f32` bits, and which changed since the
/// audio thread last looked.
struct HostValues {
    values: [AtomicU32; HOST_PARAMETERS],
    changed: AtomicU32,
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
    host: Arc<HostValues>,
    /// What each was last set to (plain).
    set: Mutex<Vec<f32>>,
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
    /// at rest ([`SlotParameter::resting`]). Only what moved is sent; a
    /// block value the chain's command queue has no room for now is sent
    /// by the next call. Numbers the chain doesn't have are ignored.
    pub fn set_all(&self, values: impl IntoIterator<Item = (u32, Normalized)>) {
        let mut wanted: Vec<f32> = self.numbered.iter().map(SlotParameter::resting).collect();
        for (n, value) in values {
            if let Some(parameter) = self.numbered.get(n as usize) {
                #[allow(clippy::cast_possible_truncation)]
                let position = value.get() as f32;
                wanted[n as usize] = parameter.spec().denormalize(position);
            }
        }
        let mut set = self
            .set
            .lock()
            .expect("a slot's values aren't poisoned: nothing panics holding them");
        let mut controller = self
            .controller
            .lock()
            .expect("the chain's controller isn't poisoned: nothing panics holding it");
        for (n, (parameter, plain)) in self.numbered.iter().zip(&wanted).enumerate() {
            if set[n].to_bits() == plain.to_bits() {
                continue;
            }
            match parameter {
                SlotParameter::Host { n: at, .. } => {
                    self.host.values[*at].store(plain.to_bits(), Ordering::Release);
                    self.host.changed.fetch_or(1 << at, Ordering::AcqRel);
                }
                SlotParameter::Block { lane, block, param, .. } => {
                    let command = Command::Param {
                        lane: *lane,
                        block: *block,
                        param: *param,
                        change: ParamChange::Set(*plain),
                    };
                    if controller.send(command).is_err() {
                        // No room now: left as it was, so the next call sends it.
                        continue;
                    }
                }
            }
            set[n] = *plain;
        }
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
    let host = Arc::new(HostValues {
        values: core::array::from_fn(|n| AtomicU32::new(host_param(n).1.default.to_bits())),
        changed: AtomicU32::new(0),
    });
    chain.host = Some(host.clone());
    let set = numbered.iter().map(SlotParameter::resting).collect();
    let parameters = SlotParameters {
        numbered,
        controller: Mutex::new(controller),
        host,
        set: Mutex::new(set),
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
        host: None,
        events: Vec::with_capacity(HOST_PARAMETERS),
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
        self.events.clear();
        if let Some(host) = &self.host {
            let changed = host.changed.swap(0, Ordering::AcqRel);
            for n in (0..HOST_PARAMETERS).filter(|n| changed & (1 << n) != 0) {
                self.events.push(HostParamEvent {
                    offset: 0,
                    param: host_param(n).0,
                    value: f32::from_bits(host.values[n].load(Ordering::Acquire)),
                });
            }
        }
        let [left, right] = &mut self.io;
        let mut io: [&mut [f32]; CHANNELS] = [&mut left[..frames], &mut right[..frames]];
        self.chain.process(&mut io, CHANNELS, frames, &self.midi, &self.events);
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
