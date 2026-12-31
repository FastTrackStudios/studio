//! FTS Unison on the engine: `pitch-dsp`'s [`UnisonEngine`] (old Studio's
//! plug-in at `6985ad98f`) as a [`processor::Processor`], ports `in` and
//! `out` (stereo sound). Two to eight pitch-shifted voices around the dry
//! centre; latency its engine's (the voices are that late; the dry centre
//! isn't delayed, as the plug-in's wasn't).
//!
//! A controller/processor pair. Its parameters are the `unison` contract's
//! (`unison::parameters()`; a parameter's place there is its number on an
//! effect slot), set through the **controller**, which keeps them as one
//! value ([`Values`]) and publishes it; the **processor** takes the newest at
//! a block's start and voices the engine with it ([`config`], the plug-in's
//! `process`). Nothing a setting does allocates: the engine is made with
//! every voice and every engine of the pitch shifter, and a setting only
//! re-voices it. An engine change moves the latency: in a graph it waits
//! until the graph compensates it ([`Processor::compensate`]); run by hand it
//! is heard at once.

use audio::Audio;
pub use dsp_core::audio::sides::Reader;
use dsp_core::audio::sides::{self, Tap};
use dsp_core::playable;
use parameters::{Automated, Normalized, Parameter, ParameterId};
use pitch_dsp::unison::{UnisonConfig, UnisonEngine};
use processor::{Inputs, Outputs, Port, Processor};
use time::{Block, SampleRate};
use unison::{ENGINES, PARAMETER_COUNT, id};

/// Every parameter's plain value, in the contract's order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Values(pub [f64; PARAMETER_COUNT]);

impl Default for Values {
    /// Every parameter at its default.
    fn default() -> Values {
        let mut values = [0.0; PARAMETER_COUNT];
        for (value, parameter) in values.iter_mut().zip(unison::parameters()) {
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
        self.0[unison::position(id).expect("a unison parameter")]
    }
}

/// Where each parameter is in [`Values`]: the contract's order.
const VOICES: usize = 0;
const DETUNE: usize = 1;
const SPREAD: usize = 2;
const DELAY: usize = 3;
const DRY: usize = 4;
const WET: usize = 5;
const ENGINE: usize = 6;
const OUTPUT: usize = 7;

/// The places above, with the contract's ids (checked by a test).
#[must_use]
pub fn places() -> Vec<(usize, &'static str)> {
    vec![
        (VOICES, id::VOICES),
        (DETUNE, id::DETUNE),
        (SPREAD, id::SPREAD),
        (DELAY, id::DELAY),
        (DRY, id::DRY),
        (WET, id::WET),
        (ENGINE, id::ENGINE),
        (OUTPUT, id::OUTPUT),
    ]
}

fn index(value: f64) -> usize {
    value.round().max(0.0) as usize
}

/// The engine's voicing `values` select (the plug-in's `process`).
#[must_use]
pub fn config(values: &Values) -> UnisonConfig {
    let v = &values.0;
    UnisonConfig {
        voices: index(v[VOICES]),
        detune_cents: v[DETUNE],
        spread: v[SPREAD],
        delay_ms: v[DELAY],
        dry_level: v[DRY],
        wet_level: v[WET],
        algorithm: unison::engine(index(v[ENGINE])),
    }
}

/// The output trim as the plug-in worked it out: nice-plug's `db_to_gain`,
/// in `f32`.
#[must_use]
pub fn output_gain(values: &Values) -> f64 {
    let db = values.0[OUTPUT] as f32;
    f64::from(if db > -100.0 { 10.0_f32.powf(db * 0.05) } else { 0.0 })
}

/// An engine made at `rate` for blocks of `max_frames`, voiced by `values`:
/// how the processor makes its own, and how a test makes the same to call
/// directly. Allocates.
#[must_use]
pub fn engine(values: &Values, rate: SampleRate, max_frames: u32) -> UnisonEngine {
    let mut engine = UnisonEngine::new();
    engine.config = config(values);
    engine.prepare(f64::from(rate.hz()), max_frames as usize);
    engine
}

/// Each engine's latency, frames, in [`ENGINES`]' order: what the voices
/// are late by. Control side (it makes an engine).
#[must_use]
pub fn latencies(rate: SampleRate, max_frames: u32) -> [u32; ENGINES.len()] {
    let mut made = engine(&Values::default(), rate, max_frames);
    core::array::from_fn(|n| {
        made.config.algorithm = ENGINES[n];
        made.update_voicing();
        u32::try_from(made.latency()).unwrap_or(u32::MAX)
    })
}

/// The latency `values` ask for, given each engine's (`latencies`).
#[must_use]
pub fn latency_of(values: &Values, latencies: &[u32; ENGINES.len()]) -> u32 {
    latencies[index(values.0[ENGINE]).min(ENGINES.len() - 1)]
}

/// Why a parameter wasn't set.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum UnisonError {
    #[error("the unison has no parameter {id:?}")]
    NoSuchParameter { id: ParameterId },
}

