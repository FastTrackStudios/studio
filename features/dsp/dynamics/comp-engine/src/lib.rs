//! The compressor on the engine: `dynamics-dsp`'s unified [`CompChain`]
//! (`Model::ProC` with all 12 styles, 4 modes, oversampling, M/S, sidechain EQ,
//! ducking, and lookahead; or the measured `Model::La2aGray` on the LA-2A
//! profile) as a [`processor::Processor`].
//!
//! Ports:
//! - `in`: stereo main audio input
//! - `key`: optional stereo external sidechain audio input
//! - `timeline`: optional transport timeline for musical-note-synced attack,
//!   release, and hold
//! - `out`: stereo audio output
//!
//! Latency: lookahead (0–20 ms) plus oversampling linear-phase filter latency
//! (`0 / 11 / 17 / 20` base-rate samples for `Off / 2x / 4x / 8x`).
//!
//! Zero allocations occur in `process()` or on parameter/profile/oversampling
//! changes: all lookahead, oversampling, and scratch buffers are pre-allocated
//! when the stage is constructed.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

mod bands;
mod beats;
mod levels;
mod live;
use audio::Audio;
pub use bands::multiband_config;
use comp::{CompressionStyle, PARAMETER_COUNT, SC_EQ_BANDS, id};
use dsp_core::audio::AudioConfig;
use dsp_core::time::{MusicalTime, SyncedTime, TimeMode};
use dynamics_dsp::comp::multiband::MultiBandCompressor;
use dynamics_dsp::comp::{
    CharacterMode, CompChain, CompressorConfig, DynamicsMode, La2aControls, MeterSnapshot, Model, OversampleFactor, Parallel, ProCControls,
    ProcessSpec, SidechainBand, SidechainSource, StereoLinkMode,
};
use dynamics_dsp::history::{self, History, Pace};
use dynamics_dsp::trace;
pub use live::{Reader, Readings, SPECTRUM_BINS};
use multiband_dsp::LINEAR_DELAY;
use parameters::{Automated, Normalized, Parameter, ParameterId};
use processor::{Inputs, Outputs, Port, Processor};
use time::{Block, SampleRate};
use transport::{Follow, Run, Timeline};

/// Points in the rolling history ([`dynamics_dsp::history`]).
pub const METER_HISTORY_LEN: usize = history::POINTS;

/// Lock-free, wait-free metering bridge published on every audio block.
pub struct CompMeters {
    // The strip can read just the meter, without subscribing to spectra.
    meter_watch: dsp_core::audio::watched::Watched,
    watch_frames: u32,
    bands: bands::Display,
    /// What's measured only while a panel reads it.
    live: live::Live,
    input_l: AtomicU32,
    input_r: AtomicU32,
    output_l: AtomicU32,
    output_r: AtomicU32,
    gr_l: AtomicU32,
    gr_r: AtomicU32,
    history: History,
    /// The same, finer and longer, with the beats.
    trace: trace::Trace,
}

/// The larger of two sides' gain reductions, with its sign.
fn larger([left, right]: [f64; 2]) -> f32 {
    if left.abs() >= right.abs() { left as f32 } else { right as f32 }
}

impl Default for CompMeters {
    fn default() -> Self {
        Self::new()
    }
}

impl CompMeters {
    #[must_use]
    pub fn new() -> Self {
        Self::at(48_000.0)
    }

    /// Of a compressor playing at `rate`.
    #[must_use]
    pub fn at(rate: f64) -> Self {
        let floor = (-120.0_f32).to_bits();
        let zero = 0.0_f32.to_bits();
        Self {
            meter_watch: Default::default(),
            watch_frames: (0.7 * rate) as u32,
            bands: bands::Display::default(),
            live: live::Live::new(rate),
            input_l: AtomicU32::new(floor),
            input_r: AtomicU32::new(floor),
            output_l: AtomicU32::new(floor),
            output_r: AtomicU32::new(floor),
            gr_l: AtomicU32::new(zero),
            gr_r: AtomicU32::new(zero),
            history: History::default(),
            trace: trace::Trace::default(),
        }
    }

