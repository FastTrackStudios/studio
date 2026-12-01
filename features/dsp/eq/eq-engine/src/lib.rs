//! The EQ on the engine: one stage of the FTS EQ plug-in (the parametric
//! engine, `eq-dsp`'s `CanonicalEq`, or one of its hardware models, then
//! its output gain) as a [`processor::Processor`], ports `in` and `out`
//! (stereo sound).
//!
//! A controller/processor pair. Its parameters are the `eq` contract's
//! (`eq::parameters()`: their ids, ranges and defaults; a parameter's place
//! there is its number on an effect slot). They're set through the
//! **controller**, which keeps them as one value ([`Values`]) and publishes
//! it; the **processor** takes the newest at the start of a block and
//! writes it into the stage ([`sync`], the plug-in shell's `EqStage::sync`
//! at `6985ad98f`). Nothing the EQ does on a parameter change allocates
//! (`tests/play.rs` measures every parameter of every model), so nothing is
//! built on the control side.
//!
//! Differences from the plug-in's shell: each hardware model keeps its own
//! processor (the shell switched one between Pultec, API and SSL, which
//! rebuilds it); there is no side-chain input yet, so a band keyed from
//! outside hears its own input, as the plug-in's does with nothing routed.
//!
//! **Latency** is declared when the EQ is made: none, unless a spectral
//! band is on from the start (its STFT's). A graph reads it once, so a
//! spectral band switched on later plays late by the STFT, uncompensated,
//! until the slot is made again.

use audio::Audio;
use parameters::{Normalized, Parameter, ParameterId};
use processor::{Inputs, Outputs, Port, Processor};
use time::{Block, SampleRate};

/// Every parameter's plain value, in the contract's order (`eq-dsp`'s
/// [`eq_dsp::stage::Values`]: the stage's mapping lives there, shared with
/// a Signal chain's `eq` block).
pub type Values = eq_dsp::stage::Values;
/// One stage: every model's processor, the one it names playing, then the
/// output gain ([`eq_dsp::stage::Stage`]).
pub type Stage = eq_dsp::stage::Stage;

/// The stage `values` select, at `rate` for blocks of `max_frames`: how the
/// processor starts, and how a test makes the same one to call directly.
#[must_use]
pub fn stage(values: &Values, rate: SampleRate, max_frames: u32) -> Stage {
    eq_dsp::stage::stage(values, rate, max_frames)
}

/// Write `values` into `stage` ([`eq_dsp::stage::sync`]).
pub fn sync(stage: &mut Stage, values: &Values) {
    eq_dsp::stage::sync(stage, values);
}

/// Where the stage reads each model's first parameter, checked against the
/// contract's ids by a test ([`eq_dsp::stage::places`]).
#[must_use]
pub fn places() -> Vec<(usize, &'static str)> {
    eq_dsp::stage::places()
}

/// Why a parameter wasn't set.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum EqError {
    #[error("the EQ has no parameter {id:?}")]
    NoSuchParameter { id: ParameterId },
}

/// The EQ.
#[architect::processor(name = "eq")]
pub struct Eq {
    /// Its parameters: set on the control side, taken at a block's start.
    #[value]
    #[init(Values::default())]
    values: Values,
    /// What the control side has set, and the contract's parameters.
    #[control]
    held: (Values, Vec<Parameter>),
    stage: Box<Stage>,
    /// The latency declared when it was made.
    declared: u32,
    /// The block in `f64`, left and right.
    left: Vec<f64>,
    right: Vec<f64>,
}

const PORTS: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];

impl Eq {
    /// An EQ at `rate`, for blocks of up to `max_frames`, its parameters at
    /// their defaults (the contract's: two flat shelves).
    #[must_use]
    pub fn new(rate: SampleRate, max_frames: u32) -> (EqController, EqProcessor) {
        Eq::with_values(Values::default(), rate, max_frames)
    }

    /// An EQ with `values` set from the start: its latency is theirs.
    #[must_use]
    pub fn with_values(values: Values, rate: SampleRate, max_frames: u32) -> (EqController, EqProcessor) {
        let stage = stage(&values, rate, max_frames);
        Eq::assemble(values, stage, max_frames)
    }

    /// An EQ playing `stage` as it's set up: how eq-dsp's reference renders
    /// run through the engine. Its controller holds the defaults; the first
    /// value set through it writes them all into the stage.
    #[must_use]
    pub fn with_stage(stage: Stage, max_frames: u32) -> (EqController, EqProcessor) {
        Eq::assemble(Values::default(), stage, max_frames)
    }

    fn assemble(values: Values, stage: Stage, max_frames: u32) -> (EqController, EqProcessor) {
        let frames = max_frames as usize;
        let declared = stage.latency();
        // The stage is set already: nothing is published until a value is set.
        Eq::pair((values, eq::parameters()), Box::new(stage), declared, vec![0.0; frames], vec![0.0; frames])
    }
}

impl EqController {
    /// Set parameter `id` to `value` (normalized), heard from the next block.
    ///
    /// # Errors
    ///
    /// [`EqError::NoSuchParameter`] for an id the contract doesn't have.
    pub fn set(&self, id: &ParameterId, value: Normalized) -> Result<(), EqError> {
        let values = {
            let held = self.held.lock();
            let at = held.1.iter().position(|p| p.id == *id).ok_or_else(|| EqError::NoSuchParameter { id: id.clone() })?;
            let mut values = held.0;
            values.0[at] = held.1[at].plain(value);
            values
        };
        self.apply(values);
        Ok(())
    }

    /// Set parameter number `index` (its place in the contract's list: an
    /// effect slot's numbering).
    ///
    /// # Errors
    ///
    /// As [`set`](Self::set).
    pub fn set_index(&self, index: u32, value: Normalized) -> Result<(), EqError> {
        let id = self.held.lock().1.get(index as usize).map(|p| p.id.clone());
        self.set(&id.ok_or(EqError::NoSuchParameter { id: ParameterId::Number(index) })?, value)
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

    fn apply(&self, values: Values) {
        let mut held = self.held.lock();
        if held.0 != values {
            held.0 = values;
            self.set_values(values);
        }
    }
}

impl Processor for EqProcessor {
    fn name(&self) -> &'static str {
        "eq"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    fn latency(&self) -> u32 {
        self.declared
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        if self.values.updated() {
            let values = *self.values.read();
            sync(&mut self.stage, &values);
        }
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else { return };
        let frames = (block.frames as usize).min(self.left.len()).min(out.frames());
        let last = input.channels().saturating_sub(1);
        for (buffer, channel) in [(&mut self.left, 0), (&mut self.right, 1)] {
            for (into, from) in buffer[..frames].iter_mut().zip(input.channel(channel.min(last))) {
                *into = f64::from(*from);
            }
        }
        self.stage.process(&mut self.left[..frames], &mut self.right[..frames]);
        for (channel, buffer) in [(0, &self.left), (1, &self.right)] {
            if channel < out.channels() {
                for (into, from) in out.channel_mut(channel)[..frames].iter_mut().zip(&buffer[..frames]) {
                    *into = *from as f32;
                }
            }
        }
    }
}
