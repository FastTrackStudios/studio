//! The mic modeller on the engine: `mic-modeling-dsp`'s mics as a
//! [`processor::Processor`]. Ports `in` (a capsule pair: the front capsule
//! on channel 0, the rear on channel 1; a mono input is both) and `out`
//! (the modelled mic on both channels, or in 180 mode mic 1 forward on the
//! left and mic 2 facing back on the right). Latency: the reference's
//! look-ahead, half a millisecond ([`mic_modeling_dsp::latency`]: 24 frames
//! at 48 kHz), which the models' kernels carry.
//!
//! A controller/processor pair. Its parameters are the `mic-modeling`
//! contract's (`mic_modeling::parameters()`; a parameter's place there is
//! its number on an effect slot), set through the **controller**, which
//! keeps them as one value ([`Values`]) and publishes it; the
//! **processor** takes the newest at a block's start and writes it into
//! the mics ([`Mics::sync`], the plug-in's `sync` at `6985ad98f`).
//!
//! Which **models** play (mic 1's and mic 2's type, dual, 180, the source
//! pair, the link) is a [`Want`]. A model is read from its file and its
//! kernels laid out, which allocates, so the controller builds the new
//! [`Mics`] on its side, from the [`Models`] it was made with, and hands
//! it over whole; the processor swaps it in at the next block and sends
//! the old one back to be freed there. The plug-in did the same on a
//! loader thread.
//!
//! Where a model comes from is the assembly's to say: [`installed`] reads
//! them from a folder (old Studio's `$FTS_MIC_MODELS` layout). A mic not
//! installed plays as the default mic (LD-47K), as the plug-in did; with
//! not even that one, there's no mic to make ([`MicError::NoModel`]).

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::Arc,
};

use architect::rt::{self, Busy, Collector, GiveBack};
use audio::Audio;
use dsp_core::playable;
use mic_modeling::{DEFAULT_MIC, PARAMETER_COUNT, Solo, id};
use mic_modeling_dsp::{DualMic, DualSettings, MicChain, MicModel, Settings, StereoMic, StereoSettings};
use parameters::{Automated, Normalized, Parameter, ParameterId};
use processor::{Inputs, Outputs, Port, Processor};
use time::{Block, SampleRate};

/// How many mics may be on their way at once (sent, or back and not yet freed).
const IN_FLIGHT: usize = 4;

/// Every parameter's plain value, in the contract's order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Values(pub [f64; PARAMETER_COUNT]);

impl Default for Values {
    /// Every parameter at its default.
    fn default() -> Values {
        let mut values = [0.0; PARAMETER_COUNT];
        for (value, parameter) in values.iter_mut().zip(mic_modeling::parameters()) {
            *value = parameter.default;
        }
        Values(values)
    }
}

/// Where each parameter is in [`Values`]: the contract's order, which
/// `tests/play.rs` holds against its ids.
const TYPE_1: usize = 0;
const PATTERN_1: usize = 1;
const FILTER_1: usize = 2;
const AXIS_1: usize = 3;
const DUAL: usize = 4;
const MIX: usize = 5;
const TYPE_2: usize = 6;
const PATTERN_2: usize = 7;
const FILTER_2: usize = 8;
const AXIS_2: usize = 9;
const ALIGN: usize = 10;
const SOLO: usize = 11;
const PROXIMITY: usize = 12;
const OUTPUT: usize = 13;
const PHASE: usize = 14;
const REAR_TRIM: usize = 15;
const SWAP: usize = 16;
const SOURCE: usize = 17;
const STEREO_180: usize = 18;
const LINK: usize = 19;
const PAN: usize = 20;
const WIDTH: usize = 21;

