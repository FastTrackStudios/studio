//! The transient designer on the engine: `transient-dsp`'s
//! [`TransientDesigner`] as a [`processor::Processor`], ports `in` and `out`
//! (stereo sound), latency none (its detector looks back, never ahead).
//!
//! A controller/processor pair. Its parameters are the `transient`
//! contract's (`transient::parameters()`; a parameter's place there is its
//! number on an effect slot), set through the **controller**, which keeps
//! them as one value ([`Values`]) and publishes it; the **processor** takes
//! the newest at the start of a block and writes it into the shaper
//! ([`sync`], plugin-processors' `Transient::set_param`). Nothing it does
//! allocates: new settings are coefficients only.
//!
//! Unkeyed: a slot has no lane of hits to hand it, so it shapes every hit
//! and the key window waits for one (plugin-processors' keyed block, in a
//! signal chain, is where keying lives).

use audio::Audio;
use dsp_core::Glide;
use dynamics_dsp::history::Point;
pub use dynamics_dsp::panel::Reader;
use dynamics_dsp::panel::{self, Tap};
use parameters::{Automated, Normalized, Parameter, ParameterId};
use processor::{Inputs, Outputs, Port, Processor};
use time::{Block, SampleRate};
use transient::PARAMETER_COUNT;
use transient_dsp::{Settings, TransientDesigner};

/// Every parameter's plain value, in the contract's order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Values(pub [f64; PARAMETER_COUNT]);

impl Default for Values {
    /// Every parameter at its default.
    fn default() -> Values {
        let mut values = [0.0; PARAMETER_COUNT];
        for (value, row) in values.iter_mut().zip(&transient::TABLE) {
            *value = row.default;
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
        self.0[transient::position(id).expect("a transient parameter")]
    }

    /// The shaper's settings these make.
    #[must_use]
    pub fn settings(&self) -> Settings {
        let v = &self.0;
        Settings {
            attack_db: v[ATTACK],
            sustain_db: v[SUSTAIN],
            attack_ms: v[ATTACK_TIME],
            sustain_ms: v[SUSTAIN_TIME],
            key_window_ms: v[KEY_WINDOW],
        }
    }

    /// The gain after the shaping, as a factor.
    #[must_use]
    pub fn output(&self) -> f64 {
        10.0_f64.powf(self.0[OUTPUT] / 20.0)
    }
}

/// Where each parameter is in [`Values`]: the contract's order, which
/// `transient`'s tests fix.
const ATTACK: usize = 0;
const SUSTAIN: usize = 1;
const ATTACK_TIME: usize = 2;
const SUSTAIN_TIME: usize = 3;
const KEY_WINDOW: usize = 4;
const OUTPUT: usize = 5;

/// The places above, checked against the contract's ids (by a test).
#[must_use]
pub fn places() -> Vec<(usize, &'static str)> {
    use transient::id;
    vec![
        (ATTACK, id::ATTACK),
        (SUSTAIN, id::SUSTAIN),
        (ATTACK_TIME, id::ATTACK_TIME),
        (SUSTAIN_TIME, id::SUSTAIN_TIME),
        (KEY_WINDOW, id::KEY_WINDOW),
        (OUTPUT, id::OUTPUT),
    ]
}

/// Write `values` into `shaper`: new coefficients only where the settings
/// moved (the followers keep their state). Allocation-free.
pub fn sync(shaper: &mut TransientDesigner, values: &Values) {
    let settings = values.settings();
    if shaper.settings() != settings {
        shaper.set_settings(settings);
    }
}

/// One frame through `shaper`, then the output gain `output`: what the
/// processor does to every frame, and what a test does to call it directly.
#[must_use]
pub fn tick(shaper: &mut TransientDesigner, output: f64, left: f32, right: f32) -> (f32, f32) {
    let (left, right) = shaper.tick(f64::from(left), f64::from(right));
    ((left * output) as f32, (right * output) as f32)
}

/// Why a parameter wasn't set.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum TransientError {
    #[error("the transient designer has no parameter {id:?}")]
    NoSuchParameter { id: ParameterId },
}

/// The transient designer.
#[architect::processor(name = "transient")]
pub struct Transient {
    /// Its parameters: set on the control side, taken at a block's start.
    #[value]
    #[init(Values::default())]
    values: Values,
    /// What the control side has set, and the contract's parameters.
    #[control]
    held: (Values, Vec<Parameter>),
    shaper: TransientDesigner,
    /// The output gain, as a factor.
    output: f64,
    /// What its envelopes hold.
    automated: Automated,
    /// The output gain, on its way there.
    level: Glide,
    /// What its panel draws, while one is open.
    #[control]
    shown: Reader,
    tap: Tap,
}

