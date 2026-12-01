//! The EQ on the engine: one stage of the FTS EQ plug-in (the parametric
//! engine, `eq-dsp`'s [`CanonicalEq`], or one of its hardware models, then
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
use eq::{BAND_PARAMETERS, BANDS, PARAMETER_COUNT, STAGE_PARAMETERS, hardware as steps, id};
use eq_dsp::Placement;
use eq_dsp::hardware::hardware_eq::{Api550aSettings, HardwareEqModel, HardwareEqSettings, PultecEqp1aSettings, SslChannelSettings};
use eq_dsp::hardware::neve_1073::{Neve1073Hpf, Neve1073LowFreq, Neve1073MidFreq, Neve1073Model, Neve1073Settings};
use eq_dsp::host::{CanonicalBandConfig, CanonicalBandDynamics, CanonicalEq};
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
        for (value, parameter) in values.iter_mut().zip(eq::parameters()) {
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
        self.0[eq::position(id).expect("an eq parameter")]
    }

    /// Band `band`'s parameter `id` (an `eq::BAND_IDS` one).
    ///
    /// # Panics
    ///
    /// For a band or id the contract doesn't have.
    #[must_use]
    pub fn band(&self, band: usize, id: &str) -> f64 {
        self.0[eq::band_position(band, id).expect("an eq band parameter")]
    }

    /// The model these select, as an index into `eq::MODELS`.
    #[must_use]
    pub fn model(&self) -> usize {
        index(self.0[MODEL]).min(eq::MODELS.len() - 1)
    }
}

/// Where each parameter is in [`Values`]: the contract's order, which
/// `tests/play.rs` holds against its ids.
const MODEL: usize = 0;
const OUTPUT: usize = 1;
const DELTA: usize = 2;
const GAIN_SCALE: usize = 4;
const AUTO_GAIN: usize = 5;
const CHARACTER: usize = 6;
const OUTPUT_PAN: usize = 7;
const OUTPUT_PAN_MID_SIDE: usize = 8;
const NEVE: usize = 10;
const PULTEC: usize = 20;
const API: usize = 31;
const SSL: usize = 40;

/// The places above (each model's first), checked against the contract's
/// ids by a test.
#[must_use]
pub fn places() -> Vec<(usize, &'static str)> {
    vec![
        (MODEL, id::MODEL),
        (OUTPUT, id::OUTPUT),
        (DELTA, id::DELTA),
        (GAIN_SCALE, id::GAIN_SCALE),
        (AUTO_GAIN, id::AUTO_GAIN),
        (CHARACTER, id::CHARACTER),
        (OUTPUT_PAN, id::OUTPUT_PAN),
        (OUTPUT_PAN_MID_SIDE, id::OUTPUT_PAN_MID_SIDE),
        (NEVE, id::NEVE_EQ_IN),
        (NEVE + 9, id::NEVE_HIGH_GAIN),
        (PULTEC, id::PULTEC_EQ_IN),
        (PULTEC + 10, id::PULTEC_TRIM),
        (API, id::API_EQ_IN),
        (API + 8, id::API_TRIM),
        (SSL, id::SSL_EQ_IN),
        (SSL + 12, id::SSL_TRIM),
        (STAGE_PARAMETERS, "on_1"),
    ]
}

fn index(value: f64) -> usize {
    value.round().max(0.0) as usize
}

fn on(value: f64) -> bool {
    value > 0.5
}

/// One stage: every model's processor, the one [`Stage::model`] names
/// playing, then the output gain.
pub struct Stage {
    pub parametric: Box<CanonicalEq>,
    pub neve: Neve1073Model,
    pub pultec: HardwareEqModel,
    pub api: HardwareEqModel,
    pub ssl: HardwareEqModel,
    /// An index into `eq::MODELS`.
    pub model: usize,
    /// Linear.
    pub output_gain: f64,
}