/// The places above, checked against the contract's ids (by a test).
#[must_use]
pub fn places() -> Vec<(usize, &'static str)> {
    vec![
        (TYPE_1, id::TYPE_1),
        (PATTERN_1, id::PATTERN_1),
        (FILTER_1, id::FILTER_1),
        (AXIS_1, id::AXIS_1),
        (DUAL, id::DUAL),
        (MIX, id::MIX),
        (TYPE_2, id::TYPE_2),
        (PATTERN_2, id::PATTERN_2),
        (FILTER_2, id::FILTER_2),
        (AXIS_2, id::AXIS_2),
        (ALIGN, id::ALIGN),
        (SOLO, id::SOLO),
        (PROXIMITY, id::PROXIMITY),
        (OUTPUT, id::OUTPUT),
        (PHASE, id::PHASE),
        (REAR_TRIM, id::REAR_TRIM),
        (SWAP, id::SWAP),
        (SOURCE, id::SOURCE),
        (STEREO_180, id::STEREO_180),
        (LINK, id::LINK),
        (PAN, id::PAN),
        (WIDTH, id::WIDTH),
    ]
}

/// Which models a set of mics is made of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Want {
    pub mic1: usize,
    pub mic2: usize,
    pub dual: bool,
    /// The 180 pair (mic 2's backward model) rather than a dual mix.
    pub stereo: bool,
    pub source: usize,
}

/// One model asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wanted {
    /// Its place in [`mic_modeling::MICS`].
    pub mic: usize,
    /// Its place in [`mic_modeling::SOURCES`].
    pub source: usize,
    /// The rate it was measured at, Hz.
    pub rate: u32,
    /// The 180's backward model rather than the forward one.
    pub backward: bool,
}

/// Where models come from: the model asked for, or none when it isn't there.
pub type Models = Arc<dyn Fn(Wanted) -> Option<MicModel> + Send + Sync>;

fn index(value: f64) -> usize {
    value.round().max(0.0) as usize
}

fn on(value: f64) -> bool {
    value >= 0.5
}

impl Values {
    /// Parameter `id`'s value.
    ///
    /// # Panics
    ///
    /// For an id the contract doesn't have: a bug here, not an input.
    #[must_use]
    pub fn get(&self, id: &str) -> f64 {
        self.0[mic_modeling::position(id).expect("a mic-modeling parameter")]
    }

    /// 180 with Link: mic 2 is mic 1's type, pattern, filter and axis.
    fn linked(&self) -> bool {
        on(self.0[STEREO_180]) && on(self.0[LINK])
    }

    /// The models these select.
    #[must_use]
    pub fn want(&self) -> Want {
        let v = &self.0;
        Want {
            mic1: index(v[TYPE_1]),
            mic2: index(if self.linked() { v[TYPE_1] } else { v[TYPE_2] }),
            dual: on(v[DUAL]),
            stereo: on(v[STEREO_180]),
            source: index(v[SOURCE]),
        }
    }

    /// Mic 1's settings, or (`second`) mic 2's. The contract's percent is a
    /// fraction; the DSP's proximity is in percent.
    #[must_use]
    pub fn settings(&self, second: bool) -> Settings {
        let v = &self.0;
        let (pattern, filter, axis) = if second && !self.linked() {
            (PATTERN_2, FILTER_2, AXIS_2)
        } else {
            (PATTERN_1, FILTER_1, AXIS_1)
        };
        Settings {
            pattern: index(v[pattern]),
            axis_deg: v[axis],
            low_cut: index(v[filter]),
            proximity: v[PROXIMITY] * 100.0,
            output_db: v[OUTPUT],
            phase_invert: on(v[PHASE]),
            rear_trim_db: v[REAR_TRIM],
            swap: on(v[SWAP]),
        }
    }

    fn dual(&self) -> DualSettings {
        DualSettings {
            mix: self.0[MIX],
            align_cm: self.0[ALIGN],
            solo: Solo::from_index(index(self.0[SOLO])),
        }
    }

    fn stereo(&self) -> StereoSettings {
        StereoSettings {
            pan: self.0[PAN],
            width: self.0[WIDTH],
        }
    }
}

/// The mics that play: one, a dual pair mixed, or the 180's stereo pair.
pub enum Mics {
    Single(MicChain),
    Dual(DualMic),
    Stereo(StereoMic),
}

impl Mics {
    /// The mics `want` names at `rate`, from `models`: a mic that isn't
    /// there plays as the default mic.
    ///
    /// # Errors
    ///
    /// [`MicError::NoModel`] when neither it nor the default mic is there.
    pub fn new(want: Want, rate: SampleRate, models: &Models) -> Result<Mics, MicError> {
        Self::at_phase(want, rate, models, 0)
    }

