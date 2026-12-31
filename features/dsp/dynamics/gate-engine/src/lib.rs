//! FTS Gate on the engine, both its styles (old Studio's plug-in at
//! `6985ad98f`): **Classic**, `dynamics-dsp`'s classic gate (threshold with
//! hysteresis, attack, hold, release, range), the default; and **Drum**,
//! its [`DrumGate`]. Ports `in` and `out` (stereo sound) and `key` (stereo
//! sound: a sidechain, what a send into the gate's track's channels 3/4
//! brings). Latency: none on Classic; on Drum its mode's look-ahead (5 ms,
//! 1.5 ms on a snare top).
//!
//! Classic, as the plug-in played it: one gate for the frame, keyed by the
//! loudest channel of the input, or of the `key` input when Key is the
//! sidechain (silence when nothing is sent there: the gate stays shut), its
//! one gain applied to every channel. Drum: keyed from the `key` input when
//! its Sidechain switch is on. A style switch starts the newly playing
//! engine from silence, as the plug-in's did.
//!
//! A controller/processor pair. Its parameters are the `gate` contract's
//! (`gate::parameters()`; a parameter's place there is its number on an
//! effect slot). They're set through the **controller**, which keeps them
//! as one value ([`Values`]) and publishes it; the **processor** takes the
//! newest at the start of a block and hands the gate its [`Settings`]
//! ([`settings`], old Studio's FTS Gate `drum_settings` at `6985ad98f`).
//! Nothing a setting does allocates: both engines are made with the gate,
//! the delay lines sized for the longest look-ahead, and a mode only
//! re-tunes its filters. A style or mode that moves the latency waits, in
//! a graph, until the graph compensates it ([`Processor::compensate`]).

use audio::Audio;
use dynamics_dsp::gate::classic::{Gate as ClassicGate, GateConfig};
use dynamics_dsp::gate::{DrumGate, Settings};
use dynamics_dsp::history::Point;
pub use dynamics_dsp::panel::Reader;
use dynamics_dsp::panel::{self, Tap};
use gate::{Mode, PARAMETER_COUNT, Style, id};
use parameters::{Automated, Normalized, Parameter, ParameterId};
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
const STYLE: usize = 7;
const KEY: usize = 8;
const ATTACK: usize = 9;
const HOLD: usize = 10;
const RELEASE: usize = 11;
const RANGE: usize = 12;
const HYSTERESIS: usize = 13;
const SIDECHAIN: usize = 14;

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
        (STYLE, id::STYLE),
        (KEY, id::KEY),
        (ATTACK, id::ATTACK),
        (HOLD, id::HOLD),
        (RELEASE, id::RELEASE),
        (RANGE, id::RANGE),
        (HYSTERESIS, id::HYSTERESIS),
        (SIDECHAIN, id::SIDECHAIN),
    ]
}

fn index(value: f64) -> usize {
    value.round().max(0.0) as usize
}

/// The style `values` select.
#[must_use]
pub fn style(values: &Values) -> Style {
    Style::from_index(index(values.0[STYLE]))
}

/// The Classic style's tuning `values` select (the plug-in's
/// `current_config`: its range is an attenuation, the gate's a floor).
#[must_use]
pub fn config(values: &Values) -> GateConfig {
    let v = &values.0;
    GateConfig {
        threshold_db: v[THRESHOLD],
        hysteresis_db: v[HYSTERESIS],
        attack_ms: v[ATTACK],
        hold_ms: v[HOLD],
        release_ms: v[RELEASE],
        range_db: -v[RANGE],
    }
}

/// Whether the Classic style is keyed by the sidechain (the `key` input).
#[must_use]
pub fn keyed(values: &Values) -> bool {
    index(values.0[KEY]) == 1
}

/// Whether the Drum style is keyed by the sidechain.
#[must_use]
pub fn drum_keyed(values: &Values) -> bool {
    values.0[SIDECHAIN] >= 0.5
}

