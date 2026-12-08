//! The compressor on the engine: one stage of the FTS Comp plug-in,
//! `dynamics-dsp`'s [`CompChain`] (the extended core, or the measured
//! LA-2A model on the LA-2A profile, with its side-chain filters and
//! lookahead) as a [`processor::Processor`], ports `in` and `out` (stereo
//! sound), latency its lookahead.
//!
//! A controller/processor pair. Its parameters are the `comp` contract's
//! (`comp::parameters()`: their ids, ranges and defaults; a parameter's place
//! there is its number on an effect slot). They're set through the
//! **controller**, which keeps them as one value ([`Values`]) and publishes
//! it; the **processor** takes the newest at the start of a block and
//! writes it into the stage ([`Stage::sync`], the plug-in's `CompStage::sync`
//! at `6985ad98f`). Nothing it does on a change allocates: the lookahead's
//! storage is reserved when the stage is made, and a model is a value.
//!
//! The stack (stages 2 to 8, lanes, the sum) is not here: this is stage 1.
//! There's no tempo on a block yet, so a synced attack or release plays its
//! free time. A lookahead change moves its latency, which a graph reads
//! once, when the node is added.

use audio::Audio;
use comp::{PARAMETER_COUNT, SC_EQ_BANDS, id};
use dsp_core::audio::AudioConfig;
use dsp_core::time::{MusicalTime, SyncedTime, TimeMode};
use dynamics_dsp::comp::chain::SidechainBand;
use dynamics_dsp::comp::{CompChain, CompressorConfig, La2aControls, Model, ProcessSpec};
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
        for (value, parameter) in values.iter_mut().zip(comp::parameters()) {
            *value = parameter.default;
        }
        Values(values)
    }
}

impl Values {
    /// Parameter `id`'s value (stage 1's id).
    ///
    /// # Panics
    ///
    /// For an id the contract doesn't have: a bug here, not an input.
    #[must_use]
    pub fn get(&self, id: &str) -> f64 {
        self.0[comp::position(id).expect("a compressor parameter")]
    }

    /// Whether these select the measured LA-2A model.
    #[must_use]
    pub fn is_la2a(&self) -> bool {
        comp::profiles::profile_index(comp::profiles::LA2A) == Some(self.0[PROFILE].round().max(0.0) as usize)
    }
}

/// Where each parameter is in [`Values`]: the contract's order, which
/// `tests/play.rs` checks against its ids.
const THRESHOLD: usize = 0;
const RATIO: usize = 1;
const ATTACK: usize = 2;
const RELEASE: usize = 3;
const KNEE: usize = 4;
const MAKEUP: usize = 5;
const MIX: usize = 6;
const LINK: usize = 7;
const ATTACK_SYNC: usize = 8;
const ATTACK_NOTE: usize = 9;
const RELEASE_SYNC: usize = 10;
const RELEASE_NOTE: usize = 11;
const STYLE: usize = 12;
const CHARACTER: usize = 13;
const DRIVE: usize = 14;
const INPUT: usize = 15;
const AUTO_MAKEUP: usize = 16;
const RMS_MIX: usize = 17;
const FEEDBACK: usize = 18;
const HOLD: usize = 19;
const LOOKAHEAD: usize = 20;
const INERTIA: usize = 21;
const INERTIA_DECAY: usize = 22;
const SIDECHAIN_HIGH_PASS: usize = 23;
const SIDECHAIN_LOW_PASS: usize = 24;
const RANGE: usize = 25;
const EXPANDER_THRESHOLD: usize = 26;
const EXPANDER_RATIO: usize = 27;
const UPWARD_THRESHOLD: usize = 28;
const UPWARD_RATIO: usize = 29;
const CEILING: usize = 30;
const LA2A_PEAK_REDUCTION: usize = 31;
const LA2A_GAIN: usize = 32;
const PROFILE: usize = 33;
const SIDECHAIN_EQ: usize = 36;