/// FTS Unison.
#[architect::processor(name = "unison")]
pub struct Unison {
    /// Its parameters: set on the control side, taken at a block's start.
    #[value]
    #[init(Values::default())]
    values: Values,
    /// What the control side has set, and the contract's parameters.
    #[control]
    held: (Values, Vec<Parameter>),
    /// Each engine's latency (both sides).
    #[control]
    control_latencies: [u32; ENGINES.len()],
    latencies: [u32; ENGINES.len()],
    /// The values last taken, those playing, and the latency a graph
    /// compensates (`None` run by hand: an engine change is heard at once).
    taken: Values,
    playing: Values,
    granted: Option<u32>,
    gain: f64,
    /// The gain on each side, on its way there.
    level: [dsp_core::Glide; 2],
    engine: Box<UnisonEngine>,
    /// The block in `f64`, left and right.
    left: Vec<f64>,
    right: Vec<f64>,
    /// What its envelopes hold.
    automated: Automated,
    /// What its panel draws, while one is open.
    #[control]
    shown: Reader,
    tap: Tap,
}

const PORTS: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];

impl Unison {
    /// A unison at `rate`, for blocks of up to `max_frames`, its parameters
    /// at their defaults (the plug-in's: two voices, ±12 cents, PSOLA).
    #[must_use]
    #[expect(
        clippy::new_ret_no_self,
        reason = "an architect processor is made as its controller and its processor"
    )]
    pub fn new(rate: SampleRate, max_frames: u32) -> (UnisonController, UnisonProcessor) {
        Unison::with_values(Values::default(), rate, max_frames)
    }

    /// One with `values` set from the start.
    #[must_use]
    pub fn with_values(values: Values, rate: SampleRate, max_frames: u32) -> (UnisonController, UnisonProcessor) {
        let latencies = latencies(rate, max_frames);
        let frames = max_frames as usize;
        let (tap, shown) = sides::sides(f64::from(rate.hz()));
        Unison::pair(
            (values, unison::parameters()),
            latencies,
            latencies,
            values,
            values,
            None,
            output_gain(&values),
            [dsp_core::Glide::new(f64::from(rate.hz())); 2],
            Box::new(engine(&values, rate, max_frames)),
            vec![0.0; frames],
            vec![0.0; frames],
            Automated::new(unison::parameters()),
            shown,
            tap,
        )
    }
}

impl UnisonController {
    /// What its panel reads while it is open.
    #[must_use]
    pub fn reader(&self) -> Reader {
        self.shown.lock().clone()
    }

    /// Set parameter `id` to `value` (normalized), heard from the next block.
    ///
    /// # Errors
    ///
    /// [`UnisonError::NoSuchParameter`] for an id the contract doesn't have.
    pub fn set(&self, id: &ParameterId, value: Normalized) -> Result<(), UnisonError> {
        let mut held = self.held.lock();
        let at = held
            .1
            .iter()
            .position(|p| p.id == *id)
            .ok_or_else(|| UnisonError::NoSuchParameter { id: id.clone() })?;
        let mut values = held.0;
        values.0[at] = held.1[at].plain(value);
        held.0 = values;
        drop(held);
        self.set_values(values);
        Ok(())
    }