    /// Publish one block's metering snapshot, which began `begun` points of
    /// the history and as many of the trace as `fine` says, `beat` in it,
    /// from the audio thread (wait-free).
    fn publish(&self, snap: MeterSnapshot, begun: usize, (fine, beat): (usize, u8)) {
        let in_l = snap.input_db[0] as f32;
        let in_r = snap.input_db[1] as f32;
        let out_l = snap.output_db[0] as f32;
        let out_r = snap.output_db[1] as f32;
        let gr_l = snap.reduction_db[0] as f32;
        let gr_r = snap.reduction_db[1] as f32;

        self.input_l.store(in_l.to_bits(), Ordering::Relaxed);
        self.input_r.store(in_r.to_bits(), Ordering::Relaxed);
        self.output_l.store(out_l.to_bits(), Ordering::Relaxed);
        self.output_r.store(out_r.to_bits(), Ordering::Relaxed);
        self.gr_l.store(gr_l.to_bits(), Ordering::Relaxed);
        self.gr_r.store(gr_r.to_bits(), Ordering::Relaxed);

        let point = history::Point {
            input_db: in_l.max(in_r),
            output_db: out_l.max(out_r),
            reduction_db: if gr_l.abs() >= gr_r.abs() { gr_l } else { gr_r },
        };
        self.history.play(begun, point);
        self.trace.play(fine, point, beat);
    }

    /// Copy the trace on the control side, preserving the sign of the largest gain change.
    #[must_use]
    pub fn readings(&self) -> comp::MeterReadings {
        let snap = self.snapshot();
        comp::MeterReadings {
            band_gr_db: self.bands.reductions(),
            spectrum_db: self.bands.spectrum(),
            input_peak_db: snap.input_db.map(|v| v as f32),
            output_peak_db: snap.output_db.map(|v| v as f32),
            gr_db: larger(snap.reduction_db),
            history: self
                .history
                .read()
                .into_iter()
                .map(|p| comp::TracePoint {
                    input_db: p.input_db,
                    output_db: p.output_db,
                    gr_db: p.reduction_db,
                })
                .collect(),
        }
    }

    /// Read the most recent instantaneous meter snapshot.
    #[must_use]
    pub fn snapshot(&self) -> MeterSnapshot {
        self.meter_watch.look(self.watch_frames);
        MeterSnapshot {
            input_db: [
                f64::from(f32::from_bits(self.input_l.load(Ordering::Relaxed))),
                f64::from(f32::from_bits(self.input_r.load(Ordering::Relaxed))),
            ],
            output_db: [
                f64::from(f32::from_bits(self.output_l.load(Ordering::Relaxed))),
                f64::from(f32::from_bits(self.output_r.load(Ordering::Relaxed))),
            ],
            reduction_db: [
                f64::from(f32::from_bits(self.gr_l.load(Ordering::Relaxed))),
                f64::from(f32::from_bits(self.gr_r.load(Ordering::Relaxed))),
            ],
        }
    }
}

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

    /// The wet share, 0 to 2: the mix, and what goes past 100 %.
    #[must_use]
    pub fn mix(&self) -> f64 {
        self.0[MIX] * (1.0 + self.0[MIX_OVER])
    }

    /// Where the wet signal sits, and the dry one beside it.
    #[must_use]
    pub fn parallel(&self) -> Parallel {
        let v = &self.0;
        let dry_gain = if v[DRY_GAIN] <= comp::DRY_OFF_DB {
            0.0
        } else {
            10_f64.powf(v[DRY_GAIN] / 20.0)
        };
        Parallel {
            wet_pan: v[WET_PAN],
            dry_gain,
            dry_pan: v[DRY_PAN],
            mid_side: v[PAN_MODE] >= 0.5,
        }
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
const MODE: usize = 60;
const AUTO_RELEASE: usize = 61;
const LINK_MODE: usize = 62;
const MS_MODE: usize = 63;
const SC_SOURCE: usize = 64;
const SC_AUDITION: usize = 65;
const OVERSAMPLING: usize = 66;
const DUCKING: usize = 67;
const HOLD_SYNC: usize = 68;
const HOLD_NOTE: usize = 69;
const AUTO_THRESHOLD: usize = comp::EXTRAS_START;
const SC_LEVEL: usize = AUTO_THRESHOLD + 1;
const CHARACTER_PLACE: usize = AUTO_THRESHOLD + 2;
const WET_PAN: usize = AUTO_THRESHOLD + 3;
const DRY_GAIN: usize = AUTO_THRESHOLD + 4;
const DRY_PAN: usize = AUTO_THRESHOLD + 5;
const PAN_MODE: usize = AUTO_THRESHOLD + 6;
const INPUT_PAN: usize = AUTO_THRESHOLD + 7;
const OUTPUT_LEVEL: usize = AUTO_THRESHOLD + 8;
const OUTPUT_PAN: usize = AUTO_THRESHOLD + 9;
const MIX_OVER: usize = AUTO_THRESHOLD + 10;
/// On and slope, for each side-chain band.
const SIDECHAIN_EXTRAS: usize = comp::EXTRAS_START + comp::EXTRAS;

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
        (MODE, id::MODE),
        (AUTO_RELEASE, id::AUTO_RELEASE),
        (LINK_MODE, id::LINK_MODE),
        (MS_MODE, id::MS_MODE),
        (SC_SOURCE, id::SC_SOURCE),
        (SC_AUDITION, id::SC_AUDITION),
        (OVERSAMPLING, id::OVERSAMPLING),
        (DUCKING, id::DUCKING),
        (HOLD_SYNC, id::HOLD_SYNC),
        (HOLD_NOTE, id::HOLD_NOTE),
    ]
    .into_iter()
    .map(|(at, id)| (at, id.to_owned()))
    .collect();
    for band in 0..SC_EQ_BANDS {
        for (n, id) in [id::SC_SHAPE, id::SC_FREQ, id::SC_GAIN, id::SC_Q].into_iter().enumerate() {
            places.push((SIDECHAIN_EQ + 4 * band + n, comp::band_id(id, band)));
        }
    }
    for (i, p) in comp::parameters().into_iter().enumerate().skip(comp::WIDEBAND) {
        if let ParameterId::Name(name) = p.id {
            places.push((i, name));
        }
    }
    places
}

