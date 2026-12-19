//! Host-facing compressor chain built directly on [`CompressorProcessor`].
//!
//! There is one compressor engine (`CompressorConfig → PreparedCompressor →
//! CompressorProcessor`). `CompChain` holds a pre-allocated [`Model::ProC`]
//! processor plus an optional secondary [`CompressorProcessor`] slot for
//! click-free 5 ms crossfades when a host switches to [`Model::La2aGray`] or
//! [`Model::Generic`].

use ::comp::{MAX_LOOKAHEAD_MS, SC_EQ_BANDS};
use dsp_core::audio::AudioConfig;
use dsp_core::audio::biquad::{Biquad as EqBiquad, FilterType as EqFilterType};
use dsp_core::num;

use crate::comp::biquad::{design_highpass_biquad, design_lowpass_biquad};
use crate::comp::model::{
    CompressorConfig, CompressorProcessor, MeterSnapshot, Model, PreparedCompressor, ProCControls, ProcessSpec, SidechainBand,
};

pub const SC_EQ_BANDS_COUNT: usize = SC_EQ_BANDS;

/// Stereo lookahead ring used only when an external `Generic` / `La2aGray`
/// model override is mounted on the chain with non-zero lookahead.
#[derive(Debug, Clone, Default)]
struct OverrideLookahead {
    ring: Vec<[f64; 2]>,
    delay: usize,
    pos: usize,
}

impl OverrideLookahead {
    fn reserve(&mut self, max_samples: usize) {
        let cap = max_samples.max(1);
        if self.ring.len() < cap {
            self.ring.resize(cap, [0.0; 2]);
        }
    }

    fn set_delay(&mut self, samples: usize) {
        let clamped = samples.min(self.ring.len());
        if clamped != self.delay {
            self.delay = clamped;
            self.clear();
        }
    }

    fn clear(&mut self) {
        self.ring.fill([0.0; 2]);
        self.pos = 0;
    }

    #[inline]
    fn exchange(&mut self, input: [f64; 2]) -> [f64; 2] {
        if self.delay == 0 || self.ring.is_empty() {
            return input;
        }
        let slot = &mut self.ring[self.pos];
        let delayed = *slot;
        *slot = input;
        self.pos += 1;
        if self.pos >= self.delay {
            self.pos = 0;
        }
        delayed
    }
}

/// Complete compressor processing chain backed by the unified component model.
pub struct CompChain {
    spec: ProcessSpec,
    pro_c_config: CompressorConfig,
    pro_c: CompressorProcessor,
    override_model: Option<CompressorProcessor>,
    override_enabled: bool,
    override_mix: f64,

    // Lookahead and sidechain filters mirrored for `Generic` / `La2aGray` overrides
    // (when running `Model::ProC`, `pro_c` owns lookahead, sidechain EQ, and oversampling).
    pub lookahead_samples: usize,
    override_lookahead: OverrideLookahead,
    override_hp: EqBiquad,
    override_lp: EqBiquad,
    override_hp_on: bool,
    override_lp_on: bool,
    override_sc_eq: [EqBiquad; SC_EQ_BANDS],
    override_sc_on: [bool; SC_EQ_BANDS],
    override_sc_any: bool,
}

impl CompChain {
    #[must_use]
    pub fn new() -> Self {
        Self::with_spec(ProcessSpec::new(48_000.0, 1024).expect("default 48 kHz / 1024 spec is valid"))
    }

    #[must_use]
    pub fn with_spec(spec: ProcessSpec) -> Self {
        let config = CompressorConfig::new(Model::ProC(ProCControls::default()));
        let prepared = config.prepare(spec).expect("default Pro-C controls are valid");
        let pro_c = prepared.processor();
        let max_la = num::f64_to_index((MAX_LOOKAHEAD_MS * spec.sample_rate() * 0.001).ceil());
        let mut override_lookahead = OverrideLookahead::default();
        override_lookahead.reserve(max_la);

        Self {
            spec,
            pro_c_config: config,
            pro_c,
            override_model: None,
            override_enabled: false,
            override_mix: 0.0,
            lookahead_samples: 0,
            override_lookahead,
            override_hp: EqBiquad::new(),
            override_lp: EqBiquad::new(),
            override_hp_on: false,
            override_lp_on: false,
            override_sc_eq: core::array::from_fn(|_| EqBiquad::new()),
            override_sc_on: [false; SC_EQ_BANDS],
            override_sc_any: false,
        }
    }

