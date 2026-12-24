//! Immutable [`PreparedMultiband`] and real-time safe [`MultibandProcessor`].
//!
//! All allocation happens in [`super::MultibandConfig::prepare`] and
//! [`MultibandProcessor::new`]. On the audio thread, [`MultibandProcessor::apply`],
//! [`MultibandProcessor::process_stereo`], and
//! [`MultibandProcessor::process_stereo_f32`] perform zero heap allocations,
//! zero locks, and zero syscalls.

use alloc::vec;
use alloc::vec::Vec;

use dsp_core::modulation::TransportInfo;
use dsp_core::playable;
use saturation::{MAX_BANDS, MAX_MOD_SLOTS, MAX_MOD_SOURCES, OversamplingFactor, styles::style_at};

use super::color::{balance, matrix};
use super::config::{BandConfig, MultibandError, ProcessSpec, StereoConfig};
use super::crossover::{CrossoverDesign, CrossoverProcessor};
use super::modulation::{MidiModEvent, ModOffsets, ModSlotConfig, ModSourceConfig, ModulationEngine};
use super::oversampler::{MAX_OVERSAMPLER_LATENCY, oversampler_latency};
use super::shaper::{BandMeter, BandRuntimeParams, BandShaper, Smooth, db_to_lin, lin_to_db, one_pole_coeff};

/// Modulation update stride in samples (~0.33 ms at 48 kHz).
const MOD_STRIDE: usize = 16;

/// Live metering snapshot emitted for UI feedback and diagnostics.
#[derive(Clone, Copy, Debug, Default)]
pub struct MultibandMeters {
    pub band_count: usize,
    pub latency_samples: usize,
    pub input_peak: f32,
    pub output_peak: f32,
    pub global_auto_gain_db: f32,
    pub bands: [BandMeter; MAX_BANDS],
    pub mod_sources: [f32; MAX_MOD_SOURCES],
}

/// Immutable, validated multiband design ready to send to the audio thread.
#[derive(Clone, Debug)]
pub struct PreparedMultiband {
    pub(crate) spec: ProcessSpec,
    pub(crate) band_count: usize,
    pub(crate) crossover: CrossoverDesign,
    pub(crate) effective_os: OversamplingFactor,
    pub(crate) high_quality: bool,
    pub(crate) input_db: f64,
    pub(crate) output_db: f64,
    pub(crate) global_mix: f64,
    pub(crate) global_auto_gain: bool,
    pub(crate) stereo: StereoConfig,
    pub(crate) bands: [BandConfig; MAX_BANDS],
    pub(crate) pads: [f64; 2 * saturation::multiband::PADS],
    pub(crate) mod_sources: [ModSourceConfig; MAX_MOD_SOURCES],
    pub(crate) mod_slots: [ModSlotConfig; MAX_MOD_SLOTS],
}

impl PreparedMultiband {
    /// Exact total end-to-end sample latency (`crossover + oversampling`).
    #[must_use]
    pub const fn latency(&self) -> usize {
        self.crossover.latency() + oversampler_latency(self.effective_os, self.high_quality)
    }

    #[must_use]
    pub const fn spec(&self) -> ProcessSpec {
        self.spec
    }

    #[must_use]
    pub const fn band_count(&self) -> usize {
        self.band_count
    }

    #[must_use]
    pub const fn effective_oversampling(&self) -> OversamplingFactor {
        self.effective_os
    }

    #[must_use]
    pub const fn high_quality(&self) -> bool {
        self.high_quality
    }

    #[must_use]
    pub fn active_cutoffs(&self) -> &[f64] {
        self.crossover.active_cutoffs()
    }
}

/// Real-time multiband saturation processor (up to 6 bands, Saturn 2 parity).
pub struct MultibandProcessor {
    sample_rate: f64,
    band_count: usize,
    effective_os: OversamplingFactor,
    high_quality: bool,

    crossover: CrossoverProcessor,
    bands: Vec<BandShaper>,
    band_configs: [BandConfig; MAX_BANDS],
    band_centers_hz: [f64; MAX_BANDS],

    // Global controls
    input_db: f64,
    output_db: f64,
    global_mix: f64,
    global_auto_gain: bool,
    stereo: StereoConfig,
    input_pan: Smooth,
    output_pan: Smooth,
    bypass: Smooth,
    raw_delay: Vec<[f64; 2]>,
    raw_pos: usize,
    input_gain_s: Smooth,
    output_gain_s: Smooth,
    global_mix_s: Smooth,
    global_ag_blend_s: Smooth,