/// The places above, with the contract's ids (checked by a test).
#[must_use]
pub fn places() -> Vec<(usize, String)> {
    let mut places: Vec<(usize, String)> = [
        (THRESHOLD, id::THRESHOLD),
        (RATIO, id::RATIO),
        (ATTACK, id::ATTACK),
        (RELEASE, id::RELEASE),
        (KNEE, id::KNEE),
        (MAKEUP, id::MAKEUP),
        (MIX, id::MIX),
        (LINK, id::LINK),
        (ATTACK_SYNC, id::ATTACK_SYNC),
        (ATTACK_NOTE, id::ATTACK_NOTE),
        (RELEASE_SYNC, id::RELEASE_SYNC),
        (RELEASE_NOTE, id::RELEASE_NOTE),
        (STYLE, id::STYLE),
        (CHARACTER, id::CHARACTER),
        (DRIVE, id::DRIVE),
        (INPUT, id::INPUT),
        (AUTO_MAKEUP, id::AUTO_MAKEUP),
        (RMS_MIX, id::RMS_MIX),
        (FEEDBACK, id::FEEDBACK),
        (HOLD, id::HOLD),
        (LOOKAHEAD, id::LOOKAHEAD),
        (INERTIA, id::INERTIA),
        (INERTIA_DECAY, id::INERTIA_DECAY),
        (SIDECHAIN_HIGH_PASS, id::SIDECHAIN_HIGH_PASS),
        (SIDECHAIN_LOW_PASS, id::SIDECHAIN_LOW_PASS),
        (RANGE, id::RANGE),
        (EXPANDER_THRESHOLD, id::EXPANDER_THRESHOLD),
        (EXPANDER_RATIO, id::EXPANDER_RATIO),
        (UPWARD_THRESHOLD, id::UPWARD_THRESHOLD),
        (UPWARD_RATIO, id::UPWARD_RATIO),
        (CEILING, id::CEILING),
        (LA2A_PEAK_REDUCTION, id::LA2A_PEAK_REDUCTION),
        (LA2A_GAIN, id::LA2A_GAIN),
        (PROFILE, id::PROFILE),
    ]
    .into_iter()
    .map(|(at, id)| (at, id.to_owned()))
    .collect();
    for band in 0..SC_EQ_BANDS {
        for (n, id) in [id::SC_SHAPE, id::SC_FREQ, id::SC_GAIN, id::SC_Q].into_iter().enumerate() {
            places.push((SIDECHAIN_EQ + 4 * band + n, comp::band_id(id, band)));
        }
    }
    places
}

/// One compressor stage: the chain, and the LA-2A model's controls as last
/// installed (a new model only when they move).
pub struct Stage {
    pub chain: CompChain,
    model: Option<CompressorConfig>,
    rate: f64,
    /// In a graph: the lookahead the graph compensates, in frames
    /// ([`Processor::compensate`]). The lookahead moves only to that, so the
    /// compressor and the paths around it move on the same block. `None`
    /// run by hand: the lookahead follows its value at once.
    granted: Option<u32>,
    /// The lookahead its value asks for, ms.
    wanted_ms: f64,
}

/// The frames a lookahead of `ms` is at `rate`: what the chain rounds it to.
#[must_use]
pub fn lookahead_frames(ms: f64, rate: f64) -> u32 {
    u32::try_from(dsp_core::num::f64_to_index(
        (ms.min(comp::MAX_LOOKAHEAD_MS) / 1000.0 * rate).round(),
    ))
    .unwrap_or(u32::MAX)
}

impl Stage {
    /// A stage playing `values` at `rate`, for blocks of up to `max_frames`:
    /// the lookahead's longest storage reserved, on its model from the
    /// first sample.
    #[must_use]
    pub fn new(values: &Values, rate: SampleRate, max_frames: u32) -> Stage {
        let mut chain = CompChain::new();
        chain.update(AudioConfig {
            sample_rate: f64::from(rate.hz()),
            max_buffer_size: max_frames as usize,
        });
        let mut stage = Stage::with_chain(chain, rate);
        stage.sync(values);
        stage.chain.reset();
        stage
    }

    /// A stage playing `chain` as it's set up (`chain.update` already called
    /// at `rate`): how `dynamics-dsp`'s reference renders run through the
    /// engine.
    #[must_use]
    pub fn with_chain(mut chain: CompChain, rate: SampleRate) -> Stage {
        chain.reserve_lookahead(comp::MAX_LOOKAHEAD_MS);
        let wanted_ms = chain.lookahead_samples as f64 * 1000.0 / f64::from(rate.hz());
        Stage {
            chain,
            model: None,
            rate: f64::from(rate.hz()),
            granted: None,
            wanted_ms,
        }
    }