    fn at_phase(want: Want, rate: SampleRate, models: &Models, phase: usize) -> Result<Mics, MicError> {
        let model = |mic: usize, backward: bool| {
            let wanted = |mic| Wanted {
                mic,
                source: want.source,
                rate: rate.hz(),
                backward,
            };
            models(wanted(mic))
                .or_else(|| models(wanted(DEFAULT_MIC)))
                .ok_or(MicError::NoModel { mic, rate: rate.hz() })
        };
        let first = MicChain::offset(model(want.mic1, false)?, phase);
        let other = phase.wrapping_add(109);
        Ok(if want.stereo {
            Mics::Stereo(StereoMic::new(first, MicChain::offset(model(want.mic2, true)?, other)))
        } else if want.dual {
            Mics::Dual(DualMic::new(first, MicChain::offset(model(want.mic2, false)?, other)))
        } else {
            Mics::Single(first)
        })
    }

    /// Write `values` into the mics, all but which models they are (the
    /// plug-in's `sync`). Allocation-free: a moved pattern, axis or low cut
    /// lays the kernels out again in place.
    pub fn sync(&mut self, values: &Values) {
        let (first, second) = (values.settings(false), values.settings(true));
        let apply = |chain: &mut MicChain, settings: Settings| {
            if chain.settings() != settings {
                chain.apply(settings, false);
            }
        };
        match self {
            Mics::Single(chain) => apply(chain, first),
            Mics::Dual(dual) => {
                apply(&mut dual.mic1, first);
                apply(&mut dual.mic2, second);
                dual.set(values.dual());
            }
            Mics::Stereo(stereo) => {
                apply(&mut stereo.forward, first);
                apply(&mut stereo.backward, second);
                // After the chains: the backward mic takes the forward one's
                // proximity base.
                stereo.set(values.stereo());
            }
        }
    }

    /// One capsule-pair frame in, the left and right out.
    pub fn process(&mut self, front: f64, rear: f64) -> (f64, f64) {
        match self {
            Mics::Single(chain) => {
                let y = chain.process(front, rear);
                (y, y)
            }
            Mics::Dual(dual) => {
                let y = dual.process(front, rear);
                (y, y)
            }
            Mics::Stereo(stereo) => stereo.process(front, rear),
        }
    }
}

/// The mics `values` select at `rate`, set to them: how the controller
/// makes them, and how a test makes the same to call directly.
///
/// # Errors
///
/// As [`Mics::new`].
pub fn mics(values: &Values, rate: SampleRate, models: &Models) -> Result<Mics, MicError> {
    at_phase(values, rate, models, 0)
}

fn at_phase(values: &Values, rate: SampleRate, models: &Models, phase: usize) -> Result<Mics, MicError> {
    let mut mics = Mics::at_phase(values.want(), rate, models, phase)?;
    mics.sync(values);
    Ok(mics)
}

/// The folder models are installed in: `$FTS_MIC_MODELS`, else
/// `fts/mic-models` under `$XDG_DATA_HOME` or `~/.local/share` (old
/// Studio's), given those variables.
#[must_use]
pub fn models_folder(fts_mic_models: Option<OsString>, xdg_data_home: Option<OsString>, home: Option<OsString>) -> PathBuf {
    fts_mic_models.map_or_else(
        || {
            xdg_data_home
                .map(PathBuf::from)
                .or_else(|| home.map(|home| PathBuf::from(home).join(".local/share")))
                .unwrap_or_default()
                .join("fts/mic-models")
        },
        PathBuf::from,
    )
}

/// Where `wanted` is under `folder`: `<rate>[-LX][-180]/<name>.micm`, the
/// mic's name with spaces as underscores. None for a mic there isn't.
#[must_use]
pub fn model_path(folder: &Path, wanted: Wanted) -> Option<PathBuf> {
    let name = mic_modeling::MICS.get(wanted.mic)?.replace(' ', "_");
    let set = format!(
        "{}{}{}",
        wanted.rate,
        if wanted.source == 1 { "-LX" } else { "" },
        if wanted.backward { "-180" } else { "" }
    );
    Some(folder.join(set).join(format!("{name}.micm")))
}

mod decoded;

