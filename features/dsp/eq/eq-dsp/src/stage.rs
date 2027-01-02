//! One stage of the FTS EQ, played from the `eq` contract's values: the
//! contract's list (`eq::parameters()`) as one value ([`Values`]), the
//! processors a stage holds ([`Stage`]) and the one mapping from the
//! first to the second ([`sync`], the plug-in shell's `EqStage::sync` at
//! `6985ad98f`). `eq-engine`'s processor and a Signal chain's `eq` block
//! both play a stage through it, so a parameter means one thing on both.
//! Moved from `eq-engine` as it was: no arithmetic changed.

use dsp_core::Glide;
use eq::{BAND_PARAMETERS, BANDS, BYPASS_START, PARAMETER_COUNT, STAGE_PARAMETERS, hardware as steps, id};

use crate::Placement;
use crate::analyzer::{AnalyzerSettings, Resolution, Speed};
use crate::hardware::hardware_eq::{Api550aSettings, HardwareEqModel, HardwareEqSettings, PultecEqp1aSettings, SslChannelSettings};
use crate::hardware::neve_1073::{Neve1073Hpf, Neve1073LowFreq, Neve1073MidFreq, Neve1073Model, Neve1073Settings};
use crate::host::{CanonicalBandConfig, CanonicalBandDynamics, CanonicalEq};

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

    /// Whether band `band` sounds: in use and not bypassed.
    #[must_use]
    pub fn sounds(&self, band: usize) -> bool {
        on(self.0[STAGE_PARAMETERS + band * BAND_PARAMETERS]) && !on(self.0[BYPASS_START + band])
    }

    /// `settings` with the resolution, speed, tilt and freeze these hold.
    #[must_use]
    pub fn analyzer(&self, settings: AnalyzerSettings) -> AnalyzerSettings {
        let v = &self.0[ANALYZER..ANALYZER + 4];
        AnalyzerSettings {
            resolution: match index(v[0]) {
                0 => Resolution::Low,
                2 => Resolution::High,
                3 => Resolution::Maximum,
                _ => Resolution::Medium,
            },
            speed: match index(v[1]) {
                0 => Speed::Slow,
                2 => Speed::Fast,
                3 => Speed::VeryFast,
                _ => Speed::Medium,
            },
            tilt_db_per_oct: v[2] as f32,
            freeze: on(v[3]),
            ..settings
        }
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
const AUTO_RANGE: usize = STAGE_PARAMETERS + BANDS * BAND_PARAMETERS;
const PHASE_MODE: usize = AUTO_RANGE + 1;
const LINEAR_PHASE_RES: usize = AUTO_RANGE + 2;
const PROPORTIONAL_Q: usize = AUTO_RANGE + 3;
const PHASE_INVERT: usize = AUTO_RANGE + 4;
const ANALYZER: usize = BYPASS_START + BANDS;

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
        (AUTO_RANGE, id::AUTO_RANGE),
        (PHASE_MODE, id::PHASE_MODE),
        (LINEAR_PHASE_RES, id::LINEAR_PHASE_RES),
        (PROPORTIONAL_Q, id::PROPORTIONAL_Q),
        (PHASE_INVERT, id::PHASE_INVERT),
        (BYPASS_START, "bypass_1"),
        (ANALYZER, id::ANALYZER_RESOLUTION),
        (ANALYZER + 1, id::ANALYZER_SPEED),
        (ANALYZER + 2, id::ANALYZER_TILT),
        (ANALYZER + 3, id::ANALYZER_FREEZE),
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
    batch: crate::runtime::section::SectionBatch,
    pub neve: Neve1073Model,
    pub pultec: HardwareEqModel,
    pub api: HardwareEqModel,
    pub ssl: HardwareEqModel,
    /// An index into `eq::MODELS`.
    pub model: usize,
    /// Linear. Turned while it plays, it glides there.
    pub output_gain: f64,
    level: Glide,
    hz: f64,
}

impl Stage {
    /// A stage at `rate` (Hz) for blocks of up to `max_frames`, every
    /// processor at its own defaults and the parametric engine playing, flat.
    #[must_use]
    pub fn new(rate: impl Into<u32>, max_frames: u32) -> Stage {
        Stage::at(f64::from(rate.into()), max_frames)
    }

    /// [`Stage::new`] at a rate in Hz as a float, for a caller that holds
    /// one.
    #[must_use]
    pub fn at(hz: f64, max_frames: u32) -> Stage {
        let mut parametric = Box::new(CanonicalEq::new(hz));
        parametric.prepare(hz, max_frames.max(1));
        Stage {
            batch: Default::default(),
            parametric,
            neve: Neve1073Model::new(hz, Neve1073Settings::default()),
            pultec: HardwareEqModel::new(hz, HardwareEqSettings::Pultec(PultecEqp1aSettings::default())),
            api: HardwareEqModel::new(hz, HardwareEqSettings::Api(Api550aSettings::default())),
            ssl: HardwareEqModel::new(hz, HardwareEqSettings::Ssl(SslChannelSettings::e_series())),
            model: 0,
            output_gain: 1.0,
            level: Glide::new(hz),
            hz,
        }
    }