    // Global RMS auto-gain tracker
    ag_in_sq: f64,
    ag_out_sq: f64,
    ag_gain: f64,
    ag_coeff: f64,

    // Pre-allocated global dry delay line aligned to crossover + oversampling latency
    dry_delay: [Vec<f64>; 2],
    dry_pos: usize,

    // Modulation engine
    modulation: ModulationEngine,
    mod_offsets: ModOffsets,
    mod_countdown: usize,
    peak_global: f64,
    peak_bands: [f64; MAX_BANDS],

    monitor: Option<super::monitor::Writer>,
    /// Each band as it leaves its shaper (both channels' middle), kept while
    /// a panel looks.
    kept: [Vec<f32>; MAX_BANDS],
    keeping: bool,
    // Live meters
    in_peak_meter: f32,
    out_peak_meter: f32,
}

impl MultibandProcessor {
    /// Allocate all real-time processing buffers once from a [`PreparedMultiband`].
    pub fn new(prepared: &PreparedMultiband) -> Result<Self, MultibandError> {
        let sr = prepared.spec.sample_rate;
        let crossover = CrossoverProcessor::new(&prepared.crossover);
        let mut bands = Vec::with_capacity(MAX_BANDS);
        for _ in 0..MAX_BANDS {
            bands.push(BandShaper::new(sr, prepared.effective_os, prepared.high_quality));
        }
        let band_centers_hz = compute_band_centers(prepared.band_count, prepared.crossover.active_cutoffs(), sr);

        let mut proc = Self {
            sample_rate: sr,
            band_count: prepared.band_count,
            effective_os: prepared.effective_os,
            high_quality: prepared.high_quality,
            crossover,
            bands,
            band_configs: prepared.bands,
            band_centers_hz,
            input_db: prepared.input_db,
            output_db: prepared.output_db,
            global_mix: prepared.global_mix,
            global_auto_gain: prepared.global_auto_gain,
            stereo: prepared.stereo,
            input_pan: Smooth::new(prepared.stereo.input_pan, 7., sr),
            output_pan: Smooth::new(prepared.stereo.output_pan, 7., sr),
            bypass: Smooth::new(f64::from(prepared.stereo.bypass), 5., sr),
            raw_delay: vec![[0.; 2]; super::LINEAR_PHASE_LATENCY + MAX_OVERSAMPLER_LATENCY],
            raw_pos: 0,
            input_gain_s: Smooth::new(db_to_lin(prepared.input_db), 7.0, sr),
            output_gain_s: Smooth::new(db_to_lin(prepared.output_db), 7.0, sr),
            global_mix_s: Smooth::new(prepared.global_mix, 7.0, sr),
            global_ag_blend_s: Smooth::new(if prepared.global_auto_gain { 1.0 } else { 0.0 }, 15.0, sr),
            ag_in_sq: 1e-4,
            ag_out_sq: 1e-4,
            ag_gain: 1.0,
            ag_coeff: one_pole_coeff(120.0, sr),
            dry_delay: [vec![0.0; MAX_OVERSAMPLER_LATENCY], vec![0.0; MAX_OVERSAMPLER_LATENCY]],
            dry_pos: 0,
            modulation: ModulationEngine::new(sr),
            mod_offsets: ModOffsets::default(),
            mod_countdown: 0,
            peak_global: 0.0,
            peak_bands: [0.0; MAX_BANDS],
            monitor: None,
            kept: core::array::from_fn(|_| Vec::with_capacity(prepared.spec.max_block_size)),
            keeping: false,
            in_peak_meter: 0.0,
            out_peak_meter: 0.0,
        };

        proc.modulation.pads = prepared.pads;
        proc.modulation.configure(&prepared.mod_sources, &prepared.mod_slots);
        proc.snap_band_params();
        Ok(proc)
    }

