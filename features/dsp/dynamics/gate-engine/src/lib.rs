//! The drum gate on the engine: `dynamics-dsp`'s [`DrumGate`] as a
//! [`processor::Processor`], ports `in` and `out` (stereo sound, keyed from
//! its own input), latency its mode's look-ahead (5 ms, 1.5 ms on a snare
//! top).
//!
//! A controller/processor pair. Its parameters are the `gate` contract's
//! (`gate::parameters()`; a parameter's place there is its number on an
//! effect slot). They're set through the **controller**, which keeps them
//! as one value ([`Values`]) and publishes it; the **processor** takes the
//! newest at the start of a block and hands the gate its [`Settings`]
//! ([`settings`], old Studio's FTS Gate `drum_settings` at `6985ad98f`).
//! Nothing a setting does allocates: the delay lines are sized for the
//! longest look-ahead when the gate is made, and a mode only re-tunes its
//! filters. A mode change moves the latency, which a graph reads once,
//! when the node is added.

use audio::Audio;
use dynamics_dsp::gate::{DrumGate, Settings};
use gate::{Mode, PARAMETER_COUNT, id};
use parameters::{Normalized, Parameter, ParameterId};
use processor::{Inputs, Outputs, Port, Processor};
use time::{Block, SampleRate};

/// Every parameter's plain value, in the contract's order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Values(pub [f64; PARAMETER_COUNT]);

impl Default for Values {
    /// Every parameter at its default.
    fn default() -> Values {
        let mut values = [0.0; PARAMETER_COUNT];
        for (value, parameter) in values.iter_mut().zip(gate::parameters()) {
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
        self.0[gate::position(id).expect("a gate parameter")]
    }
}

/// Where each parameter is in [`Values`]: the contract's order.
const THRESHOLD: usize = 0;
const REDUCTION: usize = 1;
const LENGTH: usize = 2;
const MODE: usize = 3;
const DEBLEED: usize = 4;
const GHOST: usize = 5;
const OUTPUT: usize = 6;

/// The places above, with the contract's ids (checked by a test).
#[must_use]
pub fn places() -> Vec<(usize, &'static str)> {
    vec![
        (THRESHOLD, id::THRESHOLD),
        (REDUCTION, id::REDUCTION),
        (LENGTH, id::LENGTH),
        (MODE, id::MODE),
        (DEBLEED, id::DEBLEED),
        (GHOST, id::GHOST),
        (OUTPUT, id::OUTPUT),
    ]
}

/// The gate's settings `values` select.
#[must_use]
pub fn settings(values: &Values) -> Settings {
    let v = &values.0;
    Settings {
        mode: Mode::from_index(v[MODE].round().max(0.0) as usize),
        threshold_db: v[THRESHOLD],
        reduction_db: v[REDUCTION],
        length_ms: v[LENGTH],
        debleed: v[DEBLEED],
        ghost: v[GHOST] >= 0.5,
        output_db: v[OUTPUT],
    }
}

/// Why a parameter wasn't set.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum GateError {
    #[error("the gate has no parameter {id:?}")]
    NoSuchParameter { id: ParameterId },
}

/// The drum gate.
#[architect::processor(name = "gate")]
pub struct Gate {
    /// Its parameters: set on the control side, taken at a block's start.
    #[value]
    #[init(Values::default())]
    values: Values,
    /// What the control side has set, and the contract's parameters.
    #[control]
    held: (Values, Vec<Parameter>),
    /// The rate, to say a mode's look-ahead in frames (both sides).
    #[control]
    control_rate: f64,
    rate: f64,
    /// The values last taken, and the latency a graph compensates (`None`
    /// run by hand: a mode change is heard at once).
    taken: Values,
    granted: Option<u32>,
    gate: Box<DrumGate>,
}

/// The look-ahead of `values`' mode at `rate`, frames: the gate's latency.
#[must_use]
pub fn latency_of(values: &Values, rate: f64) -> u32 {
    u32::try_from(DrumGate::latency_for(settings(values).mode, rate)).unwrap_or(u32::MAX)
}

const PORTS: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];

impl Gate {
    /// A gate at `rate`, its parameters at their defaults (the contract's:
    /// a kick, at -30 dB).
    #[must_use]
    pub fn new(rate: SampleRate) -> (GateController, GateProcessor) {
        Gate::with_values(Values::default(), rate)
    }

    /// A gate with `values` set from the start.
    #[must_use]
    pub fn with_values(values: Values, rate: SampleRate) -> (GateController, GateProcessor) {
        let gate = DrumGate::new(f64::from(rate.hz()), 2, settings(&values));
        let hz = f64::from(rate.hz());
        Gate::pair((values, gate::parameters()), hz, hz, values, None, Box::new(gate))
    }
}

impl GateController {
    /// Set parameter `id` to `value` (normalized), heard from the next block.
    ///
    /// # Errors
    ///
    /// [`GateError::NoSuchParameter`] for an id the contract doesn't have.
    pub fn set(&self, id: &ParameterId, value: Normalized) -> Result<(), GateError> {
        let mut held = self.held.lock();
        let at = held.1.iter().position(|p| p.id == *id).ok_or_else(|| GateError::NoSuchParameter { id: id.clone() })?;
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
    pub fn set_index(&self, index: u32, value: Normalized) -> Result<(), GateError> {
        let id = self.held.lock().1.get(index as usize).map(|p| p.id.clone());
        self.set(&id.ok_or(GateError::NoSuchParameter { id: ParameterId::Number(index) })?, value)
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

    /// The latency the values as last set ask for: their mode's look-ahead.
    #[must_use]
    pub fn latency(&self) -> u32 {
        latency_of(&self.held.lock().0, *self.control_rate.lock())
    }

    /// The most latency it can have: the longest look-ahead of any mode.
    #[must_use]
    pub fn most_latency(&self) -> u32 {
        let rate = *self.control_rate.lock();
        u32::try_from((gate::MAX_LOOKAHEAD_MS * 0.001 * rate).ceil() as usize).unwrap_or(u32::MAX)
    }
}

impl GateProcessor {
    /// Take the values last taken: in a graph, a mode whose look-ahead
    /// isn't the one granted waits (the last mode stays) until it is.
    fn follow(&mut self) {
        let mut wanted = settings(&self.taken);
        if let Some(frames) = self.granted
            && latency_of(&self.taken, self.rate) != frames
        {
            wanted.mode = self.gate.settings().mode;
        }
        if self.gate.settings() != wanted {
            self.gate.set_settings(wanted);
        }
    }
}

impl Processor for GateProcessor {
    fn name(&self) -> &'static str {
        "gate"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    fn latency(&self) -> u32 {
        u32::try_from(self.gate.latency()).unwrap_or(u32::MAX)
    }

    fn compensate(&mut self, frames: u32) {
        self.granted = Some(frames);
        self.follow();
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        if self.values.updated() {
            self.taken = *self.values.read();
            self.follow();
        }
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else { return };
        let frames = (block.frames as usize).min(out.frames()).min(input.frames());
        let last = input.channels().saturating_sub(1);
        let right_out = out.channels() > 1;
        for k in 0..frames {
            let mut frame = [f64::from(input.channel(0)[k]), f64::from(input.channel(1.min(last))[k])];
            self.gate.process_frame(&mut frame, None);
            out.channel_mut(0)[k] = frame[0] as f32;
            if right_out {
                out.channel_mut(1)[k] = frame[1] as f32;
            }
        }
    }
}