/// The frames a lookahead of `ms` is at `rate`: what the chain rounds it to.
#[must_use]
pub fn lookahead_frames(ms: f64, rate: f64) -> u32 {
    u32::try_from(dsp_core::num::f64_to_index(
        (ms.clamp(0.0, comp::MAX_LOOKAHEAD_MS) / 1000.0 * rate).round(),
    ))
    .unwrap_or(u32::MAX)
}

/// Oversampling factor requested by `values` (off when running the measured LA-2A model).
#[must_use]
pub fn oversampling_of(values: &Values) -> OversampleFactor {
    if values.is_la2a() {
        OversampleFactor::Off
    } else {
        OversampleFactor::from_id(values.0[OVERSAMPLING].round() as i32)
    }
}

/// Exact total latency in frames requested by `values` at `rate`
/// (lookahead + linear-phase oversampling filter group delay).
#[must_use]
pub fn latency_of(values: &Values, rate: f64) -> u32 {
    if values.0[comp::WIDEBAND] >= 0.5 {
        return lookahead_frames(values.0[LOOKAHEAD], rate)
            + if values.0[comp::WIDEBAND + 1] >= 1.5 {
                LINEAR_DELAY as u32
            } else {
                0
            };
    }
    let la = lookahead_frames(values.0[LOOKAHEAD], rate);
    let os = u32::try_from(oversampling_of(values).latency_samples()).unwrap_or(0);
    la.saturating_add(os)
}

