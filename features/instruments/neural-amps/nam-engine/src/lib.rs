//! The NAM on the engine: a Neural Amp Modeler capture
//! (`amp-sim-dsp`'s [`NamProcessor`]) as a [`processor::Processor`], ports
//! `in` and `out` (stereo sound: the capture hears their mono sum and plays
//! the same on both sides), latency none (a capture is causal) at the capture's
//! own rate; at another, the way to it and back.
//!
//! A controller/processor pair. Its parameters are the `nam` contract's
//! (`nam::parameters()`: the input and output trims; a parameter's place
//! there is its number on an effect slot). They're set through the
//! **controller**, which keeps them as plain values ([`Values`]) and
//! publishes them; the **processor** takes the newest at the start of a
//! block and writes them into the capture ([`sync`]).
//!
//! The capture is data: the controller loads one (a `.nam` file, or its
//! bytes), prepares it for the engine's rate and longest block and hands it
//! over whole; the processor swaps it in at the next block and sends the
//! one it replaces back to be freed on the control side. Until it has one,
//! its sound passes through dry, as old Studio's plug-in did.

#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;

use amp_sim_dsp::NamProcessor;
use architect::rt::{self, Busy, Collector, GiveBack};
use audio::Audio;
pub use dsp_core::audio::sides::Reader;
use dsp_core::audio::sides::{self, Tap};
use dsp_core::playable;
use nam::{PARAMETER_COUNT, number};
use parameters::{Automated, Normalized, Parameter, ParameterId};
use plugin_instance::{PluginEvents, PluginInstance as _};
use processor::{Inputs, Outputs, Port, Processor};
use time::{Block, SampleRate};

/// How many captures may be on their way at once (sent, or back and not yet freed).
const IN_FLIGHT: usize = 4;

/// Every parameter's plain value, in the contract's order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Values(pub [f64; PARAMETER_COUNT]);

impl Default for Values {
    /// Every parameter at its default: unity either side.
    fn default() -> Values {
        let mut values = [0.0; PARAMETER_COUNT];
        for (value, parameter) in values.iter_mut().zip(nam::parameters()) {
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
        self.0[nam::position(id).expect("a NAM parameter")]
    }
}

/// Write `values` into `capture`: its trims. Allocation-free.
pub fn sync(capture: &mut NamProcessor, values: &Values) {
    capture.input_gain_db = values.0[number::INPUT as usize] as f32;
    capture.output_gain_db = values.0[number::OUTPUT as usize] as f32;
}

/// Why a parameter wasn't set, or a capture wasn't taken.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum NamError {
    #[error("the NAM has no parameter {id:?}")]
    NoSuchParameter { id: ParameterId },
    #[error("the capture didn't load: {why}")]
    NotACapture { why: String },
    #[error("too many captures are on their way: try after the next block")]
    Busy,
}

impl From<Busy> for NamError {
    fn from(_: Busy) -> NamError {
        NamError::Busy
    }
}

/// The NAM: one capture, between trims.
#[architect::processor(name = "nam")]
pub struct NeuralAmp {
    /// Its parameters: set on the control side, taken at a block's start.
    #[value]
    #[init(Values::default())]
    values: Values,
    /// Captures to play from the next block on, in order.
    #[command(capacity = 4)]
    captures: Box<NamProcessor>,
    /// What the control side has set, and the contract's parameters.
    #[control]
    held: (Values, Vec<Parameter>),
    /// The rate and longest block captures are prepared for.
    #[control]
    format: (SampleRate, u32),
    /// How late the capture last handed over plays.
    #[control]
    late: u32,
    /// The capture being played.
    #[init(None)]
    playing: Option<Box<NamProcessor>>,
    /// Replaced captures, back to the control side to be freed.
    returns: GiveBack<Option<Box<NamProcessor>>>,
    #[control]
    collector: Collector<Option<Box<NamProcessor>>>,
    /// The right side, when the output has only one.
    spare: Vec<f32>,
    /// The block as its models hear it, left and right: nothing in it that
    /// would stay in them for good (`playable`).
    heard: [Vec<f32>; 2],
    /// What its envelopes hold.
    automated: Automated,
    /// What its panel draws, while one is open.
    #[control]
    shown: Reader,
    tap: Tap,
}

const PORTS: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];

impl NeuralAmp {
    /// A NAM at `rate`, for blocks of up to `max_frames`, passing its sound
    /// through until it's handed a capture.
    #[must_use]
    #[expect(
        clippy::new_ret_no_self,
        reason = "an architect processor is made as its controller and its processor"
    )]
    pub fn new(rate: SampleRate, max_frames: u32) -> (NeuralAmpController, NeuralAmpProcessor) {
        let (collector, returns) = rt::give_back(IN_FLIGHT);
        let (tap, shown) = sides::sides(f64::from(rate.hz()));
        NeuralAmp::pair(
            (Values::default(), nam::parameters()),
            (rate, max_frames),
            0,
            returns,
            collector,
            vec![0.0; max_frames as usize],
            core::array::from_fn(|_| vec![0.0; max_frames as usize]),
            Automated::new(nam::parameters()),
            shown,
            tap,
        )
    }
}

impl NeuralAmpController {
    /// What its panel reads while it is open.
    #[must_use]
    pub fn reader(&self) -> Reader {
        self.shown.lock().clone()
    }