    /// Install a new [`PreparedMultiband`] on the audio thread with **zero heap allocation**.
    pub fn apply(&mut self, prepared: &PreparedMultiband) {
        let old_lat = self.latency();
        self.band_count = prepared.band_count;
        self.crossover.apply(&prepared.crossover);
        self.band_centers_hz = compute_band_centers(prepared.band_count, prepared.crossover.active_cutoffs(), self.sample_rate);

        if self.effective_os != prepared.effective_os || self.high_quality != prepared.high_quality {
            self.effective_os = prepared.effective_os;
            self.high_quality = prepared.high_quality;
            for band in &mut self.bands {
                band.reconfigure_oversampling(self.effective_os, self.high_quality);
            }
        }

        self.input_db = prepared.input_db;
        self.output_db = prepared.output_db;
        self.global_mix = prepared.global_mix;
        self.stereo = prepared.stereo;
        self.global_auto_gain = prepared.global_auto_gain;
        self.band_configs = prepared.bands;
        self.modulation.pads = prepared.pads;
        self.modulation.configure(&prepared.mod_sources, &prepared.mod_slots);

        self.push_targets_with_modulation();

        if self.latency() != old_lat {
            self.raw_delay.fill([0.; 2]);
            self.raw_pos = 0;
            self.dry_delay[0].fill(0.0);
            self.dry_delay[1].fill(0.0);
            self.dry_pos = 0;
        }
    }

    /// Apply slot automation within the current topology. Phase, slope,
    /// count and quality changes still require a controller-prepared plan.
    pub fn automate(&mut self, config: &super::MultibandConfig) {
        self.input_db = config.input_db;
        self.output_db = config.output_db;
        self.global_mix = config.global_mix;
        self.stereo = config.stereo;
        self.global_auto_gain = config.global_auto_gain;
        self.band_configs = config.bands;
        let hz = self.crossover.set_cutoffs(config.crossovers_hz);
        self.band_centers_hz = compute_band_centers(self.band_count, &hz[..self.band_count - 1], self.sample_rate);
        self.crossover.modulate_cutoffs(&self.mod_offsets.crossover_octaves);
        self.modulation.pads = config.pads;
        self.modulation.configure(&config.mod_sources, &config.mod_slots);
        self.push_targets_with_modulation();
    }

    /// Update DAW transport BPM and beat position for musical-time XLFO sync.
    pub fn set_transport(&mut self, transport: TransportInfo) {
        self.modulation.set_transport(transport);
    }

    /// Register the live insert during host preparation.
    pub fn monitor(&mut self, slot: &str) {
        self.monitor = Some(super::monitor::Writer::register(slot, self.sample_rate));
    }

    /// Feed a MIDI modulation event (Note On/Off, ModWheel, Aftertouch, PitchBend).
    pub fn push_midi(&mut self, event: MidiModEvent) {
        if let (Some(writer), MidiModEvent::Controller { number, .. }) = (&self.monitor, event) {
            writer.midi(number);
        }
        self.modulation.push_midi(event);
    }

    /// Exact total sample latency currently active (`crossover + oversampling`).
    #[must_use]
    pub const fn latency(&self) -> usize {
        self.crossover.latency() + oversampler_latency(self.effective_os, self.high_quality)
    }

    /// Clear all filter, oversampler, delay, and modulation histories.
    pub fn reset(&mut self) {
        self.crossover.reset();
        for band in &mut self.bands {
            band.reset();
        }
        self.raw_delay.fill([0.; 2]);
        self.raw_pos = 0;
        self.dry_delay[0].fill(0.0);
        self.dry_delay[1].fill(0.0);
        self.dry_pos = 0;
        self.ag_in_sq = 1e-4;
        self.ag_out_sq = 1e-4;
        self.ag_gain = 1.0;
        self.modulation.reset();
        self.mod_offsets = ModOffsets::default();
        self.mod_countdown = 0;
        self.peak_global = 0.0;
        self.peak_bands = [0.0; MAX_BANDS];
        self.in_peak_meter = 0.0;
        self.out_peak_meter = 0.0;
    }

    /// Keep each band's output from now on, or stop. Real-time safe.
    pub fn keep_bands(&mut self, on: bool) {
        self.keeping = on;
        for kept in &mut self.kept {
            kept.clear();
        }
    }

    /// Band `band`'s output since the last [`keep_bands`](Self::keep_bands).
    #[must_use]
    pub fn kept(&self, band: usize) -> &[f32] {
        &self.kept[band]
    }

    /// What band `band`'s dynamics add to its level now, dB (0 past the last).
    #[must_use]
    pub fn band_dynamics_db(&self, band: usize) -> f64 {
        if band < self.band_count {
            self.bands[band].dynamics_db()
        } else {
            0.
        }
    }