/// Build a [`CompressorConfig`] (`Model::ProC`) from [`Values`] and an optional transport tempo (BPM).
#[must_use]
pub fn pro_c_config(values: &Values, tempo: Option<f64>, lookahead_ms: f64, oversampling: OversampleFactor) -> CompressorConfig {
    let v = &values.0;
    let ratio = if comp::is_infinite_ratio(v[RATIO]) {
        f64::INFINITY
    } else {
        v[RATIO]
    };
    // Note durations can exceed the free-running knobs, especially at slow tempos.
    let attack_ms = synced(v[ATTACK_SYNC], v[ATTACK], v[ATTACK_NOTE]).resolve_ms_clamped(tempo, comp::MIN_ATTACK_MS, 60_000.0);
    let release_ms = synced(v[RELEASE_SYNC], v[RELEASE], v[RELEASE_NOTE]).resolve_ms_clamped(tempo, comp::MIN_RELEASE_MS, 60_000.0);
    let hold_ms = synced(v[HOLD_SYNC], v[HOLD], v[HOLD_NOTE]).resolve_ms_clamped(tempo, 0.0, 60_000.0);

    let sc_eq = core::array::from_fn(|band| {
        let at = SIDECHAIN_EQ + 4 * band;
        SidechainBand {
            shape: v[at].round().max(0.0) as u32,
            freq_hz: v[at + 1],
            gain_db: v[at + 2],
            q: v[at + 3],
            on: v[SIDECHAIN_EXTRAS + 2 * band] >= 0.5,
            slope: v[SIDECHAIN_EXTRAS + 2 * band + 1].round().max(0.0) as u32,
        }
    });

    let ducking = v[DUCKING] >= 0.5;
    let sc_source = if ducking {
        SidechainSource::External
    } else {
        SidechainSource::from_id(v[SC_SOURCE].round() as i32)
    };

    let controls = ProCControls {
        style: CompressionStyle::from_id(v[STYLE].round() as i32),
        mode: DynamicsMode::from_id(v[MODE].round() as i32),
        threshold_db: v[THRESHOLD],
        ratio,
        knee_db: v[KNEE],
        range_db: v[RANGE],
        attack_ms,
        release_ms,
        hold_ms,
        auto_release: v[AUTO_RELEASE] >= 0.5,
        inertia: v[INERTIA],
        inertia_decay: v[INERTIA_DECAY],
        input_gain_db: v[INPUT],
        output_gain_db: v[MAKEUP],
        auto_makeup: v[AUTO_MAKEUP] >= 0.5,
        rms_mix: v[RMS_MIX],
        feedback: v[FEEDBACK],
        drive: v[DRIVE],
        character_mode: CharacterMode::from_id(v[CHARACTER].round() as i32),
        ceiling: v[CEILING],
        lookahead_ms: lookahead_ms.clamp(0.0, comp::MAX_LOOKAHEAD_MS),
        stereo_link_mode: StereoLinkMode::from_id(v[LINK_MODE].round() as i32),
        ms_mode: v[MS_MODE] >= 0.5,
        sc_source,
        sc_audition: v[SC_AUDITION] >= 0.5,
        sidechain_hp_hz: v[SIDECHAIN_HIGH_PASS],
        sidechain_lp_hz: v[SIDECHAIN_LOW_PASS],
        sc_eq,
        oversampling,
        ducking,
        aux_expander_threshold_db: v[EXPANDER_THRESHOLD],
        aux_expander_ratio: v[EXPANDER_RATIO],
        aux_upward_threshold_db: v[UPWARD_THRESHOLD],
        aux_upward_ratio: v[UPWARD_RATIO],
        auto_threshold: v[AUTO_THRESHOLD] >= 0.5,
        sc_level_db: v[SC_LEVEL],
        drive_first: v[CHARACTER_PLACE] >= 0.5,
    };

    let mut cfg = CompressorConfig::new(Model::ProC(controls));
    (cfg.mix, cfg.mix_over) = (v[MIX], v[MIX_OVER]);
    cfg.parallel = values.parallel();
    cfg.stereo_link = v[LINK];
    cfg
}

/// One compressor stage: the unified [`CompChain`] plus graph latency coordination.
pub struct Stage {
    pub chain: CompChain,
    bank: Box<MultiBandCompressor>,
    multi: bool,
    model: Option<CompressorConfig>,
    rate: f64,
    last_values: Values,
    last_tempo: Option<f64>,
    /// In a graph: total latency the graph compensates, in frames
    /// ([`Processor::compensate`]). Lookahead and oversampling move to match
    /// `granted` so the compressor and parallel paths stay sample-aligned.
    granted: Option<u32>,
    wanted_ms: f64,
    wanted_os: OversampleFactor,
    playing_os: OversampleFactor,
    synced: bool,
    /// What the block being played has metered so far, however many runs it
    /// is played in.
    heard: MeterSnapshot,
}

impl Stage {
    /// A stage playing `values` at `rate`, for blocks of up to `max_frames`:
    /// lookahead and oversampling buffers reserved up front, zero allocs afterward.
    #[must_use]
    pub fn new(values: &Values, rate: SampleRate, max_frames: u32) -> Stage {
        let mut chain = CompChain::new();
        chain.update(AudioConfig {
            sample_rate: f64::from(rate.hz()),
            max_buffer_size: max_frames.max(1) as usize,
        });
        let mut stage = Stage::with_chain(chain, rate);
        stage.sync(values);
        stage.chain.reset();
        stage.bank.reset();
        stage
    }