    /// Play `capture` from the next block on, prepared here for the
    /// engine's rate and longest block, with the parameters as set. The one
    /// it replaces comes back here and is freed by a later call (or
    /// [`collect`](Self::collect)).
    ///
    /// # Errors
    ///
    /// [`NamError::Busy`] when [`IN_FLIGHT`] captures haven't come back yet.
    pub fn play(&self, mut capture: NamProcessor) -> Result<(), NamError> {
        let (rate, max_frames) = *self.format.lock();
        capture.reset(f64::from(rate.hz()), max_frames as usize);
        sync(&mut capture, &self.held.lock().0);
        let mut collector = self.collector.lock();
        collector.reserve()?;
        *self.late.lock() = capture.latency_frames();
        // `reserve` keeps the captures in flight within the queue's capacity.
        let _ = self.send_captures(Box::new(capture));
        Ok(())
    }

    /// Load the capture in `.nam` file `path` and play it.
    ///
    /// # Errors
    ///
    /// [`NamError::NotACapture`] when it doesn't load; as [`play`](Self::play).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn load(&self, path: &Path) -> Result<(), NamError> {
        let (rate, max_frames) = *self.format.lock();
        let capture = NamProcessor::load(path, f64::from(rate.hz()), max_frames as usize).map_err(|why| NamError::NotACapture { why })?;
        self.play(capture)
    }

    /// Play the capture in a `.nam` file's `bytes` (the browser's way: it
    /// came over HTTP, not from a disk), known as `name`.
    ///
    /// # Errors
    ///
    /// [`NamError::NotACapture`] when it doesn't load; as [`play`](Self::play).
    pub fn load_bytes(&self, bytes: &[u8], name: &str) -> Result<(), NamError> {
        let (rate, max_frames) = *self.format.lock();
        let capture = NamProcessor::from_bytes(bytes, name, f64::from(rate.hz()), max_frames as usize)
            .map_err(|why| NamError::NotACapture { why })?;
        self.play(capture)
    }

    /// Set parameter `id` to `value` (normalized), heard from the next block.
    ///
    /// # Errors
    ///
    /// [`NamError::NoSuchParameter`] for an id the contract doesn't have.
    pub fn set(&self, id: &ParameterId, value: Normalized) -> Result<(), NamError> {
        let mut held = self.held.lock();
        let at = held
            .1
            .iter()
            .position(|p| p.id == *id)
            .ok_or_else(|| NamError::NoSuchParameter { id: id.clone() })?;
        held.0.0[at] = held.1[at].plain(value);
        self.set_values(held.0);
        Ok(())
    }

    /// Set parameter number `index` (its place in the contract's list: an
    /// effect slot's numbering).
    ///
    /// # Errors
    ///
    /// As [`set`](Self::set).
    pub fn set_index(&self, index: u32, value: Normalized) -> Result<(), NamError> {
        let id = self.held.lock().1.get(index as usize).map(|p| p.id.clone());
        self.set(
            &id.ok_or(NamError::NoSuchParameter {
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
        let mut held = self.held.lock();
        let mut all = Values::default();
        for (index, value) in values {
            if let Some(parameter) = held.1.get(index as usize) {
                all.0[index as usize] = parameter.plain(value);
            }
        }
        held.0 = all;
        self.set_values(all);
    }

    /// How many frames late the capture last handed over plays: from the
    /// moment it's sent, before the processor has it.
    #[must_use]
    pub fn latency(&self) -> u32 {
        *self.late.lock()
    }

    /// The most latency it can have with that capture: just that.
    #[must_use]
    pub fn most_latency(&self) -> u32 {
        self.latency()
    }

    /// The parameters as last set.
    #[must_use]
    pub fn values(&self) -> Values {
        self.held.lock().0
    }

    /// Free the captures that have come back. Returns how many.
    pub fn collect(&self) -> usize {
        self.collector.lock().collect()
    }
}

impl Processor for NeuralAmpProcessor {
    fn name(&self) -> &'static str {
        "nam"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    fn automation(&self, _: u32) -> processor::Automation {
        processor::Automation::BlockStart
    }

    fn automate(&mut self, _at: u64, index: u32, value: f64) {
        self.automated.hold(index, value);
    }

    fn release_automation(&mut self) {
        self.automated.release();
    }

    fn latency(&self) -> u32 {
        self.playing.as_ref().map_or(0, |capture| capture.latency_frames())
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let mut swapped = false;
        while let Some(capture) = self.captures.pop() {
            let replaced = self.playing.replace(capture);
            self.returns.give(replaced);
            swapped = true;
        }
        if (self.values.updated() | self.automated.moved() | swapped)
            && let Some(capture) = self.playing.as_deref_mut()
        {
            let mut values = *self.values.read();
            self.automated.over(&mut values.0, |_| true);
            sync(capture, &values);
        }
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let frames = (block.frames as usize).min(out.frames()).min(input.frames()).min(self.spare.len());
        let last = input.channels().saturating_sub(1);
        let (in_left, in_right) = (&input.channel(0)[..frames], &input.channel(1.min(last))[..frames]);
        let mut channels = out.channels_mut();
        let (Some(left), right) = (channels.next(), channels.next()) else {
            return;
        };
        let left = &mut left[..frames];
        let right = match right {
            Some(right) => &mut right[..frames],
            None => &mut self.spare[..frames],
        };
        match self.playing.as_deref_mut() {
            Some(capture) => {
                let [heard_left, heard_right] = &mut self.heard;
                for (heard, sound) in [(&mut heard_left[..frames], in_left), (&mut heard_right[..frames], in_right)] {
                    for (into, from) in heard.iter_mut().zip(sound) {
                        *into = playable(*from);
                    }
                }
                // A prepared capture handed planar stereo never fails.
                let _ = capture.process_block(&heard_left[..frames], &heard_right[..frames], left, right, &PluginEvents::EMPTY);
            }
            None => {
                left.copy_from_slice(in_left);
                right.copy_from_slice(in_right);
            }
        }
        if self.tap.is_watched() {
            self.tap.before(in_left.iter().copied());
            self.tap.after(left.iter().copied(), frames);
        }
    }
}

#[cfg(test)]
mod tests;
