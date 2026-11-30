//! The synth on the engine: a [`processor::Processor`] that plays one
//! generator ([`Soundsource`]: the subtractive oscillator, a wavetable, …)
//! from the MIDI it's handed, to the sample.
//!
//! A controller/processor pair, as `sampler-engine` is. The **controller**
//! prepares a generator on the control side, for the engine's rate and
//! longest block, and hands it over whole; the **processor** swaps it in at
//! the start of the next block and sends the one it replaces back to be
//! freed on the control side. A block is played in slices cut at its
//! messages' frames: each slice is rendered with the messages that fall on
//! its first frame, as the plug-in events a generator reads (today's render
//! tree handed it a whole block's messages at its start instead).
//!
//! Ports: `midi` in ([`Midi`]), `out` ([`Audio`]: the generator's left on
//! channel 0, its right on channel 1). Latency: none.

use architect::rt::{self, Busy, Collector, GiveBack};
use audio::Audio;
use midi::Midi;
use plugin_instance::{PluginEvents, PluginMidiEvent, midi_event::MidiEvent};
use processor::{Inputs, Outputs, Port, Processor};
use synth_dsp::Soundsource;
use time::Block;

/// How many generators may be on their way at once (sent, or back and not
/// yet freed).
const IN_FLIGHT: usize = 4;

/// The most messages one slice of a block carries; more on the same frame
/// are dropped.
const MESSAGES: usize = 64;

/// The synth: one generator, played from MIDI.
#[architect::processor(name = "synth")]
pub struct Synth {
    /// Generators to play from the next block on, in order.
    #[command(capacity = 4)]
    sources: Box<dyn Soundsource>,
    /// The generator being played.
    #[init(None)]
    playing: Option<Box<dyn Soundsource>>,
    /// Replaced generators, back to the control side to be freed.
    returns: GiveBack<Option<Box<dyn Soundsource>>>,
    /// The control side's end of `returns`.
    #[control]
    collector: Collector<Option<Box<dyn Soundsource>>>,
    /// The longest block, and the rate generators are prepared for.
    #[control]
    format: (u32, f32),
    /// One slice's messages, made on the control side.
    messages: Vec<PluginMidiEvent>,
    /// The right channel, when the output has only one.
    spare: Vec<f32>,
    /// How many generators have been swapped in.
    #[measure]
    pub swaps: u64,
}

const PORTS: &[Port] = &[Port::input::<Midi>("midi"), Port::output::<Audio>("out")];

impl Synth {
    /// A synth for blocks of up to `max_frames` at `sample_rate`, silent
    /// until it is handed a generator.
    #[must_use]
    pub fn new(max_frames: u32, sample_rate: f32) -> (SynthController, SynthProcessor) {
        let (collector, returns) = rt::give_back(IN_FLIGHT);
        Synth::pair(
            returns,
            collector,
            (max_frames, sample_rate),
            Vec::with_capacity(MESSAGES),
            vec![0.0; max_frames as usize],
        )
    }
}

impl SynthProcessor {
    /// Render frames `from..to` with this slice's messages.
    fn slice(&mut self, out: &mut audio::AudioBuffer, from: usize, to: usize) {
        let Some(source) = self.playing.as_deref_mut() else { return };
        let events = PluginEvents {
            midi: &self.messages,
            ..PluginEvents::EMPTY
        };
        let mut channels = out.channels_mut();
        let (Some(left), right) = (channels.next(), channels.next()) else { return };
        let right = match right {
            Some(right) => right,
            None => &mut self.spare[..],
        };
        let (Some(left), Some(right)) = (left.get_mut(from..to), right.get_mut(from..to)) else { return };
        source.render(&[], &[], left, right, &events);
    }
}

impl Processor for SynthProcessor {
    fn name(&self) -> &'static str {
        "synth"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let mut swaps = 0;
        while let Some(source) = self.sources.pop() {
            let replaced = self.playing.replace(source);
            self.returns.give(replaced);
            swaps += 1;
        }
        if swaps > 0 {
            self.swaps.set(self.swaps.get() + swaps);
        }
        let (Some(midi), Some(out)) = (inputs.get::<Midi>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let frames = (block.frames as usize).min(out.frames());
        self.messages.clear();
        let mut at = 0;
        for event in midi.iter() {
            let offset = (event.offset as usize).min(frames);
            if offset > at {
                self.slice(out, at, offset);
                self.messages.clear();
                at = offset;
            }
            if self.messages.len() < self.messages.capacity()
                && let Ok((message, _)) = MidiEvent::decode(&event.bytes)
            {
                self.messages.push(PluginMidiEvent { offset: 0, message });
            }
        }
        if at < frames {
            self.slice(out, at, frames);
        }
        self.messages.clear();
    }
}

impl SynthController {
    /// Play `source` from the next block on, prepared here for the engine's
    /// rate and longest block. The generator it replaces comes back here and
    /// is freed by a later call (or [`collect`](Self::collect)).
    ///
    /// # Errors
    ///
    /// [`Busy`] when [`IN_FLIGHT`] generators haven't come back yet: the
    /// real-time side hasn't run since; try again after its next block.
    pub fn play(&self, mut source: Box<dyn Soundsource>) -> Result<(), Busy> {
        let (max_frames, sample_rate) = *self.format.lock();
        source.prepare(sample_rate, max_frames as usize);
        let mut collector = self.collector.lock();
        collector.reserve()?;
        // `reserve` keeps the generators in flight within the queue's
        // capacity, so the send has room.
        let _ = self.send_sources(source);
        Ok(())
    }

    /// Free the generators that have come back. Returns how many.
    pub fn collect(&self) -> usize {
        self.collector.lock().collect()
    }
}
