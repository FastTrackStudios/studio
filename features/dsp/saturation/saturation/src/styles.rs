//! Data-driven saturation style profiles for the multiband Saturn-class engine.
//!
//! Most styles use the shared waveshaper. Punch Tape uses a parallel
//! magnetic stage with two envelope followers in the multiband processor.

use crate::SideShaper;

/// How many styles [`STYLES`] provides.
pub const STYLE_COUNT: usize = 39;

/// The style a newly created band opens on ("Warm Tube").
pub const DEFAULT_STYLE_ID: &str = "warm_tube";

/// Default style index into [`STYLES`].
pub const DEFAULT_STYLE_INDEX: usize = 1;

/// One family grouping in the style selector.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct StyleFamily {
    pub id: &'static str,
    pub label: &'static str,
    pub badge: &'static str,
}

/// Complete, data-driven specification for a single saturation style.
///
/// The DSP engine evaluates every field continuously — there is no hardcoded
/// per-style `match` statement. Adding a new style is purely adding data.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct StyleProfile {
    /// Stable persisted identifier (never rename).
    pub id: &'static str,
    /// Human-readable name displayed in selectors and automation.
    pub name: &'static str,
    /// Family id matching an entry in [`STYLE_FAMILIES`].
    pub family: &'static str,
    /// Concise sonic description for tooltips and docs.
    pub description: &'static str,

    // ── Core waveshaper transfer ─────────────────────────────────────────
    /// Transfer curve applied to the positive half-cycle.
    pub positive: SideShaper,
    /// Transfer curve applied to the negative half-cycle.
    pub negative: SideShaper,
    /// Minimum input drive multiplier (at `drive = 0.0`).
    pub drive_gain_min: f32,
    /// Maximum input drive multiplier (at `drive = 1.0`).
    pub drive_gain_max: f32,
    /// Operating-point bias offset scaled by drive (−1..1); yields even harmonics.
    pub asymmetry: f32,
    /// Per-side onset skew (−1..1); positive clips the positive peak earlier.
    pub skew: f32,
    /// Internal knee headroom multiplier (>1 delays clipping, <1 hits early).
    pub headroom: f32,
    /// Blend toward a hard brickwall ceiling (0..1).
    pub knee_hardness: f32,
    /// Class-B / starved crossover deadband around zero (0..1).
    pub crossover_deadband: f32,
    /// Number of cascaded nonlinear stages (1..=3).
    pub stages: u8,

    // ── Frequency emphasis & dynamic analog memory ───────────────────────
    /// Pre-shaper spectral tilt in dB (+ boosts highs into knee, − boosts lows).
    pub pre_tilt_db: f32,
    /// Post-shaper spectral tilt in dB (cabinet/tape de-emphasis or darkening).
    pub post_tilt_db: f32,
    /// Power-supply / tape compression sag depth (0..1).
    pub sag_amount: f32,
    /// Sag envelope recovery time in milliseconds.
    pub sag_ms: f32,
    /// Magnetic core / tape hysteresis memory coupling (0..1).
    pub hysteresis: f32,

    // ── Specialized nonlinear mechanisms (all 0.0 / off when unused) ────
    /// Wavefolder mix depth (0..1).
    pub fold_amount: f32,
    /// Wavefolder shape: 0.0 = smooth sinusoidal fold, 1.0 = sharp hard fold.
    pub fold_sharpness: f32,
    /// Rectification mix depth (0..1).
    pub rectify_amount: f32,
    /// Rectification mode blend: 0.0 = half-wave, 1.0 = full-wave.
    pub rectify_full: f32,
    /// Minimum quantization bit depth reached at `drive = 1.0` (`>= 24.0` disables).
    pub bit_depth_min: f32,
    /// Maximum sample-rate reduction divisor reached at `drive = 1.0` (`<= 1.0` disables).
    pub sr_div_max: f32,
    /// Allpass dispersion / smudge diffusion depth (0..1).
    pub smudge_amount: f32,
    /// Dispersive allpass feedback / smear density (0..0.85).
    pub smudge_feedback: f32,
    /// Voltage-starved breakdown sputter & dynamic collapse depth (0..1).
    pub breakdown_amount: f32,
    /// Destructive ring-modulator base carrier frequency in Hz (`0.0` disables).
    pub ring_mod_hz: f32,
    /// Destructive FX blend (ring-mod + nonlinear wave-mangle, 0..1).
    pub ring_mod_mix: f32,

    /// Nominal compensation bias in dB for loudness-matched auto-gain.
    pub auto_gain_bias_db: f32,
}