    /// A stage playing `chain` as it's set up (`chain.update` already called at `rate`).
    #[must_use]
    pub fn with_chain(mut chain: CompChain, rate: SampleRate) -> Stage {
        chain.reserve_lookahead(comp::MAX_LOOKAHEAD_MS);
        let hz = f64::from(rate.hz());
        let wanted_ms = chain.lookahead_samples as f64 * 1000.0 / hz;
        let playing_os = chain.controls().oversampling;
        Stage {
            bank: Box::new(MultiBandCompressor::new(hz)),
            multi: false,
            chain,
            model: None,
            rate: hz,
            last_values: Values::default(),
            last_tempo: None,
            granted: None,
            wanted_ms,
            wanted_os: playing_os,
            playing_os,
            synced: false,
            heard: MeterSnapshot::default(),
        }
    }

    /// Write `values` into the chain with no transport tempo. Allocation-free.
    pub fn sync(&mut self, values: &Values) {
        self.sync_at(values, None);
    }

    /// Write `values` into the chain, resolving synced attack/release/hold at `tempo` (BPM).
    /// Allocation-free.
    pub fn sync_at(&mut self, values: &Values, tempo: Option<f64>) {
        self.last_values = *values;
        self.last_tempo = tempo;
        self.synced = true;

        let v = &values.0;
        let wanted = v[comp::WIDEBAND] >= 0.5;
        if (wanted || self.multi) && self.granted.is_some_and(|g| g != latency_of(values, self.rate)) {
            return;
        }
        if self.multi != wanted {
            // The one that comes in last heard the program when it left.
            self.bank.come_back();
            self.chain.come_back();
        }
        self.multi = wanted;
        if wanted {
            self.bank.apply(multiband_config(values));
            return;
        }
        if values.is_la2a() {
            let mut controls = CompressorConfig::new(Model::La2aGray(La2aControls {
                peak_reduction: v[LA2A_PEAK_REDUCTION],
                gain: v[LA2A_GAIN],
            }));
            (controls.mix, controls.mix_over) = (v[MIX], v[MIX_OVER]);
            controls.parallel = values.parallel();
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

        self.wanted_ms = v[LOOKAHEAD].clamp(0.0, comp::MAX_LOOKAHEAD_MS);
        self.wanted_os = oversampling_of(values);
        let (eff_ms, eff_os) = self.resolve_latency_targets();
        self.playing_os = eff_os;

        let cfg = pro_c_config(values, tempo, eff_ms, eff_os);
        self.chain.apply_pro_c(cfg);
    }

    /// The graph compensates `frames` of total latency from now on.
    pub fn compensate(&mut self, frames: u32) {
        self.granted = Some(frames);
        if self.synced {
            let values = self.last_values;
            let tempo = self.last_tempo;
            self.sync_at(&values, tempo);
        } else {
            let (eff_ms, _) = self.resolve_latency_targets();
            self.chain.set_lookahead(eff_ms);
        }
    }

    /// Choose `(lookahead_ms, oversampling)` whose combined latency matches
    /// `self.granted` when inside a graph, or the requested values directly
    /// when run standalone.
    fn resolve_latency_targets(&self) -> (f64, OversampleFactor) {
        let Some(granted) = self.granted else {
            return (self.wanted_ms, self.wanted_os);
        };
        let wanted_os_lat = u32::try_from(self.wanted_os.latency_samples()).unwrap_or(0);
        if lookahead_frames(self.wanted_ms, self.rate).saturating_add(wanted_os_lat) == granted {
            return (self.wanted_ms, self.wanted_os);
        }
        let playing_os_lat = u32::try_from(self.playing_os.latency_samples()).unwrap_or(0);
        if granted >= playing_os_lat {
            let la_frames = granted - playing_os_lat;
            let la_ms = (f64::from(la_frames) * 1000.0 / self.rate).clamp(0.0, comp::MAX_LOOKAHEAD_MS);
            (la_ms, self.playing_os)
        } else {
            let la_ms = (f64::from(granted) * 1000.0 / self.rate).clamp(0.0, comp::MAX_LOOKAHEAD_MS);
            (la_ms, OversampleFactor::Off)
        }
    }

    /// Exact total latency in frames (lookahead + oversampling).
    #[must_use]
    pub fn latency(&self) -> u32 {
        if self.multi {
            return self.bank.latency() as u32;
        }
        u32::try_from(self.chain.latency_samples()).unwrap_or(u32::MAX)
    }
}

/// Resolve a free-or-synced time parameter.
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

/// The compressor processor + controller pair.
#[architect::processor(name = "comp")]
pub struct Comp {
    /// Its parameters: set on the control side, taken at a block's start.
    #[value]
    #[init(Values::default())]
    values: Values,
    /// What the control side has set, and the contract's parameters.
    #[control]
    held: (Values, Vec<Parameter>),
    /// The rate, to say latency in frames.
    #[control]
    rate: f64,
    /// Lock-free meter bridge readable on the control/UI side.
    #[control]
    control_meters: Arc<CompMeters>,
    meters: Arc<CompMeters>,
    stage: Box<Stage>,
    levels: levels::Levels,
    started: bool,
    landing: bool,
    pace: Pace,
    fine: Pace,
    measuring: Box<live::Measuring>,
    playing: Values,
    tempo: Option<f64>,
    follow: Follow,
    runs: Vec<Run>,
    left: Vec<f64>,
    right: Vec<f64>,
    key_left: Vec<f64>,
    key_right: Vec<f64>,
    /// What its envelopes hold.
    automated: Automated,
}

const PORTS: &[Port] = &[
    Port::input::<Audio>("in"),
    Port::input::<Audio>("key"),
    Port::input::<Timeline>("timeline"),
    Port::output::<Audio>("out"),
];

impl Comp {
    /// A compressor at `rate`, for blocks of up to `max_frames`, its
    /// parameters at their defaults.
    #[must_use]
    #[expect(
        clippy::new_ret_no_self,
        reason = "an architect processor is made as its controller and its processor"
    )]
    pub fn new(rate: SampleRate, max_frames: u32) -> (CompController, CompProcessor) {
        Comp::with_values(Values::default(), rate, max_frames)
    }

    /// A compressor with `values` set from the start.
    #[must_use]
    pub fn with_values(values: Values, rate: SampleRate, max_frames: u32) -> (CompController, CompProcessor) {
        let cap = max_frames.max(1) as usize;
        let stage = Stage::new(&values, rate, max_frames);
        let meters = Arc::new(CompMeters::at(f64::from(rate.hz())));
        Comp::pair(
            (values, comp::parameters()),
            f64::from(rate.hz()),
            Arc::clone(&meters),
            meters,
            Box::new(stage),
            levels::Levels::new(&values, f64::from(rate.hz())),
            false,
            false,
            Pace::new(f64::from(rate.hz())),
            trace::pace(f64::from(rate.hz())),
            Box::new(live::Measuring::new(f64::from(rate.hz()))),
            values,
            None,
            Follow::default(),
            Vec::with_capacity(16),
            vec![0.0; cap],
            vec![0.0; cap],
            vec![0.0; cap],
            vec![0.0; cap],
            Automated::new(comp::parameters()),
        )
    }

    /// A compressor playing `stage` as it's set up.
    #[must_use]
    pub fn with_stage(stage: Stage) -> (CompController, CompProcessor) {
        let rate = stage.rate;
        let cap = stage.chain.max_block_size().max(512);
        let meters = Arc::new(CompMeters::at(rate));
        Comp::pair(
            (Values::default(), comp::parameters()),
            rate,
            Arc::clone(&meters),
            meters,
            Box::new(stage),
            levels::Levels::new(&Values::default(), rate),
            true,
            false,
            Pace::new(rate),
            trace::pace(rate),
            Box::new(live::Measuring::new(rate)),
            Values::default(),
            None,
            Follow::default(),
            Vec::with_capacity(16),
            vec![0.0; cap],
            vec![0.0; cap],
            vec![0.0; cap],
            vec![0.0; cap],
            Automated::new(comp::parameters()),
        )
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

    /// Set parameter number `index` (its place in the contract's list).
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

    /// Set exactly `values` (number, normalized), every other parameter at its default.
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

    /// Lock-free metering snapshot and rolling history shared with the audio thread.
    #[must_use]
    pub fn meters(&self) -> Arc<CompMeters> {
        Arc::clone(&self.control_meters.lock())
    }

    /// Total latency requested by the current values (lookahead + oversampling), in frames.
    #[must_use]
    pub fn latency(&self) -> u32 {
        latency_of(&self.held.lock().0, *self.rate.lock())
    }

    /// Maximum possible latency (20 ms lookahead + 8x oversampling), in frames.
    #[must_use]
    pub fn most_latency(&self) -> u32 {
        lookahead_frames(comp::MAX_LOOKAHEAD_MS, *self.rate.lock()).saturating_add(LINEAR_DELAY as u32)
    }
}

