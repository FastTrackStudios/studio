//! 3-band multiband compressor built from the shared [`crate::comp::components`] pipeline.
//!
//! Splits input into low, mid, and high bands using Butterworth crossover
//! filters and processes each band through a dedicated
//! [`Compressor<PeakRmsDetector, DynamicsCurve, AdaptiveEnvelope, Transparent>`].

use comp::CompressionStyle;

use crate::comp::biquad::{Biquad, design_highpass_biquad, design_lowpass_biquad};
use crate::comp::components::{AdaptiveEnvelope, Compressor, DynamicsCurve, PeakRmsDetector, Transparent};
use crate::comp::styles::style_spec;

/// Default low/mid crossover frequency in Hz.
pub const DEFAULT_LOW_CROSSOVER_HZ: f64 = 200.0;
/// Default mid/high crossover frequency in Hz.
pub const DEFAULT_HIGH_CROSSOVER_HZ: f64 = 2_400.0;

/// One stereo-capable frequency band using the shared component compressor.
#[derive(Clone)]
pub struct CompressionBand {
    /// Band index (`0` = low, `1` = mid, `2` = high).
    pub band_index: usize,
    /// Per-channel component compressor (L/R).
    channels: [Compressor<PeakRmsDetector, DynamicsCurve, AdaptiveEnvelope, Transparent>; 2],
    /// High-pass filter for band separation (mid and high bands).
    hp_filter: Option<Biquad>,
    /// Low-pass filter for band separation (low and mid bands).
    lp_filter: Option<Biquad>,
    /// Last reported gain reduction in positive dB.
    last_gr_db: f64,
    sample_rate: f64,
    attack_ms: f64,
    release_ms: f64,
    knee_db: f64,
    style: CompressionStyle,
}

impl CompressionBand {
    #[must_use]
    pub fn new(sample_rate: f64, band_index: usize) -> Self {
        let sr = sample_rate.max(1.0);
        let style = CompressionStyle::Clean;
        let spec = style_spec(style);
        let make_channel = || {
            let curve = DynamicsCurve {
                curve_behavior: spec.curve_behavior,
                ..DynamicsCurve::default()
            };
            let mut env = AdaptiveEnvelope::new(sr, 10.0, 100.0);
            env.configure(
                sr,
                10.0 * spec.attack_scale,
                100.0 * spec.release_scale,
                0.0,
                false,
                0.0,
                0.0,
                spec.auto_release_transient_mult,
                spec.auto_release_sustained_mult,
                spec.opto_release_blend,
                spec.depth_release_scale,
            );
            Compressor::new(
                PeakRmsDetector::new(sr, spec.rms_window_ms, spec.peak_decay_ms, spec.detector_rms_bias),
                curve,
                env,
                Transparent,
            )
        };
        let mut band = Self {
            band_index,
            channels: [make_channel(), make_channel()],
            hp_filter: None,
            lp_filter: None,
            last_gr_db: 0.0,
            sample_rate: sr,
            attack_ms: 10.0,
            release_ms: 100.0,
            knee_db: 6.0,
            style,
        };
        band.update_band_filters(DEFAULT_LOW_CROSSOVER_HZ, DEFAULT_HIGH_CROSSOVER_HZ);
        band
    }

    fn reconfigure_style(&mut self) {
        let spec = style_spec(self.style);
        for ch in &mut self.channels {
            ch.gain_computer.curve_behavior = spec.curve_behavior;
            ch.gain_computer.knee_db = (self.knee_db + spec.knee_offset_db).clamp(0.0, 72.0);
            ch.detector
                .configure(self.sample_rate, spec.rms_window_ms, spec.peak_decay_ms, spec.detector_rms_bias);
            ch.envelope.configure(
                self.sample_rate,
                self.attack_ms * spec.attack_scale,
                self.release_ms * spec.release_scale,
                0.0,
                false,
                0.0,
                0.0,
                spec.auto_release_transient_mult,
                spec.auto_release_sustained_mult,
                spec.opto_release_blend,
                spec.depth_release_scale,
            );
        }
    }

    fn update_band_filters(&mut self, freq_low: f64, freq_high: f64) {
        let nyquist = (self.sample_rate * 0.5).max(1.0);
        let norm_low = (freq_low / nyquist).clamp(0.001, 0.999);
        let norm_high = (freq_high / nyquist).clamp(0.001, 0.999);

        match self.band_index {
            0 => {
                self.lp_filter = Some(design_lowpass_biquad(norm_low));
                self.hp_filter = None;
            }
            1 => {
                self.hp_filter = Some(design_highpass_biquad(norm_low));
                self.lp_filter = Some(design_lowpass_biquad(norm_high));
            }
            2 => {
                self.hp_filter = Some(design_highpass_biquad(norm_high));
                self.lp_filter = None;
            }
            _ => {}
        }
    }

    fn apply_band_filters(&mut self, input: f64, channel: usize) -> f64 {
        let ch = channel.min(1);
        let mut output = input;
        if let Some(ref mut hp) = self.hp_filter {
            output = hp.tick(output, ch);
        }
        if let Some(ref mut lp) = self.lp_filter {
            output = lp.tick(output, ch);
        }
        output
    }

    /// Process one sample through this band's filter and component compressor.
    pub fn process(&mut self, input: f64, channel: usize) -> f64 {
        let ch = channel.min(1);
        let band_audio = self.apply_band_filters(input, ch);
        let out = self.channels[ch].process(band_audio);
        self.last_gr_db = self.channels[ch].gain_reduction_db();
        out
    }