    /// Where the modulation stands.
    #[must_use]
    pub fn modulation(&self) -> super::modulation::ModReadings {
        self.modulation.readings()
    }

    /// Snapshot live per-band and modulation meters.
    #[must_use]
    pub fn meters(&self) -> MultibandMeters {
        let mut bands = [BandMeter::default(); MAX_BANDS];
        for (dst, src) in bands.iter_mut().zip(&self.bands).take(self.band_count) {
            *dst = src.meter();
        }
        let raw_mods = self.modulation.source_values();
        let mut mod_sources = [0.0_f32; MAX_MOD_SOURCES];
        for (dst, &src) in mod_sources.iter_mut().zip(&raw_mods) {
            *dst = src as f32;
        }
        MultibandMeters {
            band_count: self.band_count,
            latency_samples: self.latency(),
            input_peak: self.in_peak_meter,
            output_peak: self.out_peak_meter,
            global_auto_gain_db: lin_to_db(self.ag_gain) as f32,
            bands,
            mod_sources,
        }
    }

    /// Process stereo `f64` buffers in place. Works for any block size `0..N`
    /// with **zero heap allocation**.
    pub fn process_stereo(&mut self, left: &mut [f64], right: &mut [f64]) -> Result<(), MultibandError> {
        if left.len() != right.len() {
            return Err(MultibandError::ChannelLengthMismatch);
        }
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let [out_l, out_r] = self.process_sample_pair([*l, *r]);
            *l = out_l;
            *r = out_r;
        }
        Ok(())
    }

    /// Process stereo `f32` buffers in place with **zero heap allocation**.
    pub fn process_stereo_f32(&mut self, left: &mut [f32], right: &mut [f32]) -> Result<(), MultibandError> {
        self.process_keyed(left, right, None)
    }

    /// Optional external detector input, independent of the audible signal.
    pub fn process_keyed(&mut self, left: &mut [f32], right: &mut [f32], key: Option<[&[f32]; 2]>) -> Result<(), MultibandError> {
        if left.len() != right.len() {
            return Err(MultibandError::ChannelLengthMismatch);
        }
        for (i, (l, r)) in left.iter_mut().zip(right.iter_mut()).enumerate() {
            if let Some(channels) = key {
                for ch in channels {
                    self.modulation
                        .detect_key(f64::from(playable(ch.get(i).copied().unwrap_or_default())));
                }
            }
            let [out_l, out_r] = self.process_sample_pair([f64::from(*l), f64::from(*r)]);
            *l = out_l as f32;
            *r = out_r as f32;
        }
        Ok(())
    }

    #[inline]
    fn process_sample_pair(&mut self, raw_in: [f64; 2]) -> [f64; 2] {
        // Periodic modulation update every MOD_STRIDE samples.
        if self.mod_countdown == 0 {
            self.mod_offsets = self.modulation.advance(MOD_STRIDE, self.peak_global, &self.peak_bands);
            self.peak_global *= 0.5;
            for p in &mut self.peak_bands {
                *p *= 0.5;
            }
            self.push_targets_with_modulation();
            self.crossover.modulate_cutoffs(&self.mod_offsets.crossover_octaves);
            self.mod_countdown = MOD_STRIDE;
        }
        self.mod_countdown -= 1;

        let in_gain = self.input_gain_s.next();
        let out_gain = self.output_gain_s.next();
        let g_mix = self.global_mix_s.next();
        let g_ag_blend = self.global_ag_blend_s.next();

        let latency = self.latency();
        let dry = if latency == 0 {
            raw_in
        } else {
            let frame = self.raw_delay[self.raw_pos];
            self.raw_delay[self.raw_pos] = raw_in;
            self.raw_pos = (self.raw_pos + 1) % latency;
            frame
        };
        let inp = balance(matrix(raw_in.map(|x| x * in_gain), self.stereo.mid_side), self.input_pan.next());
        let in_abs = inp[0].abs().max(inp[1].abs());
        if in_abs > self.peak_global {
            self.peak_global = in_abs;
        }
        self.in_peak_meter = (self.in_peak_meter * 0.996).max(in_abs as f32);

        // Split into 1..=6 frequency bands.
        let mut band_frames = [[0.0_f64; 2]; MAX_BANDS];
        self.crossover.process_frame(inp, &mut band_frames);

        // The minimum-phase sum contains allpass rotation. The dry tap
        // must share that phase or intermediate mix positions comb-filter.
        let mut reference = [0.0; 2];
        for frame in &band_frames[..self.band_count] {
            reference[0] += frame[0];
            reference[1] += frame[1];
        }
        // Latency-aligned global dry path for phase-coherent global mix.
        let total_lat = oversampler_latency(self.effective_os, self.high_quality);
        let dry_aligned = if total_lat == 0 {
            reference
        } else {
            let read_idx = (self.dry_pos + MAX_OVERSAMPLER_LATENCY - total_lat) % MAX_OVERSAMPLER_LATENCY;
            let d = [self.dry_delay[0][read_idx], self.dry_delay[1][read_idx]];
            self.dry_delay[0][self.dry_pos] = reference[0];
            self.dry_delay[1][self.dry_pos] = reference[1];
            self.dry_pos += 1;
            if self.dry_pos >= MAX_OVERSAMPLER_LATENCY {
                self.dry_pos = 0;
            }
            d
        };

        // Process each active band and sum.
        let mut wet_sum = [0.0_f64; 2];
        for (b, frame) in band_frames.iter_mut().enumerate().take(self.band_count) {
            let bf = *frame;
            let bp = bf[0].abs().max(bf[1].abs());
            if bp > self.peak_bands[b] {
                self.peak_bands[b] = bp;
            }
            let style = style_at(self.band_configs[b].style_index);
            let out_b = self.bands[b].process_frame(bf, style);
            *frame = out_b;
            wet_sum[0] += out_b[0];
            wet_sum[1] += out_b[1];
        }

        if let Some(monitor) = &mut self.monitor {
            monitor.frame(&band_frames, &self.modulation.source_values());
        }
        if self.keeping {
            for (kept, [l, r]) in self.kept.iter_mut().zip(&band_frames[..self.band_count]) {
                // Within what was reserved: a longer block keeps its start.
                if kept.len() < kept.capacity() {
                    kept.push(f64::midpoint(*l, *r) as f32);
                }
            }
        }
        // Global auto-gain (smooth RMS ratio matching wet sum to aligned dry).
        let in_sq = 0.5 * (dry_aligned[0] * dry_aligned[0] + dry_aligned[1] * dry_aligned[1]);
        let out_sq = 0.5 * (wet_sum[0] * wet_sum[0] + wet_sum[1] * wet_sum[1]);
        self.ag_in_sq += (in_sq - self.ag_in_sq) * self.ag_coeff;
        self.ag_out_sq += (out_sq - self.ag_out_sq) * self.ag_coeff;
        let target_ag = if self.ag_in_sq > 3.2e-6 && self.ag_out_sq > 1e-9 {
            libm::sqrt(self.ag_in_sq / self.ag_out_sq).clamp(0.125, 8.0)
        } else {
            self.ag_gain
        };
        self.ag_gain += (target_ag - self.ag_gain) * self.ag_coeff;
        let applied_ag = 1.0 + (self.ag_gain - 1.0) * g_ag_blend;
        wet_sum[0] *= applied_ag;
        wet_sum[1] *= applied_ag;

        // Global mix & output trim.
        let out = [
            (dry_aligned[0] + (wet_sum[0] - dry_aligned[0]) * g_mix) * out_gain,
            (dry_aligned[1] + (wet_sum[1] - dry_aligned[1]) * g_mix) * out_gain,
        ];
        let processed = matrix(balance(out, self.output_pan.next()), self.stereo.mid_side);
        let bypass = self.bypass.next();
        let out: [f64; 2] = core::array::from_fn(|i| processed[i] + (dry[i] - processed[i]) * bypass);
        let out_abs = out[0].abs().max(out[1].abs()) as f32;
        self.out_peak_meter = (self.out_peak_meter * 0.996).max(out_abs);
        out
    }

    fn snap_band_params(&mut self) {
        let any_solo = (0..self.band_count).any(|b| self.band_configs[b].solo);
        for b in 0..self.band_count {
            let cfg = self.band_configs[b];
            let audible = if any_solo { cfg.solo } else { !cfg.mute };
            let params = BandRuntimeParams {
                style: style_at(cfg.style_index),
                unrestricted: self.stereo.unrestricted,
                pan: (cfg.pan + self.mod_offsets.color[b][1]).clamp(-1., 1.),
                drive_pan: (cfg.drive_pan + self.mod_offsets.color[b][0]).clamp(-1., 1.),
                eq_db: core::array::from_fn(|i| cfg.eq_db[i] + 24. * self.mod_offsets.color[b][i + 2]),
                drive: cfg.drive,
                dynamics: cfg.dynamics,
                tone: cfg.tone,
                feedback: cfg.feedback,
                fb_freq_hz: cfg.fb_freq_hz,
                mix: cfg.mix,
                level_db: cfg.level_db,
                auto_gain: cfg.auto_gain,
                audible,
                bypass: cfg.bypass,
                band_center_hz: self.band_centers_hz[b],
            };
            self.bands[b].snap_params(&params);
        }
    }

    fn push_targets_with_modulation(&mut self) {
        let m = &self.mod_offsets;
        self.input_pan.set_target((self.stereo.input_pan + m.input_pan).clamp(-1., 1.));
        self.output_pan.set_target((self.stereo.output_pan + m.output_pan).clamp(-1., 1.));
        self.bypass.set_target(f64::from(self.stereo.bypass));
        self.input_gain_s
            .set_target(db_to_lin((self.input_db + m.global_input_db).clamp(-36.0, 36.0)));
        self.output_gain_s
            .set_target(db_to_lin((self.output_db + m.global_output_db).clamp(-36.0, 36.0)));
        self.global_mix_s.set_target((self.global_mix + m.global_mix).clamp(0.0, 1.0));
        self.global_ag_blend_s.set_target(if self.global_auto_gain { 1.0 } else { 0.0 });

        let any_solo = (0..self.band_count).any(|b| self.band_configs[b].solo);
        for b in 0..self.band_count {
            let cfg = self.band_configs[b];
            let audible = if any_solo { cfg.solo } else { !cfg.mute };
            let fb_hz = cfg.fb_freq_hz * libm::pow(2.0, m.band_fb_freq_octaves[b].clamp(-3.0, 3.0));
            let params = BandRuntimeParams {
                style: style_at(cfg.style_index),
                unrestricted: self.stereo.unrestricted,
                pan: (cfg.pan + self.mod_offsets.color[b][1]).clamp(-1., 1.),
                drive_pan: (cfg.drive_pan + self.mod_offsets.color[b][0]).clamp(-1., 1.),
                eq_db: core::array::from_fn(|i| cfg.eq_db[i] + 24. * self.mod_offsets.color[b][i + 2]),
                drive: (cfg.drive + m.band_drive[b]).clamp(0.0, 1.0),
                dynamics: (cfg.dynamics + m.band_dynamics[b]).clamp(-1.0, 1.0),
                tone: (cfg.tone + m.band_tone[b]).clamp(-1.0, 1.0),
                feedback: (cfg.feedback + m.band_feedback[b]).clamp(0.0, 1.0),
                fb_freq_hz: fb_hz.clamp(10.0, (self.sample_rate * 0.44).max(200.0)),
                mix: (cfg.mix + m.band_mix[b]).clamp(0.0, 1.0),
                level_db: (cfg.level_db + m.band_level_db[b]).clamp(-96.0, 36.0),
                auto_gain: cfg.auto_gain,
                audible,
                bypass: cfg.bypass,
                band_center_hz: self.band_centers_hz[b],
            };
            self.bands[b].update_targets(&params);
        }
    }
}

/// Geometric center frequencies for each active band (used as per-band Tone hinge).
fn compute_band_centers(band_count: usize, cutoffs: &[f64], sample_rate: f64) -> [f64; MAX_BANDS] {
    let mut centers = [1_000.0; MAX_BANDS];
    if band_count <= 1 || cutoffs.is_empty() {
        return centers;
    }
    let hi_edge = (sample_rate * 0.45).max(1_000.0);
    for b in 0..band_count {
        let lo = if b == 0 { 20.0 } else { cutoffs[(b - 1).min(cutoffs.len() - 1)] };
        let hi = if b < cutoffs.len() { cutoffs[b] } else { hi_edge };
        centers[b] = libm::sqrt((lo * hi).max(400.0)).clamp(60.0, hi_edge);
    }
    centers
}