impl Processor for CompProcessor {
    fn restart_dynamics(&mut self, rolling: bool) {
        self.started = false;
        self.landing = rolling;
    }

    fn skip_bypassed(&mut self, entering: bool) -> bool {
        if self.meters.meter_watch.is_watched()
            || self.meters.live.is_watched()
            || self.stage.multi
            || self.values.updated()
            || self.automated.holds()
        {
            return false;
        }
        if entering {
            self.stage.chain.reset();
            self.measuring.rest(&self.meters);
        }
        true
    }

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

    fn automation(&self, _: u32) -> processor::Automation {
        processor::Automation::BlockStart
    }

    fn automate(&mut self, _at: u64, index: u32, value: f64) {
        self.automated.hold(index, value);
    }

    fn release_automation(&mut self) {
        self.automated.release();
    }

    /// Process one audio block. Real-time safe (zero allocations, zero locks).
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let out = outputs.get_mut::<Audio>(0);
        if let Some(span) = self.prepare_span(block, inputs, out.as_ref().map(|a| a.frames()))
            && let Some(out) = out
        {
            self.render_span(span);
            self.finish_span(span, out);
        }
    }

    fn batch(&self) -> Option<processor::Batch> {
        (!self.stage.multi && self.stage.chain.can_group_clean()).then(|| processor::Batch::new::<Self>(Self::process_group))
    }

    fn batch_state(&mut self) -> Option<&mut dyn core::any::Any> {
        if self.stage.multi || !self.stage.chain.can_group_clean() {
            return None;
        }
        Some(self)
    }
}