/// Models read from `folder` (see [`model_path`]); a file that isn't there
/// or doesn't parse is a model that isn't there.
#[must_use]
pub fn installed(folder: PathBuf) -> Models {
    let models = decoded::shared();
    Arc::new(move |wanted| {
        let bytes = std::fs::read(model_path(&folder, wanted)?).ok()?;
        models.decode(bytes)
    })
}

/// Why a parameter wasn't set, or a mic wasn't made.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum MicError {
    #[error("the mic modeller has no parameter {id:?}")]
    NoSuchParameter { id: ParameterId },
    #[error("not installed: no model of this microphone at {rate} Hz")]
    NoModel { mic: usize, rate: u32 },
    #[error("too many new mics are on their way: try after the next block")]
    Busy,
}

impl From<Busy> for MicError {
    fn from(_: Busy) -> MicError {
        MicError::Busy
    }
}

/// The mic modeller.
#[architect::processor(name = "mic-modeling")]
pub struct Mic {
    /// Its parameters: set on the control side, taken at a block's start.
    #[value]
    #[init(Values::default())]
    values: Values,
    /// Mics to play from the next block on (other models), with the values
    /// each was made with.
    #[command(capacity = 4)]
    made: (Box<Mics>, Values),
    /// What the control side has set, and the contract's parameters.
    #[control]
    held: (Values, Vec<Parameter>),
    /// Where models come from, and the rate they're wanted at.
    #[control]
    models: (Models, SampleRate, usize),
    /// Replaced mics, back to the control side to be freed.
    returns: GiveBack<Box<Mics>>,
    #[control]
    collector: Collector<Box<Mics>>,
    mics: Box<Mics>,
    /// The values the mics play.
    playing: Values,
    /// The look-ahead the models carry at this rate, frames.
    latency: u32,
    /// What its envelopes hold.
    automated: Automated,
}

const PORTS: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];

impl Mic {
    /// A mic modeller at `rate`, its parameters at their defaults (an
    /// LD-47K, cardioid), its models from `models`.
    ///
    /// # Errors
    ///
    /// [`MicError::NoModel`] when not even the default mic is there.
    #[expect(
        clippy::new_ret_no_self,
        reason = "an architect processor is made as its controller and its processor"
    )]
    pub fn new(rate: SampleRate, models: Models) -> Result<(MicController, MicProcessor), MicError> {
        Mic::with_values(Values::default(), rate, models)
    }

    /// One with `values` set from the start.
    ///
    /// # Errors
    ///
    /// As [`Mic::new`].
    pub fn with_values(values: Values, rate: SampleRate, models: Models) -> Result<(MicController, MicProcessor), MicError> {
        Self::at_phase(values, rate, models, 0)
    }

    /// Schedule an insert from its persistent ID. A fresh render, a seek
    /// and a model replacement all use the same phase for this insert.
    ///
    /// # Errors
    ///
    /// As [`Mic::new`].
    pub fn insert(rate: SampleRate, models: Models, slot: &str) -> Result<(MicController, MicProcessor), MicError> {
        let phase = slot
            .bytes()
            .fold(0usize, |n, b| n.wrapping_mul(31).wrapping_add(usize::from(b)))
            .wrapping_mul(173);
        Self::at_phase(Values::default(), rate, models, phase)
    }

    fn at_phase(values: Values, rate: SampleRate, models: Models, phase: usize) -> Result<(MicController, MicProcessor), MicError> {
        let mics = at_phase(&values, rate, &models, phase)?;
        let (collector, returns) = rt::give_back(IN_FLIGHT);
        let latency = u32::try_from(mic_modeling_dsp::latency(f64::from(rate.hz()))).unwrap_or(0);
        // The mics are made with `values`: nothing is published until a value is set.
        Ok(Mic::pair(
            (values, mic_modeling::parameters()),
            (models, rate, phase),
            returns,
            collector,
            Box::new(mics),
            values,
            latency,
            Automated::new(mic_modeling::parameters()),
        ))
    }
}

