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
//! **Not yet:** host parameter changes as events on a port (the `control`
//! media kind the spike recommends); for now a chain's parameters change
//! through its controller's commands.

use audio::{Audio, AudioBuffer};
use midi::Midi;
use processor::{Inputs, Outputs, Port, Processor};
use signal_dsp::engine::Controller;
use signal_dsp::midi::{MidiEvent, MidiMessage};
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
        0x90 if data2 > 0 => MidiMessage::NoteOn { note: data1, velocity: data2 },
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
