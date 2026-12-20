//! Data-driven Pro-C 3 style parameters for the shared compressor components.
//!
//! Every one of the 12 styles (`Clean`, `Classic`, `Opto`, `Vocal`,
//! `Mastering`, `Bus`, `Punch`, `Pumping`, `Versatile`, `Smash`, `Upward`,
//! `TTM`) is purely a [`StyleSpec`] parameter set driving the shared
//! [`crate::comp::components`] (`PeakRmsDetector`, `DynamicsCurve`,
//! `AdaptiveEnvelope`, `CharacterStage`). There is no separate per-style DSP
//! engine.

use ::comp::CompressionStyle;

use crate::comp::components::CharacterMode;

/// How a style shapes the transfer curve when the mode selector is on its
/// default downward compression setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StyleCurveBehavior {
    /// Follow the user-selected [`crate::comp::components::DynamicsMode`] directly.
    #[default]
    Standard,
    /// Upward style: operates as upward compression when the mode is default
    /// downward compression, lifting quiet signals below threshold.
    Upward,
    /// TTM ("To The Max"): simultaneous downward compression above threshold
    /// and upward compression below threshold when in default compression mode.
    DualTtm,
}

/// Peak follower shape before the gain computer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PeakResponse {
    Exponential,
    /// Recover slowly at first, then accelerate toward a steady dB rate.
    Accelerating,
    /// Constant dB per second, independent of the depth of reduction.
    LinearDb,
}

/// Complete data-driven parameter table for one compression style.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StyleSpec {
    pub style: CompressionStyle,
    /// Baseline RMS detector blend added onto user `rms_mix` (clamped 0..=1).
    pub detector_rms_bias: f64,
    /// RMS averaging window in milliseconds.
    pub rms_window_ms: f64,
    /// Peak follower decay in milliseconds (`0.0` = instantaneous sample peak).
    pub peak_decay_ms: f64,
    pub peak_response: PeakResponse,
    /// Attack time multiplier applied to user `attack_ms`.
    pub attack_scale: f64,
    /// Release time multiplier applied to user `release_ms`.
    pub release_scale: f64,
    /// Additional soft-knee width (dB) contributed by the style.
    pub knee_offset_db: f64,
    /// Release multiplier on sharp transients when auto-release is active.
    pub auto_release_transient_mult: f64,
    /// Release multiplier on sustained material when auto-release is active.
    pub auto_release_sustained_mult: f64,
    /// Optical dual-stage release tail blend (`0.0` = single-pole, `1.0` = deep
    /// program-dependent two-stage tail).
    pub opto_release_blend: f64,
    /// Depth-dependent release acceleration (deeper GR releases faster initially).
    pub depth_release_scale: f64,
    /// Internal feedback topology bias added onto user `feedback` (clamped 0..=1).
    pub feedback_bias: f64,
    /// Curve behavior (`Standard`, `Upward`, `DualTtm`).
    pub curve_behavior: StyleCurveBehavior,
    /// Default harmonic character mode suggested by this style.
    pub default_character: CharacterMode,
}

