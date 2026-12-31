//! The brickwall limiter on the engine: `dynamics-dsp`'s [`Limiter`] as a
//! [`processor::Processor`], ports `in` and `out` (stereo sound). With its
//! true-peak switch off it has no latency (its attack is instant); with it
//! on, the look-ahead that holds the peaks between samples
//! ([`true_peak::LATENCY`]). In a graph, turning the switch waits until the
//! graph compensates the new latency; an envelope can't turn it.
//!
//! A controller/processor pair. Its parameters are the `limiter` contract's
//! (`limiter::parameters()`; a parameter's place there is its number on an
//! effect slot). They're set through the **controller**, which keeps them
//! as one value ([`Values`]) and publishes it; the **processor** takes the
//! newest at the start of a block and hands the limiter its [`Settings`]
//! ([`settings`], old Studio's FTS Limiter's per-block snapshot at
//! `6985ad98f`). Nothing a setting does allocates.

use audio::Audio;
use dynamics_dsp::limiter::{Limiter as Engine, Settings, true_peak};
use limiter::{PARAMETER_COUNT, id};
use parameters::{Automated, Normalized, Parameter, ParameterId};
use processor::{Inputs, Outputs, Port, Processor};
use time::{Block, SampleRate};

mod live;
mod master;

pub use live::Reader;
use live::Watch;
pub use master::MasterLimiter;

/// Every parameter's plain value, in the contract's order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Values(pub [f64; PARAMETER_COUNT]);

impl Default for Values {
    /// Every parameter at its default.
    fn default() -> Values {
        let mut values = [0.0; PARAMETER_COUNT];
        for (value, parameter) in values.iter_mut().zip(limiter::parameters()) {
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
        self.0[limiter::position(id).expect("a limiter parameter")]
    }
}

/// Where each parameter is in [`Values`]: the contract's order.
const INPUT: usize = 0;
const CEILING: usize = 1;
const RELEASE: usize = 2;
const CHARACTER: usize = 3;
const TRUE_PEAK: usize = 4;

/// The places above, with the contract's ids (checked by a test).
#[must_use]
pub fn places() -> Vec<(usize, &'static str)> {
    vec![
        (INPUT, id::INPUT),
        (CEILING, id::CEILING),
        (RELEASE, id::RELEASE),
        (CHARACTER, id::CHARACTER),
        (TRUE_PEAK, id::TRUE_PEAK),
    ]
}

/// The limiter's settings `values` select.
#[must_use]
pub fn settings(values: &Values) -> Settings {
    let v = &values.0;
    Settings {
        input_db: v[INPUT],
        ceiling_db: v[CEILING],
        release_ms: v[RELEASE],
        character: v[CHARACTER],
        true_peak: v[TRUE_PEAK] >= 0.5,
    }
}

/// The latency `values` ask for, frames.
#[must_use]
pub fn latency_of(values: &Values) -> u32 {
    if settings(values).true_peak { true_peak::LATENCY as u32 } else { 0 }
}

/// Why a parameter wasn't set.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum LimiterError {
    #[error("the limiter has no parameter {id:?}")]
    NoSuchParameter { id: ParameterId },
}

/// The limiter.
#[architect::processor(name = "limiter")]
pub struct Limiter {
    /// Its parameters: set on the control side, taken at a block's start.
    #[value]
    #[init(Values::default())]
    values: Values,
    /// What the control side has set, and the contract's parameters.
    #[control]
    held: (Values, Vec<Parameter>),
    limiter: Box<Engine>,
    /// The values last taken, and the latency a graph compensates (`None`
    /// run by hand: the switch is heard at once).
    taken: Values,
    granted: Option<u32>,
    /// The block in `f64`, left and right.
    left: Vec<f64>,
    right: Vec<f64>,
    /// What its envelopes hold.
    automated: Automated,
    /// What its panel draws, while one is open.
    #[control]
    shown: Reader,
    watch: Watch,
}

const PORTS: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];