    /// Set parameter number `index` (its place in the contract's list: an
    /// effect slot's numbering).
    ///
    /// # Errors
    ///
    /// As [`set`](Self::set).
    pub fn set_index(&self, index: u32, value: Normalized) -> Result<(), UnisonError> {
        let id = self.held.lock().1.get(index as usize).map(|p| p.id.clone());
        self.set(
            &id.ok_or(UnisonError::NoSuchParameter {
                id: ParameterId::Number(index),
            })?,
            value,
        )
    }

    /// Set exactly `values` (number, normalized), every other parameter at
    /// its default: what a slot's list of values means. Numbers it doesn't
    /// have are ignored.
    pub fn set_all(&self, values: impl IntoIterator<Item = (u32, Normalized)>) {
        let mut all = Values::default();
        let mut held = self.held.lock();
        for (index, value) in values {
            if let Some(parameter) = held.1.get(index as usize) {
                all.0[index as usize] = parameter.plain(value);
            }
        }
        if all == held.0 {
            return;
        }
        held.0 = all;
        drop(held);
        self.set_values(all);
    }

    /// The parameters as last set.
    #[must_use]
    pub fn values(&self) -> Values {
        self.held.lock().0
    }

    /// The latency the values as last set ask for: their engine's.
    #[must_use]
    pub fn latency(&self) -> u32 {
        latency_of(&self.held.lock().0, &self.control_latencies.lock())
    }

    /// The most latency it can have: the slowest engine's.
    #[must_use]
    pub fn most_latency(&self) -> u32 {
        self.control_latencies.lock().iter().copied().max().unwrap_or(0)
    }
}

impl UnisonProcessor {
    /// Voice the engine with the values last taken: in a graph, an engine
    /// whose latency isn't the one granted waits (the last stays) until it
    /// is.
    fn follow(&mut self) {
        let mut next = self.taken;
        if let Some(frames) = self.granted
            && latency_of(&self.taken, &self.latencies) != frames
        {
            next.0[ENGINE] = self.playing.0[ENGINE];
        }
        if next != self.playing {
            self.engine.config = config(&next);
            self.engine.update_voicing();
            self.gain = output_gain(&next);
            self.playing = next;
        }
    }
}

impl Processor for UnisonProcessor {
    fn name(&self) -> &'static str {
        "unison"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    fn latency(&self) -> u32 {
        latency_of(&self.playing, &self.latencies)
    }

    fn compensate(&mut self, frames: u32) {
        self.granted = Some(frames);
        self.follow();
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

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        if self.values.updated() | self.automated.moved() {
            self.taken = *self.values.read();
            // One that moves the latency waits for the graph: not from an envelope.
            let latency = latency_of(&self.taken, &self.latencies);
            self.automated
                .over(&mut self.taken.0, |next| latency_of(&Values(*next), &self.latencies) == latency);
            self.follow();
        }
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let frames = (block.frames as usize).min(self.left.len()).min(out.frames()).min(input.frames());
        if frames == 0 || input.channels() == 0 {
            return;
        }
        // A mono input is both sides, as the plug-in read it.
        let right = if input.channels() > 1 { 1 } else { 0 };
        for k in 0..frames {
            self.left[k] = f64::from(playable(input.channel(0)[k]));
            self.right[k] = f64::from(playable(input.channel(right)[k]));
        }
        self.engine.process(&mut self.left[..frames], &mut self.right[..frames]);
        for (channel, buffer) in [(0, &self.left), (1, &self.right)] {
            if channel < out.channels() {
                for (into, from) in out.channel_mut(channel)[..frames].iter_mut().zip(&buffer[..frames]) {
                    *into = (*from * self.level[channel].next(self.gain)) as f32;
                }
            }
        }
        if self.tap.is_watched() {
            self.tap.before(input.channel(0)[..frames].iter().copied());
            self.tap.after(out.channel(0)[..frames].iter().copied(), frames);
        }
    }
}

#[cfg(test)]
mod tests;
