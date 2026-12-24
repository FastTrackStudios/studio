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
//! Its parameters are the `synth` contract's (`synth::parameters()`: their
//! ids, ranges and defaults; a parameter's place there is its number on an
//! effect slot and in the generator). They're set through the
//! **controller**, which keeps them as plain values ([`Values`]) and
//! publishes their positions ([`Positions`]); the **processor** takes the
//! newest at the start of a block and hands the generator each one that
//! moved, through `Soundsource::set_param` (which takes a position). A
//! generator swapped in starts at the contract's defaults and is handed
//! every value set away from them.
//!
//! Ports: `midi` in ([`Midi`]), `out` ([`Audio`]: the generator's left on
//! channel 0, its right on channel 1). Latency: none.

use architect::rt::{self, Busy, Collector, GiveBack};
use audio::Audio;
use midi::Midi;
use parameters::{Normalized, Parameter, ParameterId};
use plugin_instance::{PluginEvents, PluginMidiEvent, midi_event::MidiEvent};
use processor::{Inputs, Outputs, Port, Processor};
use synth::PARAMETER_COUNT;
use synth_dsp::Soundsource;
use time::Block;

/// How many generators may be on their way at once (sent, or back and not
/// yet freed).
const IN_FLIGHT: usize = 4;

/// The most messages one slice of a block carries; more on the same frame
/// are dropped.
const MESSAGES: usize = 64;

/// Every parameter's plain value, in the contract's order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Values(pub [f64; PARAMETER_COUNT]);

impl Default for Values {
    /// Every parameter at its default.
    fn default() -> Values {
        let mut values = [0.0; PARAMETER_COUNT];
        for (value, parameter) in values.iter_mut().zip(synth::parameters()) {
            *value = parameter.default;
        }
        Values(values)
    }
}

impl Values {
    /// Parameter `id`'s value.
    ///
    /// # Panics
    ///
    /// For an id the contract doesn't have: a bug here, not an input.
    #[must_use]
    pub fn get(&self, id: &str) -> f64 {
        self.0[synth::position(id).expect("a synth parameter")]
    }

    /// Where each value sits on its parameter's travel (`parameters`, the
    /// contract's list): what the generator is handed.
    #[must_use]
    pub fn positions(&self, parameters: &[Parameter]) -> Positions {
        let mut positions = [0.0; PARAMETER_COUNT];
        for ((position, value), parameter) in positions.iter_mut().zip(self.0).zip(parameters) {
            *position = parameter.normalize(value).get();
        }
        Positions(positions)
    }
}

/// Every parameter's position (0 to 1), in the contract's order: what
/// `Soundsource::set_param` takes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Positions(pub [f64; PARAMETER_COUNT]);

impl Default for Positions {
    /// Every parameter at its default's position: where a new generator starts.
    fn default() -> Positions {
        Values::default().positions(&synth::parameters())
    }
}

/// Why a parameter wasn't set.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum SynthError {
    #[error("the synth has no parameter {id:?}")]
    NoSuchParameter { id: ParameterId },
}

/// The synth: one generator, played from MIDI.
#[architect::processor(name = "synth")]
pub struct Synth {
    /// Its parameters' positions: set on the control side, taken at a block's start.
    #[value]
    #[init(Positions::default())]
    positions: Positions,
    /// What the control side has set, and the contract's parameters.
    #[control]
    held: (Values, Vec<Parameter>),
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
    /// The positions the generator being played has been handed.
    #[init(Positions::default())]
    applied: Positions,
    /// Where a new generator starts: the defaults' positions.
    defaults: Positions,
    /// How many generators have been swapped in.
    #[measure]
    pub swaps: u64,
}

const PORTS: &[Port] = &[Port::input::<Midi>("midi"), Port::output::<Audio>("out")];