    /// Read the active Pro-C configuration.
    #[must_use]
    pub const fn pro_c_config(&self) -> CompressorConfig {
        self.pro_c_config
    }

    /// Maximum block size prepared on this chain.
    #[must_use]
    pub const fn max_block_size(&self) -> usize {
        self.spec.max_block_size()
    }

    /// Read the active Pro-C controls.
    #[must_use]
    pub const fn controls(&self) -> ProCControls {
        match self.pro_c_config.model {
            Model::ProC(c) => c,
            Model::Generic(_) | Model::La2aGray(_) => unreachable!(),
        }
    }

    /// Apply a new [`CompressorConfig`] holding [`Model::ProC`] in-place without
    /// allocating. Invalid configurations are ignored.
    pub fn apply_pro_c(&mut self, config: CompressorConfig) {
        let Model::ProC(c) = config.model else {
            return;
        };
        if let Ok(prepared) = config.prepare(self.spec)
            && self.pro_c.apply(&prepared).is_ok()
        {
            self.pro_c_config = config;
            self.lookahead_samples = self.pro_c.lookahead_samples();
            self.override_lookahead.set_delay(self.lookahead_samples);
            self.sync_override_filters(&c);
        }
    }

    /// Select a prepared model (`La2aGray` or `Generic`) while retaining the
    /// chain's sidechain and lookahead. Same-model updates preserve history;
    /// switching to/from `ProC` crossfades over 5 ms. Allocates nothing for
    /// `Generic` and `La2aGray`.
    pub fn set_model(&mut self, prepared: &PreparedCompressor) {
        if let Some(model) = &mut self.override_model {
            if model.apply(prepared).is_err() {
                self.override_model = Some(prepared.processor());
            }
        } else {
            self.override_model = Some(prepared.processor());
        }
        self.override_enabled = true;
    }

    /// Return to the unified `ProC` component processor with a 5 ms crossfade.
    pub const fn clear_model(&mut self) {
        self.override_enabled = false;
    }

    /// Exact total latency in base-rate samples (lookahead + oversampling).
    #[must_use]
    pub const fn latency_samples(&self) -> usize {
        if self.override_enabled {
            self.lookahead_samples
        } else {
            self.pro_c.latency_samples()
        }
    }

    /// Positive gain reduction (or max across channels) from the active processor.
    #[must_use]
    pub fn gain_reduction_db(&self) -> f64 {
        let [l, r] = if self.override_enabled {
            self.override_model.as_ref().map_or([0.0; 2], CompressorProcessor::gain_reduction_db)
        } else {
            self.pro_c.gain_reduction_db()
        };
        if l.abs() >= r.abs() { l } else { r }
    }

    /// Latest metering snapshot (input, output, gain reduction per channel, in dB).
    #[must_use]
    pub fn meter(&self) -> MeterSnapshot {
        if self.override_enabled {
            self.override_model.as_ref().map_or_else(MeterSnapshot::default, CompressorProcessor::meter)
        } else {
            self.pro_c.meter()
        }
    }

    /// Combined sidechain EQ magnitude response (dB) at `freq_hz`.
    #[must_use]
    pub fn sidechain_magnitude_db(&self, freq_hz: f64) -> f64 {
        self.pro_c.sidechain_magnitude_db(freq_hz)
    }

    /// Reserve lookahead delay storage up to `maximum_ms`.
    pub fn reserve_lookahead(&mut self, maximum_ms: f64) {
        let samples = num::f64_to_index((maximum_ms.max(0.0) * self.spec.sample_rate() * 0.001).ceil());
        self.override_lookahead.reserve(samples);
    }

    /// Set lookahead delay in milliseconds (clamped to `0..=MAX_LOOKAHEAD_MS`).
    /// Allocates nothing.
    pub fn set_lookahead(&mut self, lookahead_ms: f64) {
        let clamped = lookahead_ms.clamp(0.0, MAX_LOOKAHEAD_MS);
        let mut config = self.pro_c_config;
        if let Model::ProC(ref mut c) = config.model {
            c.lookahead_ms = clamped;
        }
        self.apply_pro_c(config);
    }

    /// Set exact lookahead delay in samples inside pre-allocated storage.
    /// Allocates nothing.
    pub fn set_lookahead_samples(&mut self, samples: usize) {
        self.pro_c.set_lookahead_samples(samples);
        self.lookahead_samples = self.pro_c.lookahead_samples();
        self.override_lookahead.set_delay(self.lookahead_samples);
    }