impl Stage {
    /// A stage at `rate` for blocks of up to `max_frames`, every processor
    /// at its own defaults and the parametric engine playing, flat.
    #[must_use]
    pub fn new(rate: SampleRate, max_frames: u32) -> Stage {
        let hz = f64::from(rate.hz());
        let mut parametric = Box::new(CanonicalEq::new(hz));
        parametric.prepare(hz, max_frames.max(1));
        Stage {
            parametric,
            neve: Neve1073Model::new(hz, Neve1073Settings::default()),
            pultec: HardwareEqModel::new(hz, HardwareEqSettings::Pultec(PultecEqp1aSettings::default())),
            api: HardwareEqModel::new(hz, HardwareEqSettings::Api(Api550aSettings::default())),
            ssl: HardwareEqModel::new(hz, HardwareEqSettings::Ssl(SslChannelSettings::e_series())),
            model: 0,
            output_gain: 1.0,
        }
    }

    /// The frames it delays by now: the parametric engine's (a spectral
    /// band's STFT); a hardware model has none.
    #[must_use]
    pub fn latency(&self) -> u32 {
        if self.model == 0 { self.parametric.latency() } else { 0 }
    }

    /// One block, in place. Allocation-free.
    pub fn process(&mut self, left: &mut [f64], right: &mut [f64]) {
        match self.model {
            1 => self.pultec.process(left, right),
            2 => self.neve.process(left, right),
            3 => self.api.process(left, right),
            4 | 5 => self.ssl.process(left, right),
            _ => self.parametric.process(left, right),
        }
        // At 0 dB a multiply by exactly 1.0: the EQ is untouched.
        let gain = self.output_gain;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            *l *= gain;
            *r *= gain;
        }
    }
}

/// The stage `values` select, at `rate` for blocks of `max_frames`: how the
/// processor starts, and how a test makes the same one to call directly.
#[must_use]
pub fn stage(values: &Values, rate: SampleRate, max_frames: u32) -> Stage {
    let mut stage = Stage::new(rate, max_frames);
    sync(&mut stage, values);
    stage.parametric.reset();
    stage
}

/// The latency `values` ask for, given the spectral engine's: its STFT's
/// on the parametric model with any band on, spectral and with a range
/// (the engine's rule for putting the STFT in the path), else none.
#[must_use]
pub fn latency_of(values: &Values, spectral: u32) -> u32 {
    let v = &values.0;
    let band = |b: usize, field: usize| v[STAGE_PARAMETERS + b * BAND_PARAMETERS + field];
    let in_path = values.model() == 0 && (0..BANDS).any(|b| on(band(b, 0)) && on(band(b, 12)) && band(b, 7).abs() > 1.0e-3);
    if in_path { spectral } else { 0 }
}

/// `taken` with what decides the latency (the model, each band's on,
/// range and spectral switch) as `playing` has it: what plays while a graph
/// hasn't compensated `taken`'s latency.
fn held_back(taken: &Values, playing: &Values) -> Values {
    let mut next = *taken;
    next.0[MODEL] = playing.0[MODEL];
    for b in 0..BANDS {
        for field in [0, 7, 12] {
            let at = STAGE_PARAMETERS + b * BAND_PARAMETERS + field;
            next.0[at] = playing.0[at];
        }
    }
    next
}

/// The spectral engine's latency at `rate` for blocks of `max_frames`:
/// a stage with one spectral band, asked (an allocation: the control side's).
#[must_use]
pub fn spectral_latency(rate: SampleRate, max_frames: u32) -> u32 {
    let mut values = Values::default();
    for (field, value) in [(0, 1.0), (7, -6.0), (12, 1.0)] {
        values.0[STAGE_PARAMETERS + field] = value;
    }
    stage(&values, rate, max_frames).latency()
}

/// Write `values` into `stage`'s playing model (the others keep what they
/// had, as the plug-in's do) and its output gain.
pub fn sync(stage: &mut Stage, values: &Values) {
    let v = &values.0;
    stage.model = values.model();
    match stage.model {
        1 => stage.pultec.set_settings(HardwareEqSettings::Pultec(pultec(v))),
        2 => stage.neve.set_settings(neve(v)),
        3 => stage.api.set_settings(HardwareEqSettings::Api(api(v))),
        4 | 5 => stage.ssl.set_settings(HardwareEqSettings::Ssl(ssl(v, stage.model == 4))),
        _ => parametric(&mut stage.parametric, v),
    }
    stage.output_gain = dsp_core::audio::db::db_to_linear(v[OUTPUT]);
}