    /// Write `values` into the chain. Allocation-free: every setter
    /// re-tunes, the lookahead stays inside its reserved storage, and the
    /// LA-2A model is a value.
    pub fn sync(&mut self, values: &Values) {
        let v = &values.0;
        // The LA-2A profile selects the measured model, with its native dial
        // positions; every other profile plays the extended core.
        if values.is_la2a() {
            let mut controls = CompressorConfig::new(Model::La2aGray(La2aControls {
                peak_reduction: v[LA2A_PEAK_REDUCTION],
                gain: v[LA2A_GAIN],
            }));
            controls.mix = v[MIX];
            controls.stereo_link = v[LINK];
            if self.model != Some(controls)
                && let Ok(spec) = ProcessSpec::new(self.rate, 1)
                && let Ok(prepared) = controls.prepare(spec)
            {
                self.chain.set_model(&prepared);
                self.model = Some(controls);
            }
        } else {
            self.chain.clear_model();
            self.model = None;
        }
        let c = &mut self.chain.comp;
        c.set_threshold(v[THRESHOLD]);
        c.set_ratio(v[RATIO]);
        c.set_attack_ms(synced(v[ATTACK_SYNC], v[ATTACK], v[ATTACK_NOTE]).resolve_ms_clamped(
            None,
            comp::MIN_ATTACK_MS,
            comp::MAX_ATTACK_MS,
        ));
        c.set_release_ms(synced(v[RELEASE_SYNC], v[RELEASE], v[RELEASE_NOTE]).resolve_ms_clamped(
            None,
            comp::MIN_RELEASE_MS,
            comp::MAX_RELEASE_MS,
        ));
        c.set_knee(v[KNEE]);
        c.set_fold(v[MIX]);
        c.output_gain_db = v[MAKEUP];
        c.channel_link = v[LINK];
        c.set_style(v[STYLE].round() as i32);
        c.set_range_db(v[RANGE]);
        c.character_mode = v[CHARACTER].round() as i32;
        c.drive = v[DRIVE];
        c.input_gain_db = v[INPUT];
        c.auto_makeup = v[AUTO_MAKEUP] >= 0.5;
        c.detector_rms_mix = v[RMS_MIX];
        c.feedback = v[FEEDBACK];
        c.hold_ms = v[HOLD];
        c.inertia = v[INERTIA];
        c.inertia_decay = v[INERTIA_DECAY];
        c.expander_threshold_db = v[EXPANDER_THRESHOLD];
        c.expander_ratio = v[EXPANDER_RATIO];
        c.upward_threshold_db = v[UPWARD_THRESHOLD];
        c.upward_ratio = v[UPWARD_RATIO];
        c.ceiling = v[CEILING];
        c.update(self.rate);
        self.chain.set_sidechain_eq(core::array::from_fn(|band| {
            let at = SIDECHAIN_EQ + 4 * band;
            SidechainBand {
                shape: v[at].round().max(0.0) as u32,
                freq_hz: v[at + 1],
                gain_db: v[at + 2],
                q: v[at + 3],
            }
        }));
        self.chain.set_sidechain_freq(v[SIDECHAIN_HIGH_PASS]);
        self.chain.set_sidechain_lowpass_freq(v[SIDECHAIN_LOW_PASS]);
        self.wanted_ms = v[LOOKAHEAD].min(comp::MAX_LOOKAHEAD_MS);
        self.follow_lookahead();
    }

    /// The graph compensates `frames` of lookahead from now on.
    pub fn compensate(&mut self, frames: u32) {
        self.granted = Some(frames);
        self.follow_lookahead();
    }

    /// The lookahead its value asks for, unless a graph has granted another:
    /// then the granted one (the value's own, once the graph has caught up).
    fn follow_lookahead(&mut self) {
        match self.granted {
            Some(frames) if lookahead_frames(self.wanted_ms, self.rate) != frames => {
                self.chain.set_lookahead(f64::from(frames) * 1000.0 / self.rate);
            }
            Some(_) | None => self.chain.set_lookahead(self.wanted_ms),
        }
    }

    /// The frames its output is late by: its lookahead.
    #[must_use]
    pub fn latency(&self) -> u32 {
        u32::try_from(self.chain.lookahead_samples).unwrap_or(u32::MAX)
    }
}