/// How finely a panel is shown the gain, frames: an attack is over sooner
/// than a long block.
const SHOWN: usize = 64;

const PORTS: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];

impl Transient {
    /// A transient designer at `rate`, its parameters at their defaults
    /// (the contract's: a null).
    #[must_use]
    #[expect(
        clippy::new_ret_no_self,
        reason = "an architect processor is made as its controller and its processor"
    )]
    pub fn new(rate: SampleRate) -> (TransientController, TransientProcessor) {
        Transient::with_values(Values::default(), rate)
    }

    /// One with `values` set from the start.
    #[must_use]
    pub fn with_values(values: Values, rate: SampleRate) -> (TransientController, TransientProcessor) {
        let mut shaper = TransientDesigner::new(f64::from(rate.hz()));
        sync(&mut shaper, &values);
        let (tap, shown) = panel::tap(f64::from(rate.hz()));
        Transient::pair(
            (values, transient::parameters()),
            shaper,
            values.output(),
            Automated::new(transient::parameters()),
            Glide::new(f64::from(rate.hz())),
            shown,
            tap,
        )
    }
}

impl TransientController {
    /// Set parameter `id` to `value` (normalized), heard from the next block.
    ///
    /// # Errors
    ///
    /// [`TransientError::NoSuchParameter`] for an id the contract doesn't have.
    pub fn set(&self, id: &ParameterId, value: Normalized) -> Result<(), TransientError> {
        let mut held = self.held.lock();
        let at = held
            .1
            .iter()
            .position(|p| p.id == *id)
            .ok_or_else(|| TransientError::NoSuchParameter { id: id.clone() })?;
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
    pub fn set_index(&self, index: u32, value: Normalized) -> Result<(), TransientError> {
        let id = self.held.lock().1.get(index as usize).map(|p| p.id.clone());
        self.set(
            &id.ok_or(TransientError::NoSuchParameter {
                id: ParameterId::Number(index),
            })?,
            value,
        )
    }

    /// Set exactly `values` (number, normalized), every other parameter at
    /// its default: what a slot's list of values means. Numbers it doesn't
    /// have are ignored, as a plug-in ignores a parameter it doesn't have.
    pub fn set_all(&self, values: impl IntoIterator<Item = (u32, Normalized)>) {
        let mut all = Values::default();
        let mut held = self.held.lock();
        for (index, value) in values {
            if let Some(parameter) = held.1.get(index as usize) {
                all.0[index as usize] = parameter.plain(value);
            }
        }
        held.0 = all;
        drop(held);
        self.set_values(all);
    }

    /// What its panel reads while it is open: what is added as a gain over
    /// 0 dB, what is taken as one under it.
    #[must_use]
    pub fn reader(&self) -> Reader {
        self.shown.lock().clone()
    }

    /// The parameters as last set.
    #[must_use]
    pub fn values(&self) -> Values {
        self.held.lock().0
    }
}

impl Processor for TransientProcessor {
    fn restart_dynamics(&mut self, _rolling: bool) {
        self.shaper.reset();
    }

    fn name(&self) -> &'static str {
        "transient"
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

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        if self.values.updated() | self.automated.moved() {
            let mut values = *self.values.read();
            self.automated.over(&mut values.0, |_| true);
            sync(&mut self.shaper, &values);
            self.output = values.output();
        }
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let frames = (block.frames as usize).min(out.frames()).min(input.frames());
        let last = input.channels().saturating_sub(1);
        let watched = self.tap.is_watched();
        let step = if watched { SHOWN } else { frames.max(1) };
        for from in (0..frames).step_by(step) {
            let part = from..(from + step).min(frames);
            for k in part.clone() {
                let (left, right) = tick(
                    &mut self.shaper,
                    self.level.next(self.output),
                    input.channel(0)[k],
                    input.channel(1.min(last))[k],
                );
                out.channel_mut(0)[k] = left;
                if out.channels() > 1 {
                    out.channel_mut(1)[k] = right;
                }
            }
            if watched {
                let point = Point {
                    input_db: panel::peak_db((0..input.channels()).map(|c| &input.channel(c)[part.clone()])),
                    output_db: panel::peak_db((0..out.channels()).map(|c| &out.channel(c)[part.clone()])),
                    reduction_db: -self.shaper.gain_db() as f32,
                };
                self.tap.play(part.len(), point);
            }
        }
    }
}

#[cfg(test)]
mod tests;