    /// Update sample rate and rebuild filters and envelope coefficients.
    pub fn update(&mut self, sample_rate: f64) {
        let sr = sample_rate.max(1.0);
        if (sr - self.sample_rate).abs() > 0.1 {
            self.sample_rate = sr;
            self.reconfigure_style();
            self.update_band_filters(DEFAULT_LOW_CROSSOVER_HZ, DEFAULT_HIGH_CROSSOVER_HZ);
        }
    }

    pub fn set_threshold(&mut self, threshold_db: f64) {
        for ch in &mut self.channels {
            ch.gain_computer.threshold_db = threshold_db;
        }
    }

    pub fn set_ratio(&mut self, ratio: f64) {
        for ch in &mut self.channels {
            ch.gain_computer.ratio = ratio.max(1.0);
        }
    }

    pub fn set_knee(&mut self, knee_db: f64) {
        self.knee_db = knee_db.max(0.0);
        self.reconfigure_style();
    }

    pub fn set_attack_ms(&mut self, attack_ms: f64) {
        self.attack_ms = attack_ms.max(0.005);
        self.reconfigure_style();
    }

    pub fn set_release_ms(&mut self, release_ms: f64) {
        self.release_ms = release_ms.max(1.0);
        self.reconfigure_style();
    }

    pub fn set_style(&mut self, style_id: i32) {
        self.style = CompressionStyle::from_id(style_id);
        self.reconfigure_style();
    }

    /// Reset internal filter and compressor state.
    pub fn reset(&mut self) {
        for ch in &mut self.channels {
            ch.reset();
        }
        if let Some(ref mut hp) = self.hp_filter {
            hp.reset();
        }
        if let Some(ref mut lp) = self.lp_filter {
            lp.reset();
        }
        self.last_gr_db = 0.0;
    }

    /// Get last gain reduction in positive dB.
    #[must_use]
    pub const fn gain_reduction_db(&self) -> f64 {
        self.last_gr_db
    }
}

/// 3-band multiband compressor composed of three [`CompressionBand`]s.
pub struct MultiBandCompressor {
    bands: [CompressionBand; 3],
    sample_rate: f64,
}

impl MultiBandCompressor {
    #[must_use]
    pub fn new(sample_rate: f64) -> Self {
        let sr = sample_rate.max(1.0);
        Self {
            bands: [
                CompressionBand::new(sr, 0),
                CompressionBand::new(sr, 1),
                CompressionBand::new(sr, 2),
            ],
            sample_rate: sr,
        }
    }

    /// Process one sample through all 3 bands and sum them.
    pub fn process(&mut self, input: f64, channel: usize) -> f64 {
        let [low, mid, high] = &mut self.bands;
        let b0 = low.process(input, channel);
        let b1 = mid.process(input, channel);
        let b2 = high.process(input, channel);
        b0 + b1 + b2
    }

    /// Update sample rate across all bands.
    pub fn update(&mut self, sample_rate: f64) {
        let sr = sample_rate.max(1.0);
        if (sr - self.sample_rate).abs() > 0.1 {
            self.sample_rate = sr;
            for band in &mut self.bands {
                band.update(sr);
            }
        }
    }

    pub fn set_threshold(&mut self, threshold_db: f64) {
        for band in &mut self.bands {
            band.set_threshold(threshold_db);
        }
    }

    pub fn set_ratio(&mut self, ratio: f64) {
        for band in &mut self.bands {
            band.set_ratio(ratio);
        }
    }

    pub fn set_knee(&mut self, knee_db: f64) {
        for band in &mut self.bands {
            band.set_knee(knee_db);
        }
    }

    pub fn set_attack_ms(&mut self, attack_ms: f64) {
        for band in &mut self.bands {
            band.set_attack_ms(attack_ms);
        }
    }

    pub fn set_release_ms(&mut self, release_ms: f64) {
        for band in &mut self.bands {
            band.set_release_ms(release_ms);
        }
    }

    pub fn set_style(&mut self, style_id: i32) {
        for band in &mut self.bands {
            band.set_style(style_id);
        }
    }

    /// Reset all bands.
    pub fn reset(&mut self) {
        for band in &mut self.bands {
            band.reset();
        }
    }

    /// Get maximum gain reduction across all bands in positive dB.
    #[must_use]
    pub fn gain_reduction_db(&self) -> f64 {
        self.bands.iter().map(CompressionBand::gain_reduction_db).fold(0.0, f64::max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_multiband_creation() {
        let mb = MultiBandCompressor::new(48_000.0);
        assert_eq!(mb.bands.len(), 3);
        assert_eq!(mb.bands[0].band_index, 0);
        assert_eq!(mb.bands[1].band_index, 1);
        assert_eq!(mb.bands[2].band_index, 2);
    }

    #[test]
    fn test_multiband_processing() {
        let mut mb = MultiBandCompressor::new(48_000.0);
        mb.set_threshold(-18.0);
        mb.set_ratio(4.0);

        let mut output = 0.0;
        for _ in 0..256 {
            output = mb.process(0.5, 0);
            assert!(output.is_finite());
        }
        assert!(output.abs() <= 0.6);
    }

    #[test]
    fn test_band_independence() {
        let mb = MultiBandCompressor::new(48_000.0);
        assert_eq!(mb.bands[0].band_index, 0);
        assert_eq!(mb.bands[1].band_index, 1);
        assert_eq!(mb.bands[2].band_index, 2);
    }
}