impl Synth {
    /// A synth for blocks of up to `max_frames` at `sample_rate`, silent
    /// until it is handed a generator.
    #[must_use]
    #[expect(
        clippy::new_ret_no_self,
        reason = "an architect processor is made as its controller and its processor"
    )]
    pub fn new(max_frames: u32, sample_rate: f32) -> (SynthController, SynthProcessor) {
        let (collector, returns) = rt::give_back(IN_FLIGHT);
        Synth::pair(
            (Values::default(), synth::parameters()),
            returns,
            collector,
            (max_frames, sample_rate),
            Vec::with_capacity(MESSAGES),
            vec![0.0; max_frames as usize],
            Positions::default(),
        )
    }
}

impl SynthProcessor {
    /// Hand the generator every position that moved since it was last handed one.
    fn follow(&mut self, positions: &Positions) {
        let Some(source) = self.playing.as_deref_mut() else { return };
        for (number, (applied, position)) in self.applied.0.iter_mut().zip(positions.0).enumerate() {
            if *applied != position {
                source.set_param(number as u32, position);
                *applied = position;
            }
        }
    }

    /// Render frames `from..to` with this slice's messages.
    fn slice(&mut self, out: &mut audio::AudioBuffer, from: usize, to: usize) {
        let Some(source) = self.playing.as_deref_mut() else { return };
        let events = PluginEvents {
            midi: &self.messages,
            ..PluginEvents::EMPTY
        };
        let mut channels = out.channels_mut();
        let (Some(left), right) = (channels.next(), channels.next()) else {
            return;
        };
        let right = match right {
            Some(right) => right,
            None => &mut self.spare[..],
        };
        let (Some(left), Some(right)) = (left.get_mut(from..to), right.get_mut(from..to)) else {
            return;
        };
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
            // A new generator starts at the defaults.
            self.applied = self.defaults;
            swaps += 1;
        }
        if swaps > 0 {
            self.swaps.set(self.swaps.get() + swaps);
        }
        if self.positions.updated() || swaps > 0 {
            let positions = *self.positions.read();
            self.follow(&positions);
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
    /// Set parameter `id` to `value` (normalized), heard from the next block.
    ///
    /// # Errors
    ///
    /// [`SynthError::NoSuchParameter`] for an id the contract doesn't have.
    pub fn set(&self, id: &ParameterId, value: Normalized) -> Result<(), SynthError> {
        let mut values = self.held.lock().0;
        let at = self.place(id)?;
        values.0[at] = self.held.lock().1[at].plain(value);
        self.apply(values);
        Ok(())
    }

    /// Set parameter number `index` (its place in the contract's list: an
    /// effect slot's numbering).
    ///
    /// # Errors
    ///
    /// As [`set`](Self::set).
    pub fn set_index(&self, index: u32, value: Normalized) -> Result<(), SynthError> {
        let id = self.held.lock().1.get(index as usize).map(|p| p.id.clone());
        self.set(
            &id.ok_or(SynthError::NoSuchParameter {
                id: ParameterId::Number(index),
            })?,
            value,
        )
    }

    /// Set exactly `values` (number, normalized), every other parameter at
    /// its default: what a slot's list of values means, so a value taken
    /// off the slot goes back to the contract's default. Numbers it doesn't
    /// have are ignored, as a plug-in ignores a parameter it doesn't have.
    pub fn set_all(&self, values: impl IntoIterator<Item = (u32, Normalized)>) {
        let mut all = Values::default();
        {
            let held = self.held.lock();
            for (index, value) in values {
                if let Some(parameter) = held.1.get(index as usize) {
                    all.0[index as usize] = parameter.plain(value);
                }
            }
        }
        self.apply(all);
    }

    /// The parameters as last set.
    #[must_use]
    pub fn values(&self) -> Values {
        self.held.lock().0
    }

    fn place(&self, id: &ParameterId) -> Result<usize, SynthError> {
        self.held
            .lock()
            .1
            .iter()
            .position(|p| p.id == *id)
            .ok_or_else(|| SynthError::NoSuchParameter { id: id.clone() })
    }

    fn apply(&self, values: Values) {
        let positions = {
            let mut held = self.held.lock();
            held.0 = values;
            values.positions(&held.1)
        };
        self.set_positions(positions);
    }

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

#[cfg(test)]
mod tests;