#[derive(Clone, Copy)]
struct Span {
    frames: usize,
    has_key: bool,
    watched: bool,
    begun: usize,
}

impl CompProcessor {
    fn prepare_span(&mut self, block: &Block, inputs: &Inputs<'_>, out_frames: Option<usize>) -> Option<Span> {
        if self.values.updated() | self.automated.moved() {
            let set = *self.values.read();
            let mut values = set;
            // One that moves the latency waits for the graph: not from an envelope.
            let (latency, rate) = (latency_of(&set, self.stage.rate), self.stage.rate);
            self.automated
                .over(&mut values.0, |next| latency_of(&Values(*next), rate) == latency);
            self.playing = values;
            self.stage.sync_at(&values, self.tempo);
            self.levels.aim(&values);
        }

        let input = inputs.get::<Audio>(0)?;
        let frames = (block.frames as usize).min(out_frames?).min(input.frames()).min(self.left.len());
        if frames == 0 {
            return None;
        }

        let in_last = input.channels().saturating_sub(1);
        for (dst, ch) in [(&mut self.left, 0), (&mut self.right, 1)] {
            for (into, from) in dst[..frames].iter_mut().zip(input.channel(ch.min(in_last))) {
                *into = f64::from(*from);
            }
        }

        // Track transport tempo changes for synced attack, release, and hold.
        self.runs.clear();
        if let Some(timeline) = inputs.get::<Timeline>(2) {
            let runs = &mut self.runs;
            self.follow.block(timeline, frames as u32, |run| {
                if runs.len() < runs.capacity() {
                    runs.push(run);
                }
            });
        }

        // Controllers and the initial automation run can both arrive
        // after construction. There is no earlier sound to glide from.
        if !self.started {
            if let Some(run) = self.runs.first().filter(|run| run.offset == 0) {
                self.tempo = Some(run.bpm);
                self.stage.sync_at(&self.playing, self.tempo);
            }
            self.stage.chain.reset();
            self.stage.bank.reset();
            if std::mem::take(&mut self.landing) {
                self.stage.chain.land();
                self.stage.bank.land();
            }
            self.levels = levels::Levels::new(&self.playing, self.stage.rate);
            self.started = true;
        }

        let begun = self.pace.begun(frames);
        self.stage.heard = MeterSnapshot::default();
        let watched = self.meters.live.is_watched();
        self.stage.chain.listen_to_key(watched && !self.stage.multi);
        self.levels.enter(&mut self.left[..frames], &mut self.right[..frames]);
        if watched {
            self.measuring
                .enter(&self.meters, begun, &self.left[..frames], &self.right[..frames]);
        } else {
            self.measuring.rest(&self.meters);
        }

        let wants_external = self.stage.multi
            || self.playing.0[DUCKING] >= 0.5
            || SidechainSource::from_id(self.playing.0[SC_SOURCE].round() as i32) == SidechainSource::External;
        let has_key = if wants_external
            && let Some(key) = inputs.get::<Audio>(1)
            && key.channels() > 0
        {
            let key_last = key.channels().saturating_sub(1);
            let key_frames = key.frames().min(frames);
            for (dst, ch) in [(&mut self.key_left, 0), (&mut self.key_right, 1)] {
                let src = key.channel(ch.min(key_last));
                for (into, from) in dst[..key_frames].iter_mut().zip(src) {
                    *into = f64::from(*from);
                }
                for into in &mut dst[key_frames..frames] {
                    *into = 0.0;
                }
            }
            true
        } else {
            false
        };

        Some(Span {
            frames,
            has_key,
            watched,
            begun,
        })
    }