/// A time in ms: `free_ms`, or (synced) note value `note` at the tempo,
/// which a block doesn't carry yet: the free time.
fn synced(sync: f64, free_ms: f64, note: f64) -> SyncedTime {
    SyncedTime {
        mode: if sync >= 0.5 { TimeMode::Synced } else { TimeMode::Free },
        free_ms,
        division: MusicalTime::from_param(note.round() as i32),
    }
}

/// Why a parameter wasn't set.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum CompError {
    #[error("the compressor has no parameter {id:?}")]
    NoSuchParameter { id: ParameterId },
}

/// The compressor.
#[architect::processor(name = "comp")]
pub struct Comp {
    /// Its parameters: set on the control side, taken at a block's start.
    #[value]
    #[init(Values::default())]
    values: Values,
    /// What the control side has set, and the contract's parameters.
    #[control]
    held: (Values, Vec<Parameter>),
    /// The rate, to say the lookahead in frames.
    #[control]
    rate: f64,
    stage: Box<Stage>,
}

const PORTS: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];

impl Comp {
    /// A compressor at `rate`, for blocks of up to `max_frames`, its
    /// parameters at their defaults (the contract's: the Control profile).
    #[must_use]
    pub fn new(rate: SampleRate, max_frames: u32) -> (CompController, CompProcessor) {
        Comp::with_values(Values::default(), rate, max_frames)
    }

    /// A compressor with `values` set from the start.
    #[must_use]
    pub fn with_values(values: Values, rate: SampleRate, max_frames: u32) -> (CompController, CompProcessor) {
        let stage = Stage::new(&values, rate, max_frames);
        Comp::pair((values, comp::parameters()), f64::from(rate.hz()), Box::new(stage))
    }

    /// A compressor playing `stage` as it's set up: how `dynamics-dsp`'s
    /// reference renders run through the engine. Its controller holds the
    /// defaults; the first value set through it writes them all in.
    #[must_use]
    pub fn with_stage(stage: Stage) -> (CompController, CompProcessor) {
        let rate = stage.rate;
        Comp::pair((Values::default(), comp::parameters()), rate, Box::new(stage))
    }
}

impl CompController {
    /// Set parameter `id` to `value` (normalized), heard from the next block.
    ///
    /// # Errors
    ///
    /// [`CompError::NoSuchParameter`] for an id the contract doesn't have.
    pub fn set(&self, id: &ParameterId, value: Normalized) -> Result<(), CompError> {
        let mut held = self.held.lock();
        let at = held
            .1
            .iter()
            .position(|p| p.id == *id)
            .ok_or_else(|| CompError::NoSuchParameter { id: id.clone() })?;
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
    pub fn set_index(&self, index: u32, value: Normalized) -> Result<(), CompError> {
        let id = self.held.lock().1.get(index as usize).map(|p| p.id.clone());
        self.set(
            &id.ok_or(CompError::NoSuchParameter {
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

    /// The latency the values as last set ask for: their lookahead, in
    /// frames. A graph compensates it (`graph_engine::GraphController::set_latency`).
    #[must_use]
    pub fn latency(&self) -> u32 {
        lookahead_frames(self.held.lock().0.0[LOOKAHEAD], *self.rate.lock())
    }

    /// The most latency it can have: its longest lookahead.
    #[must_use]
    pub fn most_latency(&self) -> u32 {
        lookahead_frames(comp::MAX_LOOKAHEAD_MS, *self.rate.lock())
    }
}

impl Processor for CompProcessor {
    fn name(&self) -> &'static str {
        "comp"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    fn latency(&self) -> u32 {
        self.stage.latency()
    }

    fn compensate(&mut self, frames: u32) {
        self.stage.compensate(frames);
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        if self.values.updated() {
            let values = *self.values.read();
            self.stage.sync(&values);
        }
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        let frames = (block.frames as usize).min(out.frames()).min(input.frames());
        let last = input.channels().saturating_sub(1);
        let right_out = out.channels() > 1;
        for k in 0..frames {
            let mut left = f64::from(input.channel(0)[k]);
            let mut right = f64::from(input.channel(1.min(last))[k]);
            self.stage.chain.process_sample(&mut left, &mut right);
            out.channel_mut(0)[k] = left as f32;
            if right_out {
                out.channel_mut(1)[k] = right as f32;
            }
        }
    }
}