impl MicController {
    /// Set parameter `id` to `value` (normalized), heard from the next block.
    ///
    /// # Errors
    ///
    /// [`MicError::NoSuchParameter`] for an id the contract doesn't have;
    /// [`MicError::NoModel`] when other models are asked for and aren't
    /// there (nothing changes); [`MicError::Busy`] when new mics can't be
    /// sent yet.
    pub fn set(&self, id: &ParameterId, value: Normalized) -> Result<(), MicError> {
        let (mut values, at) = {
            let held = self.held.lock();
            let at = held
                .1
                .iter()
                .position(|p| p.id == *id)
                .ok_or_else(|| MicError::NoSuchParameter { id: id.clone() })?;
            (held.0, at)
        };
        values.0[at] = self.held.lock().1[at].plain(value);
        self.apply(values)
    }

    /// Set parameter number `index` (its place in the contract's list: an
    /// effect slot's numbering).
    ///
    /// # Errors
    ///
    /// As [`set`](Self::set).
    pub fn set_index(&self, index: u32, value: Normalized) -> Result<(), MicError> {
        let id = self.held.lock().1.get(index as usize).map(|p| p.id.clone());
        self.set(
            &id.ok_or(MicError::NoSuchParameter {
                id: ParameterId::Number(index),
            })?,
            value,
        )
    }

    /// Set exactly `values` (number, normalized), every other parameter at
    /// its default: what a slot's list of values means. Numbers it doesn't
    /// have are ignored.
    ///
    /// # Errors
    ///
    /// [`MicError::NoModel`], [`MicError::Busy`]: as [`set`](Self::set).
    pub fn set_all(&self, values: impl IntoIterator<Item = (u32, Normalized)>) -> Result<(), MicError> {
        let mut all = Values::default();
        {
            let held = self.held.lock();
            for (index, value) in values {
                if let Some(parameter) = held.1.get(index as usize) {
                    all.0[index as usize] = parameter.plain(value);
                }
            }
        }
        self.apply(all)
    }

    /// The parameters as last set.
    #[must_use]
    pub fn values(&self) -> Values {
        self.held.lock().0
    }

    /// Free the mics that have come back. Returns how many.
    pub fn collect(&self) -> usize {
        self.collector.lock().collect()
    }

    /// Take `values`: new mics first where they want other models.
    fn apply(&self, values: Values) -> Result<(), MicError> {
        let before = self.held.lock().0;
        if values == before {
            return Ok(());
        }
        if values.want() != before.want() {
            let made = {
                let (models, rate, phase) = &*self.models.lock();
                at_phase(&values, *rate, models, *phase)?
            };
            let mut collector = self.collector.lock();
            collector.reserve()?;
            // `reserve` keeps the mics in flight within the queue's capacity.
            let _ = self.send_made((Box::new(made), values));
        }
        self.held.lock().0 = values;
        self.set_values(values);
        Ok(())
    }
}

impl Processor for MicProcessor {
    fn name(&self) -> &'static str {
        "mic-modeling"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    fn latency(&self) -> u32 {
        self.latency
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
        while let Some((mics, values)) = self.made.pop() {
            let replaced = core::mem::replace(&mut self.mics, mics);
            self.returns.give(replaced);
            self.playing = values;
        }
        // Values for other models wait for their mics, which the controller
        // sends before it publishes them (mics can arrive a block before
        // their values: older values would set them up for other models).
        if self.values.updated() | self.automated.moved() {
            let mut values = *self.values.read();
            // Other models are the control side's to send: not from an envelope.
            let want = values.want();
            self.automated.over(&mut values.0, |next| Values(*next).want() == want);
            if values != self.playing && values.want() == self.playing.want() {
                self.mics.sync(&values);
                self.playing = values;
            }
        }
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        if input.channels() == 0 {
            return;
        }
        let frames = (block.frames as usize).min(out.frames());
        let last = input.channels().saturating_sub(1);
        let rear_channel = 1.min(last);
        for k in 0..frames {
            let front = f64::from(playable(input.channel(0).get(k).copied().unwrap_or(0.0)));
            let rear = f64::from(playable(input.channel(rear_channel).get(k).copied().unwrap_or(0.0)));
            let (left, right) = self.mics.process(front, rear);
            for (channel, sample) in [(0, left), (1, right)] {
                if channel < out.channels() {
                    out.channel_mut(channel)[k] = sample as f32;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