impl StyleProfile {
    /// Neutral baseline profile (transparent wire) so each entry below only
    /// states the characteristics that define its sound.
    pub const fn neutral() -> Self {
        Self {
            id: "neutral",
            name: "Neutral",
            family: "saturation",
            description: "Neutral baseline.",
            positive: SideShaper::Clean,
            negative: SideShaper::Clean,
            drive_gain_min: 1.0,
            drive_gain_max: 6.0,
            asymmetry: 0.0,
            skew: 0.0,
            headroom: 1.0,
            knee_hardness: 0.0,
            crossover_deadband: 0.0,
            stages: 1,
            pre_tilt_db: 0.0,
            post_tilt_db: 0.0,
            sag_amount: 0.0,
            sag_ms: 40.0,
            hysteresis: 0.0,
            fold_amount: 0.0,
            fold_sharpness: 0.0,
            rectify_amount: 0.0,
            rectify_full: 0.0,
            bit_depth_min: 24.0,
            sr_div_max: 1.0,
            smudge_amount: 0.0,
            smudge_feedback: 0.0,
            breakdown_amount: 0.0,
            ring_mod_hz: 0.0,
            ring_mod_mix: 0.0,
            auto_gain_bias_db: 0.0,
        }
    }
}

/// The twelve style families, ordered from classic analog warmth to creative FX.
pub static STYLE_FAMILIES: &[StyleFamily] = &[
    StyleFamily {
        id: "tube",
        label: "Tube",
        badge: "TUBE",
    },
    StyleFamily {
        id: "tape",
        label: "Tape",
        badge: "TAPE",
    },
    StyleFamily {
        id: "amp",
        label: "Amp",
        badge: "AMP",
    },
    StyleFamily {
        id: "transformer",
        label: "Transformer",
        badge: "XFMR",
    },
    StyleFamily {
        id: "saturation",
        label: "Saturation",
        badge: "SAT",
    },
    StyleFamily {
        id: "clipping",
        label: "Clipping",
        badge: "CLIP",
    },
    StyleFamily {
        id: "foldback",
        label: "Foldback",
        badge: "FOLD",
    },
    StyleFamily {
        id: "rectify",
        label: "Rectify",
        badge: "RECT",
    },
    StyleFamily {
        id: "digital",
        label: "Bitcrush",
        badge: "CRUSH",
    },
    StyleFamily {
        id: "smudge",
        label: "Smudge",
        badge: "SMDG",
    },
    StyleFamily {
        id: "breakdown",
        label: "Breakdown",
        badge: "BRKD",
    },
    StyleFamily {
        id: "destroy",
        label: "Destroy",
        badge: "DSTR",
    },
];