    /// Set sidechain high-pass frequency in Hz (`<= 20.0` bypasses).
    pub fn set_sidechain_freq(&mut self, freq: f64) {
        let mut config = self.pro_c_config;
        if let Model::ProC(ref mut c) = config.model {
            c.sidechain_hp_hz = freq.clamp(0.0, self.spec.sample_rate() * 0.45);
        }
        self.apply_pro_c(config);
    }

    /// Set sidechain low-pass frequency in Hz (`<= 20.0` or `>= 19_950.0` bypasses).
    pub fn set_sidechain_lowpass_freq(&mut self, freq: f64) {
        let mut config = self.pro_c_config;
        if let Model::ProC(ref mut c) = config.model {
            c.sidechain_lp_hz = freq.clamp(0.0, self.spec.sample_rate() * 0.45);
        }
        self.apply_pro_c(config);
    }

    /// Set the 6-band sidechain EQ table.
    pub fn set_sidechain_eq(&mut self, bands: [SidechainBand; SC_EQ_BANDS]) {
        let mut config = self.pro_c_config;
        if let Model::ProC(ref mut c) = config.model {
            if c.sc_eq == bands {
                return;
            }
            c.sc_eq = bands;
        }
        self.apply_pro_c(config);
    }

    /// Current 6-band sidechain EQ table.
    #[must_use]
    pub const fn sidechain_eq(&self) -> &[SidechainBand; SC_EQ_BANDS] {
        match &self.pro_c_config.model {
            Model::ProC(c) => &c.sc_eq,
            Model::Generic(_) | Model::La2aGray(_) => unreachable!(),
        }
    }

    /// Update sample rate and maximum block size (prepare-time; may reallocate
    /// buffers when format changes).
    pub fn update(&mut self, config: AudioConfig) {
        let max_block = config.max_buffer_size.max(1);
        let Ok(next_spec) = ProcessSpec::new(config.sample_rate, max_block) else {
            return;
        };
        if next_spec == self.spec {
            return;
        }
        self.spec = next_spec;
        if let Ok(prepared) = self.pro_c_config.prepare(next_spec) {
            self.pro_c = prepared.processor();
            self.lookahead_samples = self.pro_c.lookahead_samples();
        }
        let max_la = num::f64_to_index((MAX_LOOKAHEAD_MS * next_spec.sample_rate() * 0.001).ceil());
        self.override_lookahead.reserve(max_la);
        self.override_lookahead.set_delay(self.lookahead_samples);
        let controls = self.controls();
        self.sync_override_filters(&controls);
    }

    /// Reset all internal audio state without allocating.
    pub fn reset(&mut self) {
        self.pro_c.reset();
        if let Some(model) = &mut self.override_model {
            model.reset();
        }
        self.override_mix = if self.override_enabled { 1.0 } else { 0.0 };
        self.override_lookahead.clear();
        self.override_hp.reset();
        self.override_lp.reset();
        for f in &mut self.override_sc_eq {
            f.reset();
        }
    }

    /// Process a single stereo sample using internal sidechain.
    pub fn process_sample(&mut self, left: &mut f64, right: &mut f64) {
        self.process_sample_with_sidechain(left, right, *left, *right);
    }

    /// Process a single stereo sample with an explicit sidechain key sample.
    pub fn process_sample_with_sidechain(&mut self, left: &mut f64, right: &mut f64, sidechain_l: f64, sidechain_r: f64) {
        let step = 1.0 / (self.spec.sample_rate() * 0.005).max(1.0);
        self.override_mix = if self.override_enabled {
            (self.override_mix + step).min(1.0)
        } else {
            (self.override_mix - step).max(0.0)
        };

        let in_frame = [*left, *right];
        let key_frame = [sidechain_l, sidechain_r];

        if self.override_mix <= 0.0 {
            let out = self.pro_c.process_frame_with_sidechain(in_frame, key_frame);
            *left = out[0];
            *right = out[1];
            return;
        }

        let [mut out_l, mut out_r] = if self.override_mix < 1.0 {
            self.pro_c.process_frame_with_sidechain(in_frame, key_frame)
        } else {
            [0.0, 0.0]
        };

        let delayed = self.override_lookahead.exchange(in_frame);
        let filtered_key = self.filter_override_key(key_frame);
        if let Some(model) = &mut self.override_model {
            let [ml, mr] = model.process_frame_with_sidechain(delayed, filtered_key);
            if self.override_mix >= 1.0 {
                out_l = ml;
                out_r = mr;
            } else {
                out_l = self.override_mix.mul_add(ml - out_l, out_l);
                out_r = self.override_mix.mul_add(mr - out_r, out_r);
            }
        }
        *left = out_l;
        *right = out_r;
    }