    /// The frames it delays by now: the parametric engine's (a spectral
    /// band's STFT); a hardware model has none.
    #[must_use]
    pub fn latency(&self) -> u32 {
        if self.model == 0 { self.parametric.latency() } else { 0 }
    }

    /// Clear every processor's state (filters, ramps, detectors), keeping
    /// its settings.
    pub fn reset(&mut self) {
        self.parametric.reset_insert();
        self.neve.reset();
        self.pultec.reset();
        self.api.reset();
        self.ssl.reset();
        self.level = Glide::new(self.hz);
    }

    /// One block, in place. Allocation-free.
    pub fn process(&mut self, left: &mut [f64], right: &mut [f64]) {
        self.process_keyed(left, right, None);
    }

    /// Process a routed stereo key without adding it to the audible mix.
    pub fn process_keyed(&mut self, left: &mut [f64], right: &mut [f64], key: Option<(&[f64], &[f64])>) {
        match self.model {
            1 => self.pultec.process(left, right),
            2 => self.neve.process(left, right),
            3 => self.api.process(left, right),
            4 | 5 => self.ssl.process(left, right),
            _ => self.parametric.process_keyed(left, right, key),
        }
        self.apply_level(left, right);
    }

    fn apply_level(&mut self, left: &mut [f64], right: &mut [f64]) {
        // At 0 dB a multiply by exactly 1.0: the EQ is untouched.
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let gain = self.level.next(self.output_gain);
            *l *= gain;
            *r *= gain;
        }
    }
}

/// A fully prepared parametric EQ and a stereo span between edits.
pub struct EqLane<'a> {
    pub stage: &'a mut Stage,
    pub left: &'a mut [f64],
    pub right: &'a mut [f64],
}

impl Stage {
    /// A conservative fast path. Any other model, transitioning band
    /// or dynamic path keeps the ordinary processor.
    pub fn can_group(&self, frames: usize) -> bool {
        self.model == 0 && self.parametric.can_group(frames)
    }

    /// Refuse every lane before any samples or histories change.
    #[must_use]
    pub fn process_group(lanes: &mut [EqLane<'_>]) -> bool {
        let Some(first) = lanes.first() else { return false };
        let frames = first.left.len();
        if !(2..=16).contains(&lanes.len())
            || frames == 0
            || lanes
                .iter()
                .any(|x| x.left.len() != frames || x.right.len() != frames || !x.stage.can_group(frames))
        {
            return false;
        }
        CanonicalEq::process_group(first.stage.batch, lanes);
        for lane in lanes {
            lane.stage.apply_level(lane.left, lane.right);
        }
        true
    }
}

/// The stage `values` select, at `rate` for blocks of `max_frames`: how the
/// processor starts, and how a test makes the same one to call directly.
#[must_use]
pub fn stage(values: &Values, rate: impl Into<u32>, max_frames: u32) -> Stage {
    let mut stage = Stage::new(rate, max_frames);
    sync(&mut stage, values);
    stage.parametric.reset_insert();
    stage.parametric.prepare_linear_filters();
    stage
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
        _ => parametric(&mut stage.parametric, values),
    }
    stage.output_gain = output_gain(v[OUTPUT]);
}

/// The engine's Q for a band's Q parameter: Pro-Q's convention, the
/// parameter's Q 1 is Butterworth.
#[must_use]
pub fn band_q(q: f64) -> f64 {
    q * core::f64::consts::FRAC_1_SQRT_2
}

/// The engine's gain scale (1 leaves the curve as written) for the Scale
/// parameter (a percentage).
#[must_use]
pub fn gain_scale(percent: f64) -> f64 {
    percent / 100.0
}

/// The linear output gain for the Output parameter (dB).
#[must_use]
pub fn output_gain(db: f64) -> f64 {
    dsp_core::audio::db::db_to_linear(db)
}