/// The parametric engine's half of the shell's `sync_params`.
fn parametric(eq: &mut CanonicalEq, v: &[f64; PARAMETER_COUNT]) {
    let band = |b: usize, field: usize| v[STAGE_PARAMETERS + b * BAND_PARAMETERS + field];
    // Delta (the EQ's output less its input) wins over a band's focus.
    let focused = (0..BANDS).find(|b| on(band(*b, 6)));
    eq.set_listen(if on(v[DELTA]) { Some((0, 2)) } else { focused.map(|b| (b, 1)) });
    for b in 0..BANDS {
        eq.set_canonical_band(
            b,
            CanonicalBandConfig {
                // The plug-in has no "used": a band it carries exists, and
                // `on` says whether it sounds.
                used: true,
                enabled: on(band(b, 0)),
                shape: index(band(b, 1)) as u32,
                freq_hz: band(b, 2),
                gain_db: band(b, 3),
                // Pro-Q's convention: the parameter's Q 1 is Butterworth.
                q: band(b, 4) * core::f64::consts::FRAC_1_SQRT_2,
                slope: band(b, 5).max(0.0),
                placement: Placement::from_index(index(band(b, 13)) as u32),
                stream: 0,
            },
            CanonicalBandDynamics {
                range_db: band(b, 7),
                threshold_db: band(b, 8),
                attack_pct: band(b, 9),
                release_pct: band(b, 10),
                auto: on(band(b, 11)),
                spectral: on(band(b, 12)),
                spectral_density: band(b, 14),
                spectral_tilt: on(band(b, 15)),
                side_filtered: on(band(b, 16)),
                side_lo_hz: band(b, 17),
                side_hi_hz: band(b, 18),
                relative: on(band(b, 19)),
                external_key: on(band(b, 20)),
            },
        );
    }
    eq.set_gain_scale(v[GAIN_SCALE] / 100.0);
    eq.set_auto_gain(on(v[AUTO_GAIN]));
    eq.set_character(index(v[CHARACTER]) as u32);
    eq.set_output_pan(v[OUTPUT_PAN], on(v[OUTPUT_PAN_MID_SIDE]));
}

fn neve(v: &[f64; PARAMETER_COUNT]) -> Neve1073Settings {
    let v = &v[NEVE..NEVE + 10];
    Neve1073Settings {
        eq_in: on(v[0]),
        phase_invert: on(v[1]),
        trim_db: v[2],
        drive_percent: v[3],
        hpf: match index(v[4]) {
            1 => Neve1073Hpf::Hz50,
            2 => Neve1073Hpf::Hz80,
            3 => Neve1073Hpf::Hz160,
            4 => Neve1073Hpf::Hz300,
            _ => Neve1073Hpf::Off,
        },
        low_freq: match index(v[5]) {
            1 => Neve1073LowFreq::Hz35,
            2 => Neve1073LowFreq::Hz60,
            3 => Neve1073LowFreq::Hz110,
            4 => Neve1073LowFreq::Hz220,
            _ => Neve1073LowFreq::Off,
        },
        low_gain_db: v[6],
        mid_freq: match index(v[7]) {
            1 => Neve1073MidFreq::Hz360,
            2 => Neve1073MidFreq::Hz700,
            3 => Neve1073MidFreq::Hz1600,
            4 => Neve1073MidFreq::Hz3200,
            5 => Neve1073MidFreq::Hz4800,
            6 => Neve1073MidFreq::Hz7200,
            _ => Neve1073MidFreq::Off,
        },
        mid_gain_db: v[8],
        high_gain_db: v[9],
    }
}

fn pultec(v: &[f64; PARAMETER_COUNT]) -> PultecEqp1aSettings {
    let v = &v[PULTEC..PULTEC + 11];
    PultecEqp1aSettings {
        eq_in: on(v[0]),
        low_freq_hz: steps::step(steps::PULTEC_LOW_HZ, index(v[1]), 60.0),
        low_boost_db: v[2],
        low_atten_db: v[3],
        high_boost_freq_hz: steps::step(steps::PULTEC_HIGH_BOOST_HZ, index(v[4]), 5_000.0),
        high_boost_db: v[5],
        high_bandwidth: v[6],
        high_atten_freq_hz: steps::step(steps::PULTEC_HIGH_ATTEN_HZ, index(v[7]), 10_000.0),
        high_atten_db: v[8],
        drive_percent: v[9],
        trim_db: v[10],
    }
}