impl Limiter {
    /// A limiter at `rate`, for blocks of up to `max_frames`, its
    /// parameters at their defaults (the contract's: -0.3 dB, true peak).
    #[must_use]
    #[expect(
        clippy::new_ret_no_self,
        reason = "an architect processor is made as its controller and its processor"
    )]
    pub fn new(rate: SampleRate, max_frames: u32) -> (LimiterController, LimiterProcessor) {
        Limiter::with_values(Values::default(), rate, max_frames)
    }

    /// A limiter with `values` set from the start.
    #[must_use]
    pub fn with_values(values: Values, rate: SampleRate, max_frames: u32) -> (LimiterController, LimiterProcessor) {
        let engine = Engine::new(f64::from(rate.hz()), settings(&values));
        let frames = max_frames as usize;
        let (watch, shown) = live::watch(f64::from(rate.hz()));
        Limiter::pair(
            (values, limiter::parameters()),
            Box::new(engine),
            values,
            None,
            vec![0.0; frames],
            vec![0.0; frames],
            Automated::new(limiter::parameters()),
            shown,
            watch,
        )
    }
}

impl LimiterController {
    /// Set parameter `id` to `value` (normalized), heard from the next block.
    ///
    /// # Errors
    ///
    /// [`LimiterError::NoSuchParameter`] for an id the contract doesn't have.
    pub fn set(&self, id: &ParameterId, value: Normalized) -> Result<(), LimiterError> {
        let mut held = self.held.lock();
        let at = held
            .1
            .iter()
            .position(|p| p.id == *id)
            .ok_or_else(|| LimiterError::NoSuchParameter { id: id.clone() })?;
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
    pub fn set_index(&self, index: u32, value: Normalized) -> Result<(), LimiterError> {
        let id = self.held.lock().1.get(index as usize).map(|p| p.id.clone());
        self.set(
            &id.ok_or(LimiterError::NoSuchParameter {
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

    /// What its panel reads while it is open.
    #[must_use]
    pub fn reader(&self) -> Reader {
        self.shown.lock().clone()
    }

    /// The latency the values as last set ask for.
    #[must_use]
    pub fn latency(&self) -> u32 {
        latency_of(&self.held.lock().0)
    }

    /// The most latency it can have: with the true-peak switch on.
    #[must_use]
    pub const fn most_latency(&self) -> u32 {
        true_peak::LATENCY as u32
    }
}

impl LimiterProcessor {
    /// Play the values last taken: in a graph, the true-peak switch waits
    /// until its latency is the one granted.
    fn follow(&mut self) {
        let mut settings = settings(&self.taken);
        if self.granted.is_some_and(|frames| frames != latency_of(&self.taken)) {
            settings.true_peak = self.limiter.settings().true_peak;
        }
        if self.limiter.settings() != settings {
            self.limiter.set_settings(settings);
        }
    }
}

impl Processor for LimiterProcessor {
    fn restart_dynamics(&mut self, _rolling: bool) {
        self.limiter.reset();
    }

    fn name(&self) -> &'static str {
        "limiter"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    fn latency(&self) -> u32 {
        self.limiter.latency() as u32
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
            // The switch moves the latency, and waits for the graph: not from an envelope.
            let latency = latency_of(&self.taken);
            self.automated.over(&mut self.taken.0, |next| latency_of(&Values(*next)) == latency);
            self.follow();
        }
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let frames = (block.frames as usize).min(self.left.len()).min(out.frames());
        let last = input.channels().saturating_sub(1);
        for (buffer, channel) in [(&mut self.left, 0), (&mut self.right, 1)] {
            for (into, from) in buffer[..frames].iter_mut().zip(input.channel(channel.min(last))) {
                *into = f64::from(*from);
            }
        }
        let drive = self.limiter.settings().input_db;
        let driven = self.watch.before([&self.left[..frames], &self.right[..frames]], drive);
        self.limiter.process(&mut self.left[..frames], &mut self.right[..frames]);
        if let Some(driven) = driven {
            let reduction = self.limiter.gain_reduction_db() as f32;
            self.watch.after(driven, [&self.left[..frames], &self.right[..frames]], reduction);
        }
        for (channel, buffer) in [(0, &self.left), (1, &self.right)] {
            if channel < out.channels() {
                for (into, from) in out.channel_mut(channel)[..frames].iter_mut().zip(&buffer[..frames]) {
                    *into = *from as f32;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