/// Native profiles in persisted order. Append new styles to preserve saved selections.
pub static STYLES: &[StyleProfile; STYLE_COUNT] = &[
    // ── 1. Tube (5 styles) ───────────────────────────────────────────────
    StyleProfile {
        id: "clean_tube",
        name: "Clean Tube",
        family: "tube",
        description: "High-headroom Class-A triode polish with delicate second-harmonic sheen.",
        positive: SideShaper::Tube,
        negative: SideShaper::Clean,
        drive_gain_min: 1.0,
        drive_gain_max: 5.5,
        asymmetry: 0.14,
        skew: 0.18,
        headroom: 2.2,
        sag_amount: 0.12,
        sag_ms: 28.0,
        pre_tilt_db: 0.8,
        post_tilt_db: -0.4,
        ..StyleProfile::neutral()
    },
    StyleProfile {
        id: "warm_tube",
        name: "Warm Tube",
        family: "tube",
        description: "Rich single-ended triode warmth with pronounced even harmonics and gentle bloom.",
        positive: SideShaper::Tube,
        negative: SideShaper::OpAmp,
        drive_gain_min: 1.0,
        drive_gain_max: 9.5,
        asymmetry: 0.24,
        skew: 0.34,
        headroom: 1.55,
        sag_amount: 0.32,
        sag_ms: 24.0,
        pre_tilt_db: -0.8,
        post_tilt_db: -0.6,
        ..StyleProfile::neutral()
    },
    StyleProfile {
        id: "gentle_tube",
        name: "Gentle Tube",
        family: "tube",
        description: "Subtle mastering-grade valve roundness that thickens vocals and buses.",
        positive: SideShaper::Tube,
        negative: SideShaper::Transformer,
        drive_gain_min: 1.0,
        drive_gain_max: 6.5,
        asymmetry: 0.18,
        skew: 0.22,
        headroom: 1.9,
        sag_amount: 0.20,
        sag_ms: 45.0,
        ..StyleProfile::neutral()
    },
    StyleProfile {
        id: "smooth_tube",
        name: "Smooth Tube",
        family: "tube",
        description: "Creamy dual-triode compression with silky upper mids and rounded peaks.",
        positive: SideShaper::Tube,
        negative: SideShaper::Tube,
        drive_gain_min: 1.0,
        drive_gain_max: 11.0,
        asymmetry: 0.16,
        skew: 0.26,
        headroom: 1.4,
        stages: 2,
        sag_amount: 0.42,
        sag_ms: 35.0,
        pre_tilt_db: 1.2,
        post_tilt_db: -1.8,
        ..StyleProfile::neutral()
    },
    StyleProfile {
        id: "heavy_tube",
        name: "Heavy Tube",
        family: "tube",
        description: "Overdriven pentode-into-triode cascade with dense harmonic grind and sag.",
        positive: SideShaper::Tube,
        negative: SideShaper::Diode,
        drive_gain_min: 1.2,
        drive_gain_max: 20.0,
        asymmetry: 0.28,
        skew: 0.38,
        headroom: 0.95,
        knee_hardness: 0.22,
        stages: 2,
        sag_amount: 0.50,
        sag_ms: 18.0,
        pre_tilt_db: 1.0,
        post_tilt_db: -2.0,
        ..StyleProfile::neutral()
    },
    // ── 2. Tape (3 styles) ───────────────────────────────────────────────
    StyleProfile {
        id: "clean_tape",
        name: "Clean Tape",
        family: "tape",
        description: "30 ips studio mastering tape: subtle third harmonic and transient polish.",
        positive: SideShaper::Transformer,
        negative: SideShaper::Transformer,
        drive_gain_min: 1.0,
        drive_gain_max: 5.5,
        asymmetry: 0.03,
        skew: 0.05,
        headroom: 1.65,
        sag_amount: 0.20,
        sag_ms: 95.0,
        hysteresis: 0.25,
        pre_tilt_db: 2.8,
        post_tilt_db: -2.4,
        ..StyleProfile::neutral()
    },
    StyleProfile {
        id: "warm_tape",
        name: "Warm Tape",
        family: "tape",
        description: "15 ips 2-inch analog tape pushed hot: gluey compression and smooth highs.",
        positive: SideShaper::Transformer,
        negative: SideShaper::Transformer,
        drive_gain_min: 1.0,
        drive_gain_max: 10.5,
        asymmetry: 0.08,
        skew: 0.12,
        headroom: 1.15,
        sag_amount: 0.42,
        sag_ms: 78.0,
        hysteresis: 0.45,
        pre_tilt_db: 4.0,
        post_tilt_db: -3.5,
        ..StyleProfile::neutral()
    },
    StyleProfile {
        id: "old_tape",
        name: "Old Tape",
        family: "tape",
        description: "Worn 7.5 ips cassette/reel saturation with heavy hysteresis and dark top end.",
        positive: SideShaper::Transformer,
        negative: SideShaper::Tube,
        drive_gain_min: 1.1,
        drive_gain_max: 14.0,
        asymmetry: 0.16,
        skew: 0.20,
        headroom: 0.85,
        stages: 2,
        sag_amount: 0.58,
        sag_ms: 110.0,
        hysteresis: 0.70,
        pre_tilt_db: 4.5,
        post_tilt_db: -6.0,
        ..StyleProfile::neutral()
    },
    // ── 3. Amp (4 styles) ────────────────────────────────────────────────
    StyleProfile {
        id: "clean_amp",
        name: "Clean Amp",
        family: "amp",
        description: "Edge-of-breakup boutique combo amp with crisp pick articulation.",
        positive: SideShaper::Tube,
        negative: SideShaper::OpAmp,
        drive_gain_min: 1.0,
        drive_gain_max: 8.5,
        asymmetry: 0.12,
        skew: 0.15,
        headroom: 1.5,
        knee_hardness: 0.12,
        sag_amount: 0.18,
        sag_ms: 32.0,
        pre_tilt_db: 2.0,
        post_tilt_db: -1.5,
        ..StyleProfile::neutral()
    },
    StyleProfile {
        id: "crunchy_amp",
        name: "Crunchy Amp",
        family: "amp",
        description: "British EL34 crunch: aggressive midrange harmonics and punchy attack.",
        positive: SideShaper::Diode,
        negative: SideShaper::Tube,
        drive_gain_min: 1.2,
        drive_gain_max: 18.0,
        asymmetry: 0.20,
        skew: 0.24,
        headroom: 1.0,
        knee_hardness: 0.30,
        stages: 2,
        sag_amount: 0.30,
        sag_ms: 22.0,
        pre_tilt_db: 2.8,
        post_tilt_db: -3.2,
        ..StyleProfile::neutral()
    },
    StyleProfile {
        id: "breakup_amp",
        name: "Breakup Amp",
        family: "amp",
        description: "Cranked tweed-style power-stage breakup with asymmetric sag and touch grit.",
        positive: SideShaper::Tube,
        negative: SideShaper::Hard,
        drive_gain_min: 1.1,
        drive_gain_max: 15.0,
        asymmetry: 0.26,
        skew: 0.30,
        headroom: 1.05,
        knee_hardness: 0.25,
        crossover_deadband: 0.06,
        stages: 2,
        sag_amount: 0.48,
        sag_ms: 16.0,
        pre_tilt_db: 1.5,
        post_tilt_db: -2.8,
        ..StyleProfile::neutral()
    },
    StyleProfile {
        id: "heavy_amp",
        name: "Heavy Amp",
        family: "amp",
        description: "High-gain three-stage stack distortion with tight low end and singing sustain.",
        positive: SideShaper::Diode,
        negative: SideShaper::Hard,
        drive_gain_min: 1.5,
        drive_gain_max: 32.0,
        asymmetry: 0.18,
        skew: 0.20,
        headroom: 0.75,
        knee_hardness: 0.45,
        stages: 3,
        sag_amount: 0.35,
        sag_ms: 14.0,
        pre_tilt_db: 3.5,
        post_tilt_db: -4.5,
        ..StyleProfile::neutral()
    },
    // ── 4. Transformer (3 styles) ────────────────────────────────────────
    StyleProfile {
        id: "subtle_transformer",
        name: "Subtle Transformer",
        family: "transformer",
        description: "Clean nickel-core input iron adding subtle low-frequency weight and focus.",
        positive: SideShaper::Transformer,
        negative: SideShaper::Transformer,
        drive_gain_min: 1.0,
        drive_gain_max: 5.0,
        asymmetry: 0.05,
        skew: 0.08,
        headroom: 1.75,
        sag_amount: 0.18,
        sag_ms: 130.0,
        hysteresis: 0.35,
        pre_tilt_db: -3.5,
        post_tilt_db: 2.8,
        ..StyleProfile::neutral()
    },
    StyleProfile {
        id: "warm_transformer",
        name: "Warm Transformer",
        family: "transformer",
        description: "Vintage steel-core console transformer blooming lows with rich core hysteresis.",
        positive: SideShaper::Transformer,
        negative: SideShaper::Tube,
        drive_gain_min: 1.0,
        drive_gain_max: 9.5,
        asymmetry: 0.12,
        skew: 0.16,
        headroom: 1.15,
        sag_amount: 0.38,
        sag_ms: 145.0,
        hysteresis: 0.62,
        pre_tilt_db: -5.2,
        post_tilt_db: 3.5,
        ..StyleProfile::neutral()
    },
    StyleProfile {
        id: "gentle_transformer",
        name: "Gentle Transformer",
        family: "transformer",
        description: "Balanced studio output transformer with smooth magnetic rounding.",
        positive: SideShaper::Transformer,
        negative: SideShaper::OpAmp,
        drive_gain_min: 1.0,
        drive_gain_max: 7.0,
        asymmetry: 0.08,
        skew: 0.10,
        headroom: 1.4,
        sag_amount: 0.28,
        sag_ms: 120.0,
        hysteresis: 0.48,
        pre_tilt_db: -4.2,
        post_tilt_db: 3.2,
        ..StyleProfile::neutral()
    },
    // ── 5. Saturation (3 styles) ─────────────────────────────────────────
    StyleProfile {
        id: "gentle_saturation",
        name: "Gentle Saturation",
        family: "saturation",
        description: "Clean, even-handed harmonic enhancement for subtle mix sheen.",
        positive: SideShaper::OpAmp,
        negative: SideShaper::OpAmp,
        drive_gain_min: 1.0,
        drive_gain_max: 6.0,
        asymmetry: 0.04,
        skew: 0.06,
        headroom: 1.7,
        sag_amount: 0.10,
        sag_ms: 50.0,
        ..StyleProfile::neutral()
    },
    StyleProfile {
        id: "warm_saturation",
        name: "Warm Saturation",
        family: "saturation",
        description: "Musical analog-style saturation combining soft compression and rich density.",
        positive: SideShaper::Tube,
        negative: SideShaper::OpAmp,
        drive_gain_min: 1.0,
        drive_gain_max: 11.0,
        asymmetry: 0.15,
        skew: 0.18,
        headroom: 1.25,
        sag_amount: 0.28,
        sag_ms: 42.0,
        hysteresis: 0.18,
        pre_tilt_db: -1.0,
        post_tilt_db: -0.5,
        ..StyleProfile::neutral()
    },
    StyleProfile {
        id: "heavy_saturation",
        name: "Heavy Saturation",
        family: "saturation",
        description: "Dense full-bodied overdrive saturating aggressively while staying musical.",
        positive: SideShaper::Diode,
        negative: SideShaper::OpAmp,
        drive_gain_min: 1.2,
        drive_gain_max: 22.0,
        asymmetry: 0.14,
        skew: 0.22,
        headroom: 0.85,
        knee_hardness: 0.32,
        stages: 2,
        sag_amount: 0.34,
        sag_ms: 28.0,
        pre_tilt_db: 0.5,
        post_tilt_db: -1.2,
        ..StyleProfile::neutral()
    },
    // ── 6. Clipping (2 styles) ───────────────────────────────────────────
    StyleProfile {
        id: "soft_clip",
        name: "Soft Clip",
        family: "clipping",
        description: "Symmetric soft-knee clipper for transparent loudness and drum punch.",
        positive: SideShaper::OpAmp,
        negative: SideShaper::OpAmp,
        drive_gain_min: 1.0,
        drive_gain_max: 10.0,
        headroom: 1.05,
        knee_hardness: 0.42,
        ..StyleProfile::neutral()
    },
    StyleProfile {
        id: "hard_clip",
        name: "Hard Clip",
        family: "clipping",
        description: "Precision brickwall hard clipper with sharp transient shaving and odd harmonics.",
        positive: SideShaper::Hard,
        negative: SideShaper::Hard,
        drive_gain_min: 1.0,
        drive_gain_max: 12.0,
        headroom: 0.95,
        knee_hardness: 1.0,
        ..StyleProfile::neutral()
    },
    // ── 7. Foldback (2 styles) ───────────────────────────────────────────
    StyleProfile {
        id: "foldback",
        name: "Foldback",
        family: "foldback",
        description: "West-coast sinusoidal wavefolder producing rich metallic overtone sweeps.",
        positive: SideShaper::OpAmp,
        negative: SideShaper::OpAmp,
        drive_gain_min: 1.0,
        drive_gain_max: 10.0,
        headroom: 1.0,
        fold_amount: 0.92,
        fold_sharpness: 0.0,
        ..StyleProfile::neutral()
    },
    StyleProfile {
        id: "hard_fold",
        name: "Hard Fold",
        family: "foldback",
        description: "Sharp triangular wavefolder creating aggressive synth-like harmonic folds.",
        positive: SideShaper::Hard,
        negative: SideShaper::Hard,
        drive_gain_min: 1.0,
        drive_gain_max: 12.0,
        headroom: 0.95,
        fold_amount: 0.95,
        fold_sharpness: 0.90,
        ..StyleProfile::neutral()
    },
    // ── 8. Rectify (2 styles) ────────────────────────────────────────────
    StyleProfile {
        id: "half_rectify",
        name: "Half Rectify",
        family: "rectify",
        description: "Half-wave diode rectifier emphasizing strong even harmonics and gritty buzz.",
        positive: SideShaper::Diode,
        negative: SideShaper::Diode,
        drive_gain_min: 1.0,
        drive_gain_max: 4.5,
        headroom: 1.8,
        rectify_amount: 0.92,
        rectify_full: 0.0,
        ..StyleProfile::neutral()
    },
    StyleProfile {
        id: "full_rectify",
        name: "Full Rectify",
        family: "rectify",
        description: "Full-wave precision rectifier producing octave-up frequency doubling.",
        positive: SideShaper::Diode,
        negative: SideShaper::Diode,
        drive_gain_min: 1.0,
        drive_gain_max: 8.0,
        headroom: 1.2,
        rectify_amount: 0.92,
        rectify_full: 1.0,
        ..StyleProfile::neutral()
    },
    // ── 9. Digital / Bitcrush (1 style) ──────────────────────────────────
    StyleProfile {
        id: "bitcrush",
        name: "Bitcrush",
        family: "digital",
        description: "Combined bit-depth quantization and sample-rate reduction scaled by drive.",
        positive: SideShaper::Hard,
        negative: SideShaper::Hard,
        drive_gain_min: 1.0,
        drive_gain_max: 4.0,
        headroom: 1.0,
        knee_hardness: 0.8,
        bit_depth_min: 2.5,
        sr_div_max: 24.0,
        ..StyleProfile::neutral()
    },
    // ── 10. Smudge / Diffuse (1 style) ───────────────────────────────────
    StyleProfile {
        id: "smudge",
        name: "Smudge",
        family: "smudge",
        description: "Dispersive allpass phase-smear and warm saturation that blurs sharp transients.",
        positive: SideShaper::Tube,
        negative: SideShaper::Transformer,
        drive_gain_min: 1.0,
        drive_gain_max: 9.0,
        asymmetry: 0.10,
        headroom: 1.25,
        smudge_amount: 0.90,
        smudge_feedback: 0.72,
        pre_tilt_db: 1.0,
        post_tilt_db: -1.5,
        ..StyleProfile::neutral()
    },
    // ── 11. Breakdown (1 style) ──────────────────────────────────────────
    StyleProfile {
        id: "breakdown",
        name: "Breakdown",
        family: "breakdown",
        description: "Voltage-starved sputter, gating collapse, and chaotic dying-battery fuzz.",
        positive: SideShaper::Hard,
        negative: SideShaper::Diode,
        drive_gain_min: 1.2,
        drive_gain_max: 24.0,
        asymmetry: 0.32,
        skew: 0.35,
        headroom: 0.75,
        knee_hardness: 0.55,
        crossover_deadband: 0.28,
        stages: 2,
        sag_amount: 0.75,
        sag_ms: 9.0,
        breakdown_amount: 0.85,
        ..StyleProfile::neutral()
    },
    // ── 12. Destroy (1 style) ────────────────────────────────────────────
    StyleProfile {
        id: "destroy",
        name: "Destroy",
        family: "destroy",
        description: "Destructive ring-modulation, wavefolding, and digital decimation FX.",
        positive: SideShaper::Hard,
        negative: SideShaper::Hard,
        drive_gain_min: 1.2,
        drive_gain_max: 18.0,
        headroom: 0.85,
        knee_hardness: 0.85,
        fold_amount: 0.55,
        fold_sharpness: 0.75,
        bit_depth_min: 4.0,
        sr_div_max: 12.0,
        ring_mod_hz: 185.0,
        ring_mod_mix: 0.65,
        ..StyleProfile::neutral()
    },
    // Fitted to H1–H8 at two levels and three drives. Keep the original
    // 28 positions intact, including the original Warm Tape and tube curves.
    StyleProfile {
        id: "subtle_tube",
        name: "Subtle Tube",
        family: "tube",
        description: "Wide headroom with a soft asymmetric knee at high drive.",
        positive: SideShaper::OpAmp,
        negative: SideShaper::OpAmp,
        drive_gain_max: 6.855,
        headroom: 2.897,
        asymmetry: 0.320,
        skew: 0.102,
        knee_hardness: 0.464,
        stages: 1,
        ..StyleProfile::neutral()
    },
    StyleProfile {
        id: "clear_tube",
        name: "Clear Tube",
        family: "tube",
        description: "Rounded peaks with a gentle blend of even and odd harmonics.",
        positive: SideShaper::Tube,
        negative: SideShaper::Tube,
        drive_gain_max: 9.766,
        headroom: 3.871,
        asymmetry: 0.075,
        skew: 0.254,
        knee_hardness: 0.059,
        stages: 1,
        ..StyleProfile::neutral()
    },
    StyleProfile {
        id: "studio_tape",
        name: "Studio Tape",
        family: "tape",
        description: "Symmetric, odd-harmonic compression with a firm ceiling.",
        positive: SideShaper::OpAmp,
        negative: SideShaper::OpAmp,
        drive_gain_max: 11.108,
        headroom: 0.874,
        asymmetry: 0.000,
        skew: 0.000,
        knee_hardness: 0.140,
        stages: 1,
        ..StyleProfile::neutral()
    },
    StyleProfile {
        id: "tweed_amp",
        name: "Tweed Amp",
        family: "amp",
        description: "Asymmetric breakup that moves from second to third harmonic as the input rises.",
        positive: SideShaper::OpAmp,
        negative: SideShaper::Tube,
        drive_gain_max: 46.660,
        headroom: 0.900,
        asymmetry: 0.287,
        skew: 0.132,
        knee_hardness: 0.488,
        stages: 1,
        ..StyleProfile::neutral()
    },
    StyleProfile {
        id: "british_rock_amp",
        name: "British Rock Amp",
        family: "amp",
        description: "Three tight stages with early limiting and strong odd harmonics.",
        positive: SideShaper::OpAmp,
        negative: SideShaper::OpAmp,
        drive_gain_min: 2.25,
        drive_gain_max: 108.797,
        headroom: 0.646,
        asymmetry: 0.108,
        skew: 0.308,
        knee_hardness: 0.190,
        stages: 3,
        ..StyleProfile::neutral()
    },
    StyleProfile {
        id: "crunch_stack",
        name: "Crunch Stack",
        family: "amp",
        description: "Two skewed diode stages with a pronounced third harmonic.",
        positive: SideShaper::Diode,
        negative: SideShaper::Diode,
        drive_gain_max: 28.488,
        headroom: 0.816,
        asymmetry: 0.031,
        skew: 0.297,
        knee_hardness: 0.170,
        stages: 2,
        ..StyleProfile::neutral()
    },
    StyleProfile {
        id: "lead_amp",
        name: "Lead Amp",
        family: "amp",
        description: "Three rounded tube stages that compress loud notes smoothly.",
        positive: SideShaper::Tube,
        negative: SideShaper::Tube,
        drive_gain_max: 49.955,
        headroom: 1.641,
        asymmetry: 0.120,
        skew: 0.148,
        knee_hardness: 0.292,
        stages: 3,
        ..StyleProfile::neutral()
    },
    StyleProfile {
        id: "screaming_amp",
        name: "Screaming Amp",
        family: "amp",
        description: "A hard positive rail against a soft negative knee for aggressive sustain.",
        positive: SideShaper::Hard,
        negative: SideShaper::Tube,
        drive_gain_max: 52.093,
        headroom: 0.865,
        asymmetry: 0.231,
        skew: 0.025,
        knee_hardness: 0.255,
        stages: 3,
        ..StyleProfile::neutral()
    },
    StyleProfile {
        id: "power_amp",
        name: "Power Amp",
        family: "amp",
        description: "Three transformer stages with a steep transition into clipping.",
        positive: SideShaper::Transformer,
        negative: SideShaper::Transformer,
        drive_gain_max: 44.688,
        headroom: 1.208,
        asymmetry: 0.026,
        skew: 0.295,
        knee_hardness: 0.563,
        stages: 3,
        ..StyleProfile::neutral()
    },
    StyleProfile {
        id: "clear_iron",
        name: "Clear Iron",
        family: "transformer",
        description: "Clean at nominal input levels with a symmetric ceiling on hot peaks.",
        positive: SideShaper::Hard,
        negative: SideShaper::Hard,
        drive_gain_max: 1.123,
        headroom: 0.536,
        asymmetry: 0.000,
        skew: 0.000,
        knee_hardness: 0.0,
        stages: 1,
        ..StyleProfile::neutral()
    },
    StyleProfile {
        id: "punch_tape",
        name: "Punch Tape",
        family: "tape",
        description: "Soft tape compression with a parallel path that follows the attack.",
        ..StyleProfile::neutral()
    },
];

/// Look up a style by its stable id.
#[must_use]
pub fn style_by_id(id: &str) -> Option<&'static StyleProfile> {
    STYLES.iter().find(|s| s.id == id)
}

/// Look up a style's index in [`STYLES`] by its stable id.
#[must_use]
pub fn style_index(id: &str) -> Option<usize> {
    STYLES.iter().position(|s| s.id == id)
}

/// Fetch a style by index, clamped to the valid range.
#[must_use]
pub fn style_at(index: usize) -> &'static StyleProfile {
    &STYLES[index.min(STYLE_COUNT - 1)]
}

/// Look up a family by id.
#[must_use]
pub fn family_by_id(id: &str) -> Option<&'static StyleFamily> {
    STYLE_FAMILIES.iter().find(|f| f.id == id)
}