fn api(v: &[f64; PARAMETER_COUNT]) -> Api550aSettings {
    let v = &v[API..API + 9];
    Api550aSettings {
        eq_in: on(v[0]),
        low_freq_hz: steps::step(steps::API_LOW_HZ, index(v[1]), 100.0),
        low_gain_db: v[2],
        mid_freq_hz: steps::step(steps::API_MID_HZ, index(v[3]), 1_500.0),
        mid_gain_db: v[4],
        high_freq_hz: steps::step(steps::API_HIGH_HZ, index(v[5]), 10_000.0),
        high_gain_db: v[6],
        drive_percent: v[7],
        trim_db: v[8],
    }
}

fn ssl(v: &[f64; PARAMETER_COUNT], e_series: bool) -> SslChannelSettings {
    let v = &v[SSL..SSL + 13];
    SslChannelSettings {
        eq_in: on(v[0]),
        e_series,
        hpf_hz: v[1],
        lpf_hz: v[2],
        lf_freq_hz: v[3],
        lf_gain_db: v[4],
        lmf_freq_hz: v[5],
        lmf_gain_db: v[6],
        hmf_freq_hz: v[7],
        hmf_gain_db: v[8],
        hf_freq_hz: v[9],
        hf_gain_db: v[10],
        drive_percent: v[11],
        trim_db: v[12],
    }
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
    /// The spectral engine's latency, for both sides to say a value's.
    #[control]
    control_spectral: u32,
    spectral: u32,
    stage: Box<Stage>,
    /// Its latency: the values playing's.
    declared: u32,
    /// The values last taken, those playing (held back while a graph
    /// hasn't compensated their latency), and the latency compensated
    /// (`None` run by hand: a change is heard at once).
    taken: Values,
    playing: Values,
    granted: Option<u32>,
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
        Eq::assemble(values, values, stage, spectral_latency(rate, max_frames), max_frames)
    }

    /// An EQ playing `stage` as it's set up: how eq-dsp's reference renders
    /// run through the engine. Its controller holds the defaults; the first
    /// value set through it writes them all into the stage.
    #[must_use]
    pub fn with_stage(stage: Stage, max_frames: u32) -> (EqController, EqProcessor) {
        let spectral = stage.parametric.spectral_latency();
        Eq::assemble(Values::default(), Values::default(), stage, spectral, max_frames)
    }

    fn assemble(values: Values, playing: Values, stage: Stage, spectral: u32, max_frames: u32) -> (EqController, EqProcessor) {
        let frames = max_frames as usize;
        let declared = stage.latency();
        // The stage is set already: nothing is published until a value is set.
        Eq::pair(
            (values, eq::parameters()),
            spectral,
            spectral,
            Box::new(stage),
            declared,
            playing,
            playing,
            None,
            vec![0.0; frames],
            vec![0.0; frames],
        )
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

    /// The latency the values as last set ask for: the spectral engine's
    /// when it's in the path.
    #[must_use]
    pub fn latency(&self) -> u32 {
        latency_of(&self.held.lock().0, *self.control_spectral.lock())
    }

    /// The most latency it can have: the spectral engine's.
    #[must_use]
    pub fn most_latency(&self) -> u32 {
        *self.control_spectral.lock()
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

    /// The graph compensates `frames` from this block: values whose
    /// latency that is play from now.
    fn compensate(&mut self, frames: u32) {
        self.granted = Some(frames);
        self.follow();
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        if self.values.updated() {
            self.taken = *self.values.read();
        }
        self.follow();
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

impl EqProcessor {
    /// Play the values last taken; in a graph, what decides the latency
    /// waits (as it plays now) until the graph compensates theirs.
    fn follow(&mut self) {
        let next = match self.granted {
            Some(frames) if latency_of(&self.taken, self.spectral) != frames => held_back(&self.taken, &self.playing),
            Some(_) | None => self.taken,
        };
        if next != self.playing {
            sync(&mut self.stage, &next);
            self.playing = next;
            self.declared = self.stage.latency();
        }
    }
}