    fn render_span(&mut self, span: Span) {
        let Span { frames, has_key, .. } = span;
        let mut at = 0;
        for k in 0..self.runs.len() {
            let run = self.runs[k];
            let end = if k + 1 == self.runs.len() {
                frames
            } else {
                (run.offset + run.frames) as usize
            };
            if self.tempo != Some(run.bpm) {
                self.tempo = Some(run.bpm);
                self.stage.sync_at(&self.playing, self.tempo);
            }
            let from = (run.offset as usize).max(at).min(frames);
            let end = end.max(from).min(frames);
            if from > at {
                let key_slice = has_key.then_some((&self.key_left[at..from], &self.key_right[at..from]));
                self.stage
                    .process_block(&mut self.left[at..from], &mut self.right[at..from], key_slice);
            }
            if end > from {
                let key_slice = has_key.then_some((&self.key_left[from..end], &self.key_right[from..end]));
                self.stage
                    .process_block(&mut self.left[from..end], &mut self.right[from..end], key_slice);
            }
            at = end;
        }
        if at < frames {
            let key_slice = has_key.then_some((&self.key_left[at..frames], &self.key_right[at..frames]));
            self.stage
                .process_block(&mut self.left[at..frames], &mut self.right[at..frames], key_slice);
        }
    }

    fn finish_span(&mut self, span: Span, out: &mut audio::AudioBuffer) {
        let Span {
            frames, begun, watched, ..
        } = span;
        let peaks = self.levels.leave(&mut self.left[..frames], &mut self.right[..frames]);

        for (ch, buf) in [(0, &self.left), (1, &self.right)] {
            if ch < out.channels() {
                for (into, from) in out.channel_mut(ch)[..frames].iter_mut().zip(&buf[..frames]) {
                    *into = *from as f32;
                }
            }
        }

        let mut snapshot = self.stage.heard;
        if let Some(peaks) = peaks {
            snapshot.output_db = peaks;
        }
        if watched {
            // Bands have keys and thresholds of their own.
            let (key, threshold) = if self.stage.multi {
                (&[][..], self.playing.0[THRESHOLD])
            } else {
                (self.stage.chain.key_heard(), self.stage.chain.threshold_db())
            };
            self.measuring
                .leave(&self.meters, begun, &self.left[..frames], &self.right[..frames], key, threshold);
        }
        if self.stage.multi {
            self.meters.bands.publish(
                &self.left[..frames],
                &self.right[..frames],
                self.stage.rate,
                self.stage.bank.reduction,
            );
        }
        self.meters.live.went_through_bands(self.stage.multi);
        let traced = (self.fine.begun(frames), beats::beat_in(&self.runs, self.stage.rate));
        self.meters.publish(snapshot, begun, traced);
        self.meters.meter_watch.played(frames as u32);
    }
}

mod group;

#[cfg(test)]
mod tests;