/// The gate's settings `values` select.
#[must_use]
pub fn settings(values: &Values) -> Settings {
    let v = &values.0;
    Settings {
        mode: Mode::from_index(index(v[MODE])),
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

/// FTS Gate.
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
    /// The style playing, and the values it plays.
    playing: (Style, Values),
    gate: Box<DrumGate>,
    classic: Box<ClassicGate>,
    landing: u8,
    /// What its envelopes hold.
    automated: Automated,
    /// What its panel draws, while one is open.
    #[control]
    shown: Reader,
    tap: Tap,
}

/// The gate's latency with `values` at `rate`, frames: none on Classic, the
/// look-ahead of the mode on Drum.
#[must_use]
pub fn latency_of(values: &Values, rate: f64) -> u32 {
    match style(values) {
        Style::Classic => 0,
        Style::Drum => u32::try_from(DrumGate::latency_for(settings(values).mode, rate)).unwrap_or(u32::MAX),
    }
}

const PORTS: &[Port] = &[
    Port::input::<Audio>("in"),
    Port::input::<Audio>("key"),
    Port::output::<Audio>("out"),
];

impl Gate {
    /// A gate at `rate`, its parameters at their defaults (the contract's:
    /// Classic, keyed by its input).
    #[must_use]
    #[expect(
        clippy::new_ret_no_self,
        reason = "an architect processor is made as its controller and its processor"
    )]
    pub fn new(rate: SampleRate) -> (GateController, GateProcessor) {
        Gate::with_values(Values::default(), rate)
    }

    /// A gate with `values` set from the start.
    #[must_use]
    pub fn with_values(values: Values, rate: SampleRate) -> (GateController, GateProcessor) {
        let hz = f64::from(rate.hz());
        let gate = DrumGate::new(hz, 2, settings(&values));
        let classic = ClassicGate::new(hz, config(&values));
        let (tap, shown) = panel::tap(hz);
        Gate::pair(
            (values, gate::parameters()),
            hz,
            hz,
            values,
            None,
            (style(&values), values),
            Box::new(gate),
            Box::new(classic),
            0,
            Automated::new(gate::parameters()),
            shown,
            tap,
        )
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
        let at = held
            .1
            .iter()
            .position(|p| p.id == *id)
            .ok_or_else(|| GateError::NoSuchParameter { id: id.clone() })?;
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
        self.set(
            &id.ok_or(GateError::NoSuchParameter {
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

    /// The latency the values as last set ask for: none on Classic, their
    /// mode's look-ahead on Drum.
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
    /// Take the values last taken: in a graph, a style or mode whose
    /// latency isn't the one granted waits (the last stays) until it is.
    fn follow(&mut self) {
        let mut next = self.taken;
        if let Some(frames) = self.granted
            && latency_of(&self.taken, self.rate) != frames
        {
            next.0[STYLE] = self.playing.1.0[STYLE];
            next.0[MODE] = self.playing.1.0[MODE];
        }
        let next_style = style(&next);
        if next_style != self.playing.0 {
            // Switching styles: the newly playing engine starts from silence.
            self.gate.reset();
            self.classic.reset();
        }
        let wanted = settings(&next);
        if self.gate.settings() != wanted {
            self.gate.set_settings(wanted);
        }
        if next != self.playing.1 {
            self.classic.set_config(config(&next));
        }
        self.playing = (next_style, next);
    }

    /// The gain it plays now.
    fn gain(&self) -> f64 {
        match self.playing.0 {
            Style::Classic => self.classic.gain(),
            Style::Drum => self.gate.gain(),
        }
    }
}

impl Processor for GateProcessor {
    fn restart_dynamics(&mut self, rolling: bool) {
        self.gate.reset();
        if rolling {
            self.classic.reset();
        } else {
            self.classic.restart();
        }
        self.landing = if rolling { 32 } else { 0 };
    }

    fn name(&self) -> &'static str {
        "gate"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    fn latency(&self) -> u32 {
        match self.playing.0 {
            Style::Classic => 0,
            Style::Drum => u32::try_from(self.gate.latency()).unwrap_or(u32::MAX),
        }
    }

    fn compensate(&mut self, frames: u32) {
        self.granted = Some(frames);
        self.follow();
    }

    fn skip_bypassed(&mut self, entering: bool) -> bool {
        if self.values.updated() || self.automated.holds() {
            return false;
        }
        if entering {
            self.gate.reset();
            self.classic.reset();
        }
        true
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
            let (latency, rate) = (latency_of(&self.taken, self.rate), self.rate);
            self.automated
                .over(&mut self.taken.0, |next| latency_of(&Values(*next), rate) == latency);
            self.follow();
        }
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let sidechain = inputs.get::<Audio>(1);
        let frames = (block.frames as usize).min(out.frames()).min(input.frames());
        let last = input.channels().saturating_sub(1);
        let (style, values) = self.playing;
        match style {
            Style::Classic => {
                let key = if keyed(&values) { sidechain } else { None };
                let keyed = keyed(&values);
                for k in 0..frames {
                    // Linked detection: the loudest channel of the frame, the
                    // sidechain's when it keys the gate, else the input's.
                    let mut level = 0.0_f32;
                    match key {
                        Some(key) => (0..key.channels()).for_each(|c| level = level.max(key.channel(c).get(k).map_or(0.0, |s| s.abs()))),
                        None if keyed => {}
                        None => (0..input.channels()).for_each(|c| level = level.max(input.channel(c)[k].abs())),
                    }
                    if self.landing > 0 {
                        self.landing -= 1;
                        if self.classic.land(f64::from(level)) {
                            self.landing = 0;
                        }
                    }
                    let _ = self.classic.process_sample_keyed(0.0, f64::from(level));
                    let gain = self.classic.gain() as f32;
                    for channel in 0..out.channels() {
                        out.channel_mut(channel)[k] = input.channel(channel.min(last))[k] * gain;
                    }
                }
            }
            Style::Drum => {
                self.landing = 0;
                let key = if drum_keyed(&values) { sidechain } else { None };
                let right_out = out.channels() > 1;
                for k in 0..frames {
                    let mut frame = [f64::from(input.channel(0)[k]), f64::from(input.channel(1.min(last))[k])];
                    let sidechain = key.map(|key| {
                        let last = key.channels().saturating_sub(1);
                        // A mono sidechain keys both sides.
                        [f64::from(key.channel(0)[k]), f64::from(key.channel(1.min(last))[k])]
                    });
                    self.gate.process_frame(&mut frame, sidechain.as_ref().map(<[f64; 2]>::as_slice));
                    out.channel_mut(0)[k] = frame[0] as f32;
                    if right_out {
                        out.channel_mut(1)[k] = frame[1] as f32;
                    }
                }
            }
        }
        if self.tap.is_watched() {
            let point = Point {
                input_db: panel::peak_db((0..input.channels()).map(|c| &input.channel(c)[..frames])),
                output_db: panel::peak_db((0..out.channels()).map(|c| &out.channel(c)[..frames])),
                reduction_db: panel::reduction_db(self.gain()),
            };
            self.tap.play(frames, point);
        }
    }
}

#[cfg(test)]
mod tests;