/// The bands' summed response, dB, at each of `hz`: every band that's on,
/// as the parametric engine designs it at `rate`. `value` is a parameter's
/// plain value by its id, or the fallback it's given. Output gain, auto gain
/// and what a dynamic band does with the level aren't in it.
pub fn bands_db(value: &dyn Fn(&str, f64) -> f64, rate: f64, hz: &[f64]) -> Vec<f64> {
    let bands = (0..BANDS)
        .filter_map(|band| {
            let of = |id: &str, fallback: f64| value(&eq::band_id(id, band), fallback);
            let (is_on, shape, freq, _) = eq::band_default(band);
            if of(id::BAND_ON, f64::from(u8::from(is_on))) < 0.5 || of(id::BAND_BYPASS, 0.0) > 0.5 {
                return None;
            }
            Some(CanonicalBandConfig {
                used: true,
                enabled: true,
                freq_hz: of(id::BAND_FREQ, freq).min(rate * 0.49),
                gain_db: of(id::BAND_GAIN, 0.0),
                q: band_q(of(id::BAND_Q, 1.0)),
                shape: of(id::BAND_SHAPE, shape as f64).round() as u32,
                slope: of(id::BAND_SLOPE, 2.0),
                placement: Placement::from_index(of(id::BAND_PLACEMENT, 0.).round() as u32),
                stream: 0,
            })
        })
        .collect::<Vec<_>>();
    let mode = crate::PhaseMode::from_params(
        value(id::PHASE_MODE, 0.).round() as usize,
        value(id::LINEAR_PHASE_RES, 1.).round() as usize,
    );
    let interaction = crate::ProportionalQ::from_index(value(id::PROPORTIONAL_Q, 0.).round() as usize);
    crate::host::response_db(&bands, rate, mode, interaction, gain_scale(value(id::GAIN_SCALE, 100.)), hz)
}

/// What a stage set to `values` does at each of `hz`, dB, whichever model
/// plays: [`bands_db`], or the hardware's filters. Its output gain, a
/// model's drive and trim, and auto gain aren't in it.
#[must_use]
pub fn curve_db(values: &Values, rate: f64, hz: &[f64]) -> Vec<f64> {
    let hardware = |settings| HardwareEqModel::new(rate, settings).magnitude_response_db(hz);
    let v = &values.0;
    match values.model() {
        1 => hardware(HardwareEqSettings::Pultec(pultec(v))),
        2 => Neve1073Model::new(rate, neve(v)).magnitude_response_db(hz),
        3 => hardware(HardwareEqSettings::Api(api(v))),
        model @ (4 | 5) => hardware(HardwareEqSettings::Ssl(ssl(v, model == 4))),
        _ => bands_db(
            &|id, fallback| {
                // `gain_3`, or a global's own name.
                let (name, band) = id.rsplit_once('_').map_or((id, None), |(name, n)| (name, n.parse::<usize>().ok()));
                match (name, band) {
                    (id::BAND_ON, Some(band)) => f64::from(u8::from(values.sounds(band - 1))),
                    (id::BAND_BYPASS, Some(_)) => 0.0,
                    (_, Some(band)) => eq::BAND_IDS
                        .iter()
                        .position(|known| *known == name)
                        .map_or(fallback, |field| v[STAGE_PARAMETERS + (band - 1) * BAND_PARAMETERS + field]),
                    (_, None) => match id {
                        id::GAIN_SCALE => v[GAIN_SCALE],
                        id::PHASE_MODE => v[PHASE_MODE],
                        id::LINEAR_PHASE_RES => v[LINEAR_PHASE_RES],
                        id::PROPORTIONAL_Q => v[PROPORTIONAL_Q],
                        _ => fallback,
                    },
                }
            },
            rate,
            hz,
        ),
    }
}

/// The parametric engine's half of the shell's `sync_params`.
fn parametric(eq: &mut CanonicalEq, values: &Values) {
    let v = &values.0;
    let band = |b: usize, field: usize| v[STAGE_PARAMETERS + b * BAND_PARAMETERS + field];
    // Delta (the EQ's output less its input) wins over a band's focus.
    let focused = (0..BANDS).find(|b| on(band(*b, 6)));
    eq.set_listen(if on(v[DELTA]) { Some((0, 2)) } else { focused.map(|b| (b, 1)) });
    for b in 0..BANDS {
        eq.set_canonical_band(
            b,
            CanonicalBandConfig {
                // Every band exists; one not in use is only off, as a
                // bypassed one is.
                used: true,
                enabled: values.sounds(b),
                shape: index(band(b, 1)) as u32,
                freq_hz: band(b, 2),
                gain_db: band(b, 3),
                q: band_q(band(b, 4)),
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
    eq.set_gain_scale(gain_scale(v[GAIN_SCALE]));
    eq.set_auto_gain(on(v[AUTO_GAIN]));
    eq.set_character(index(v[CHARACTER]) as u32);
    eq.set_output_pan(v[OUTPUT_PAN], on(v[OUTPUT_PAN_MID_SIDE]));
    eq.set_phase_mode(crate::PhaseMode::from_params(index(v[PHASE_MODE]), index(v[LINEAR_PHASE_RES])));
    eq.set_proportional_q(crate::ProportionalQ::from_index(index(v[PROPORTIONAL_Q])));
    eq.set_phase_invert(on(v[PHASE_INVERT]));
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