/// Data-driven style specifications, indexed by [`CompressionStyle::id`].
pub const STYLE_SPECS: [StyleSpec; CompressionStyle::COUNT] = [
    // 0: Clean — transparent, accurate modern compression.
    StyleSpec {
        style: CompressionStyle::Clean,
        detector_rms_bias: 0.0,
        rms_window_ms: 10.0,
        peak_response: PeakResponse::Exponential,
        peak_decay_ms: 0.0,
        attack_scale: 1.0,
        release_scale: 1.0,
        knee_offset_db: 0.0,
        auto_release_transient_mult: 0.65,
        auto_release_sustained_mult: 1.45,
        opto_release_blend: 0.0,
        depth_release_scale: 0.0,
        feedback_bias: 0.0,
        curve_behavior: StyleCurveBehavior::Standard,
        default_character: CharacterMode::Tape,
    },
    // 1: Classic — vintage analog feedback compression with gentle knee.
    StyleSpec {
        style: CompressionStyle::Classic,
        detector_rms_bias: 0.65,
        rms_window_ms: 20.0,
        peak_response: PeakResponse::Exponential,
        peak_decay_ms: 0.3,
        attack_scale: 0.9,
        release_scale: 1.7,
        knee_offset_db: 6.0,
        auto_release_transient_mult: 0.55,
        auto_release_sustained_mult: 1.65,
        opto_release_blend: 0.15,
        depth_release_scale: 0.12,
        feedback_bias: 0.35,
        curve_behavior: StyleCurveBehavior::Standard,
        default_character: CharacterMode::Tube,
    },
    // 2: Opto — optical cell ballistics with smooth knee and two-stage tail.
    StyleSpec {
        style: CompressionStyle::Opto,
        detector_rms_bias: 0.6,
        rms_window_ms: 12.0,
        peak_response: PeakResponse::Exponential,
        peak_decay_ms: 4.0,
        attack_scale: 0.75,
        release_scale: 0.45,
        knee_offset_db: 12.0,
        auto_release_transient_mult: 0.75,
        auto_release_sustained_mult: 2.1,
        opto_release_blend: 0.35,
        depth_release_scale: 0.35,
        feedback_bias: 0.2,
        curve_behavior: StyleCurveBehavior::Standard,
        default_character: CharacterMode::Tube,
    },
    // 3: Vocal — smooth lead vocal leveling with soft knee and musical release.
    StyleSpec {
        style: CompressionStyle::Vocal,
        detector_rms_bias: 0.45,
        rms_window_ms: 20.0,
        peak_response: PeakResponse::Exponential,
        peak_decay_ms: 2.0,
        attack_scale: 0.55,
        release_scale: 1.6,
        knee_offset_db: 44.0,
        auto_release_transient_mult: 0.5,
        auto_release_sustained_mult: 1.55,
        opto_release_blend: 0.35,
        depth_release_scale: 0.2,
        feedback_bias: 0.05,
        curve_behavior: StyleCurveBehavior::Standard,
        default_character: CharacterMode::Tape,
    },
    // 4: Mastering — ultra-transparent RMS-weighted compression.
    StyleSpec {
        style: CompressionStyle::Mastering,
        detector_rms_bias: 0.25,
        rms_window_ms: 35.0,
        peak_response: PeakResponse::Exponential,
        peak_decay_ms: 3.0,
        attack_scale: 0.9,
        release_scale: 3.0,
        knee_offset_db: 4.0,
        auto_release_transient_mult: 0.7,
        auto_release_sustained_mult: 1.75,
        opto_release_blend: 0.1,
        depth_release_scale: 0.08,
        feedback_bias: 0.0,
        curve_behavior: StyleCurveBehavior::Standard,
        default_character: CharacterMode::Tape,
    },
    // 5: Bus — mix and drum bus glue with controlled punch and musical release.
    StyleSpec {
        style: CompressionStyle::Bus,
        detector_rms_bias: 0.1,
        rms_window_ms: 12.0,
        peak_response: PeakResponse::Exponential,
        peak_decay_ms: 3.0,
        attack_scale: 0.55,
        release_scale: 2.6,
        knee_offset_db: 3.0,
        auto_release_transient_mult: 0.5,
        auto_release_sustained_mult: 1.6,
        opto_release_blend: 0.1,
        depth_release_scale: 0.18,
        feedback_bias: 0.1,
        curve_behavior: StyleCurveBehavior::Standard,
        default_character: CharacterMode::Trans,
    },
    // 6: Punch — transient-forward analog punch.
    StyleSpec {
        style: CompressionStyle::Punch,
        detector_rms_bias: 0.0,
        rms_window_ms: 6.0,
        peak_response: PeakResponse::Exponential,
        peak_decay_ms: 0.5,
        attack_scale: 0.65,
        release_scale: 0.65,
        knee_offset_db: 2.0,
        auto_release_transient_mult: 0.45,
        auto_release_sustained_mult: 1.3,
        opto_release_blend: 0.0,
        depth_release_scale: 0.25,
        feedback_bias: 0.15,
        curve_behavior: StyleCurveBehavior::Standard,
        default_character: CharacterMode::Trans,
    },
    // 7: Pumping — aggressive rhythmic pumping.
    StyleSpec {
        style: CompressionStyle::Pumping,
        detector_rms_bias: 0.0,
        rms_window_ms: 8.0,
        peak_response: PeakResponse::Accelerating,
        peak_decay_ms: 0.4,
        attack_scale: 0.08,
        release_scale: 0.02,
        knee_offset_db: 0.0,
        auto_release_transient_mult: 0.4,
        auto_release_sustained_mult: 1.2,
        opto_release_blend: 0.0,
        depth_release_scale: 0.0,
        feedback_bias: 0.0,
        curve_behavior: StyleCurveBehavior::Standard,
        default_character: CharacterMode::Tape,
    },
    // 8: Versatile — flexible all-rounder with adaptive ballistics.
    StyleSpec {
        style: CompressionStyle::Versatile,
        detector_rms_bias: 0.2,
        rms_window_ms: 14.0,
        peak_response: PeakResponse::Exponential,
        peak_decay_ms: 0.5,
        attack_scale: 1.0,
        release_scale: 0.55,
        knee_offset_db: 4.0,
        auto_release_transient_mult: 0.55,
        auto_release_sustained_mult: 1.5,
        opto_release_blend: 0.0,
        depth_release_scale: 0.15,
        feedback_bias: 0.05,
        curve_behavior: StyleCurveBehavior::Standard,
        default_character: CharacterMode::Tape,
    },
    // 9: Smash — fast-attack FET all-buttons-in crush.
    StyleSpec {
        style: CompressionStyle::Smash,
        detector_rms_bias: 0.0,
        rms_window_ms: 5.0,
        peak_response: PeakResponse::Exponential,
        peak_decay_ms: 0.0,
        attack_scale: 0.45,
        release_scale: 0.65,
        knee_offset_db: 0.0,
        auto_release_transient_mult: 0.35,
        auto_release_sustained_mult: 1.15,
        opto_release_blend: 0.0,
        depth_release_scale: 0.3,
        feedback_bias: 0.4,
        curve_behavior: StyleCurveBehavior::Standard,
        default_character: CharacterMode::Asym,
    },
    // 10: Upward — clean upward compression lifting quiet detail below threshold.
    StyleSpec {
        style: CompressionStyle::Upward,
        detector_rms_bias: 0.4,
        rms_window_ms: 20.0,
        peak_response: PeakResponse::Exponential,
        peak_decay_ms: 8.0,
        attack_scale: 0.55,
        release_scale: 2.4,
        knee_offset_db: 6.0,
        auto_release_transient_mult: 0.6,
        auto_release_sustained_mult: 1.5,
        opto_release_blend: 0.0,
        depth_release_scale: 0.1,
        feedback_bias: 0.0,
        curve_behavior: StyleCurveBehavior::Upward,
        default_character: CharacterMode::Tape,
    },
    // 11: TTM (To The Max) — simultaneous downward and upward compression.
    StyleSpec {
        style: CompressionStyle::Ttm,
        detector_rms_bias: 0.2,
        rms_window_ms: 10.0,
        peak_response: PeakResponse::Exponential,
        peak_decay_ms: 3.0,
        attack_scale: 0.25,
        release_scale: 1.5,
        knee_offset_db: 4.0,
        auto_release_transient_mult: 0.45,
        auto_release_sustained_mult: 1.35,
        opto_release_blend: 0.0,
        depth_release_scale: 0.2,
        feedback_bias: 0.0,
        curve_behavior: StyleCurveBehavior::DualTtm,
        default_character: CharacterMode::Cubic,
    },
];

/// Look up the data-driven specification for `style`.
#[must_use]
pub const fn style_spec(style: CompressionStyle) -> &'static StyleSpec {
    &STYLE_SPECS[style.id() as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_style_table_entry_matches_its_index_and_stays_in_safe_bounds() {
        for (idx, style) in CompressionStyle::ALL.iter().enumerate() {
            let spec = style_spec(*style);
            assert_eq!(spec.style, *style);
            assert_eq!(spec.style.id() as usize, idx);
            assert!((0.0..=1.0).contains(&spec.detector_rms_bias));
            assert!(spec.rms_window_ms >= 1.0);
            assert!(spec.attack_scale > 0.0 && spec.release_scale > 0.0);
            assert!(spec.knee_offset_db >= 0.0);
            assert!((0.0..=1.0).contains(&spec.opto_release_blend));
            assert!((0.0..=1.0).contains(&spec.feedback_bias));
        }
    }
}