    /// Process a stereo block in-place (enables 2x/4x/8x oversampling when selected).
    pub fn process_block(&mut self, left: &mut [f64], right: &mut [f64], key: Option<(&[f64], &[f64])>) {
        if !self.override_enabled && self.override_mix <= 0.0 {
            match key {
                Some((kl, kr)) => {
                    let _ = self.pro_c.process_stereo_with_sidechain(left, right, kl, kr);
                }
                None => {
                    let _ = self.pro_c.process_stereo(left, right);
                }
            }
            return;
        }
        let use_external = match self.pro_c_config.model {
            Model::ProC(c) => c.ducking || c.sc_source == crate::comp::SidechainSource::External,
            Model::Generic(_) | Model::La2aGray(_) => false,
        };
        for i in 0..left.len().min(right.len()) {
            let (kl, kr) = if use_external {
                key.map_or((0.0, 0.0), |(kl, kr)| (kl[i], kr[i]))
            } else {
                (left[i], right[i])
            };
            self.process_sample_with_sidechain(&mut left[i], &mut right[i], kl, kr);
        }
    }

    fn sync_override_filters(&mut self, c: &ProCControls) {
        let sr = self.spec.sample_rate();
        self.override_hp_on = c.sidechain_hp_hz > 20.0;
        if self.override_hp_on {
            let norm = (c.sidechain_hp_hz / (sr * 0.5)).clamp(0.001, 0.999);
            let d = design_highpass_biquad(norm);
            self.override_hp.b0 = d.b0;
            self.override_hp.b1 = d.b1;
            self.override_hp.b2 = d.b2;
            self.override_hp.a1 = d.a1;
            self.override_hp.a2 = d.a2;
        }
        self.override_lp_on = c.sidechain_lp_hz > 20.0 && c.sidechain_lp_hz < 19_950.0;
        if self.override_lp_on {
            let norm = (c.sidechain_lp_hz / (sr * 0.5)).clamp(0.001, 0.999);
            let d = design_lowpass_biquad(norm);
            self.override_lp.b0 = d.b0;
            self.override_lp.b1 = d.b1;
            self.override_lp.b2 = d.b2;
            self.override_lp.a1 = d.a1;
            self.override_lp.a2 = d.a2;
        }
        self.override_sc_any = false;
        for (i, band) in c.sc_eq.iter().enumerate() {
            let active = band.is_active();
            self.override_sc_on[i] = active;
            if active {
                self.override_sc_any = true;
                let f = band.freq_hz.clamp(20.0, sr * 0.45);
                let q = band.q.clamp(0.1, 18.0);
                let gain_db = band.gain_db.clamp(-24.0, 24.0);
                let ftype = match band.shape {
                    1 => EqFilterType::LowShelf { gain_db },
                    2 => EqFilterType::HighShelf { gain_db },
                    3 => EqFilterType::Highpass,
                    4 => EqFilterType::Lowpass,
                    _ => EqFilterType::Peak { gain_db },
                };
                self.override_sc_eq[i].set(ftype, f, q, sr);
            }
        }
    }

    #[inline]
    fn filter_override_key(&mut self, mut key: [f64; 2]) -> [f64; 2] {
        if self.override_sc_any {
            for (on, f) in self.override_sc_on.iter().zip(&mut self.override_sc_eq) {
                if *on {
                    key[0] = f.tick(key[0], 0);
                    key[1] = f.tick(key[1], 1);
                }
            }
        }
        if self.override_hp_on {
            key[0] = self.override_hp.tick(key[0], 0);
            key[1] = self.override_hp.tick(key[1], 1);
        }
        if self.override_lp_on {
            key[0] = self.override_lp.tick(key[0], 0);
            key[1] = self.override_lp.tick(key[1], 1);
        }
        key
    }
}

impl Default for CompChain {
    fn default() -> Self {
        Self::new()
    }
}
