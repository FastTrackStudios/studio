//! Kontakt's Saturation insert (FX kind 6): Enhanced mode (saved algorithm 2)
//! and Classic (algorithm 0, [`Classic`]).
//!
//! Ported from KONTRA (FastTrackStudios/kontra, Apache-2.0, © DerpcatMusic and
//! contributors; Enhanced @ 0d1abd138, Classic @ 2928f5687,
//! `crates/format/kontakt/src/laws/saturation.rs` and `crates/dsp/drive`),
//! changed: free functions over its `Curve`. Decoded there from
//! Kontakt 8.7.1 (macOS arm64): `BParFX::SetObj` stores the saved shape's table
//! position `(clamp(shape) + 1)/2·127`; `BEffectShaper::ProcessIntEnhanced`
//! (0x6129bc) reads `[drive, makeup, wet]` from three 128-entry tables there
//! (`tableDriveAmount` 0x8d21b30, `tableDriveGainCorrection` 0x8d21f30,
//! `tableDriveMix` 0x8d21d30), linear between rows, and runs per sample at the
//! base rate `u = clamp(drive·x, ±8)`, `x + wet·(makeup·u·(1 − |u|/16) − x)`.
//! The tables are Kontakt's, carried bit for bit — engine law, not library data.

/// One row per table position: `[drive, makeup, wet]`.
pub const ENHANCED: [[f32; 3]; 128] = [
    [1.0, 1.0, 0.0],
    [1.036921, 0.969539, 0.314961],
    [1.075206, 0.938601, 0.629921],
    [1.114904, 0.908834, 0.944882],
    [1.156067, 0.880057, 1.0],
    [1.198751, 0.852423, 1.0],
    [1.24301, 0.825859, 1.0],
    [1.288904, 0.800213, 1.0],
    [1.336492, 0.775505, 1.0],
    [1.385836, 0.751686, 1.0],
    [1.437003, 0.728683, 1.0],
    [1.490059, 0.70654, 1.0],
    [1.545074, 0.685156, 1.0],
    [1.60212, 0.664549, 1.0],
    [1.661272, 0.644695, 1.0],
    [1.722609, 0.625507, 1.0],
    [1.786209, 0.607042, 1.0],
    [1.852159, 0.589232, 1.0],
    [1.920543, 0.572036, 1.0],
    [1.991451, 0.555476, 1.0],
    [2.064978, 0.539502, 1.0],
    [2.14122, 0.524088, 1.0],
    [2.220276, 0.509258, 1.0],
    [2.302252, 0.49491, 1.0],
    [2.387254, 0.481172, 1.0],
    [2.475394, 0.468012, 1.0],
    [2.566789, 0.455358, 1.0],
    [2.661558, 0.44315, 1.0],
    [2.759826, 0.431377, 1.0],
    [2.861722, 0.420034, 1.0],
    [2.96738, 0.40911, 1.0],
    [3.07694, 0.398566, 1.0],
    [3.190544, 0.388426, 1.0],
    [3.308343, 0.378636, 1.0],
    [3.430491, 0.369217, 1.0],
    [3.557149, 0.360167, 1.0],
    [3.688483, 0.351604, 1.0],
    [3.824667, 0.343374, 1.0],
    [3.965878, 0.335454, 1.0],
    [4.112303, 0.327823, 1.0],
    [4.264135, 0.320495, 1.0],
    [4.421572, 0.313441, 1.0],
    [4.584822, 0.306662, 1.0],
    [4.754099, 0.300195, 1.0],
    [4.929626, 0.294142, 1.0],
    [5.111634, 0.288355, 1.0],
    [5.300362, 0.28281, 1.0],
    [5.496058, 0.277498, 1.0],
    [5.698979, 0.272426, 1.0],
    [5.909393, 0.267611, 1.0],
    [6.127575, 0.263214, 1.0],
    [6.353813, 0.259073, 1.0],
    [6.588404, 0.255151, 1.0],
    [6.831656, 0.251473, 1.0],
    [7.083889, 0.24802, 1.0],
    [7.345435, 0.245074, 1.0],
    [7.616638, 0.242382, 1.0],
    [7.897853, 0.239956, 1.0],
    [8.189452, 0.237728, 1.0],
    [8.491817, 0.235578, 1.0],
    [8.805346, 0.233397, 1.0],
    [9.130449, 0.231137, 1.0],
    [9.467557, 0.228805, 1.0],
    [9.817111, 0.226539, 1.0],
    [10.179571, 0.224194, 1.0],
    [10.555413, 0.221758, 1.0],
    [10.945132, 0.219399, 1.0],
    [11.34924, 0.216991, 1.0],
    [11.768269, 0.214502, 1.0],
    [12.202767, 0.212104, 1.0],
    [12.653309, 0.209645, 1.0],
    [13.120484, 0.207171, 1.0],
    [13.604909, 0.204775, 1.0],
    [14.10722, 0.202295, 1.0],
    [14.628076, 0.199959, 1.0],
    [15.168162, 0.197568, 1.0],
    [15.728189, 0.195283, 1.0],
    [16.308893, 0.193014, 1.0],
    [16.91104, 0.190801, 1.0],
    [17.535416, 0.188601, 1.0],
    [18.182844, 0.186421, 1.0],
    [18.854177, 0.184207, 1.0],
    [19.550297, 0.182071, 1.0],
    [20.27212, 0.17992, 1.0],
    [21.02059, 0.17783, 1.0],
    [21.796698, 0.175804, 1.0],
    [22.601458, 0.173807, 1.0],
    [23.435932, 0.171906, 1.0],
    [24.301216, 0.170105, 1.0],
    [25.198446, 0.168379, 1.0],
    [26.128805, 0.166728, 1.0],
    [27.093513, 0.165105, 1.0],
    [28.09384, 0.16353, 1.0],
    [29.131098, 0.162015, 1.0],
    [30.206656, 0.160566, 1.0],
    [31.321922, 0.159194, 1.0],
    [32.478367, 0.157913, 1.0],
    [33.67751, 0.156737, 1.0],
    [34.92092, 0.155635, 1.0],
    [36.210247, 0.154575, 1.0],
    [37.547173, 0.153572, 1.0],
    [38.933464, 0.152639, 1.0],
    [40.370945, 0.151776, 1.0],
    [41.86149, 0.151006, 1.0],
    [43.407066, 0.150307, 1.0],
    [45.00971, 0.149655, 1.0],
    [46.671524, 0.149051, 1.0],
    [48.394695, 0.148503, 1.0],
    [50.181488, 0.14802, 1.0],
    [52.03425, 0.147598, 1.0],
    [53.955418, 0.147211, 1.0],
    [55.94752, 0.146864, 1.0],
    [58.013172, 0.146558, 1.0],
    [60.15509, 0.146302, 1.0],
    [62.37609, 0.146075, 1.0],
    [64.67909, 0.145873, 1.0],
    [67.06712, 0.145704, 1.0],
    [69.54333, 0.145562, 1.0],
    [72.110954, 0.145439, 1.0],
    [74.773384, 0.145335, 1.0],
    [77.5341, 0.145251, 1.0],
    [80.39676, 0.14518, 1.0],
    [83.36511, 0.145122, 1.0],
    [86.443054, 0.145076, 1.0],
    [89.634636, 0.145038, 1.0],
    [92.94406, 0.145007, 1.0],
    [96.37567, 0.144984, 1.0],
    [99.93398, 0.144965, 1.0],
];

/// `[drive, makeup, wet]` at a saved shape (−1..=1), linear between rows.
#[must_use]
pub fn enhanced_at(shape: f32) -> [f32; 3] {
    let last = ENHANCED.len() - 1;
    if shape.is_nan() {
        return [1.0, 1.0, 0.0];
    }
    let at = (shape.clamp(-1.0, 1.0) + 1.0) * 0.5 * last as f32;
    let i = (at as usize).min(last - 1);
    let f = at - i as f32;
    let (a, b) = (ENHANCED[i], ENHANCED[i + 1]);
    std::array::from_fn(|n| (b[n] - a[n]) * f + a[n])
}

/// One sample through Enhanced at `[drive, makeup, wet]`.
#[inline]
#[must_use]
pub fn enhanced(x: f32, [drive, makeup, wet]: [f32; 3]) -> f32 {
    let u = (drive * x).clamp(-8.0, 8.0);
    wet * (makeup * u * (1.0 - u.abs() * 0.0625) - x) + x
}

/// Kontakt's Saturation in Classic mode (`BEffectShaper::Process`, 8.7.1
/// arm64 0x612338): a memoryless per-sample polynomial at the base rate, no
/// tables, no oversampling, no smoothing. The saved shape `s` (−1..=1) picks
/// it: below 0 a cubic expansion `(x² + q)·x/(1 + q)`; above, the soft clip
/// `2|x| − x²` blended in up to `s = 0.25` and driven by `4s` beyond (and
/// held at full). Identity when `|s| ≤ 1e-4` or `(s/2 + 1/2)·8` is within
/// (3.999, 4.0001).
///
/// Ported from KONTRA (`crates/dsp/drive/src/shaper.rs` `Curve::Saturation`
/// @ 2928f5687); Damage PUNISH vs Kontakt −16.5 → −18.3 dB, lag +2 → −1 frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Classic {
    Identity,
    Expand { q: f32 },
    Clip { amount: f32 },
}

impl Classic {
    /// The curve of a saved shape.
    #[must_use]
    pub fn new(shape: f32) -> Self {
        let s0 = (shape * 0.5 + 0.5) * 8.0;
        if shape.abs() <= 1e-4 || shape.is_nan() || (s0 > 3.999 && f64::from(s0) < 4.0001) {
            Self::Identity
        } else if shape < 0.0 {
            Self::Expand {
                q: 0.975 * (4.0 + 4.0 * shape.max(-1.0)) + 0.1,
            }
        } else {
            Self::Clip {
                amount: 4.0 * shape.min(1.0),
            }
        }
    }

    /// One sample through the curve.
    #[inline]
    #[must_use]
    pub fn apply(self, x: f32) -> f32 {
        match self {
            Self::Identity => x,
            Self::Expand { q } => (x * x + q) * x / (1.0 + q),
            Self::Clip { amount } => {
                let m = (if amount >= 1.0 { amount * x } else { x }).abs().min(1.0);
                let bent = (2.0 * m - m * m).copysign(x);
                if amount >= 1.0 { bent } else { (1.0 - amount) * x + amount * bent }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The polynomial's three branches and its identity window, as KONTRA's
    /// `Curve::Saturation` (2928f5687) has them.
    #[test]
    fn classic_is_the_soft_polynomial_with_its_identity_window() {
        // identity: no shape, or s0 at 4
        assert_eq!(Classic::new(0.0), Classic::Identity);
        assert_eq!(Classic::new(0.000_05), Classic::Identity);
        assert_eq!(Classic::new(f32::NAN), Classic::Identity);
        assert!((Classic::new(0.3).apply(0.3) - (2.0 * 0.36 - 0.36 * 0.36)).abs() < 1e-6);
        // below 0: the cubic expansion, q 0.1 at −1 (an odd curve)
        let e = Classic::new(-1.0);
        assert!((e.apply(0.5) - (0.25 + 0.1) * 0.5 / 1.1).abs() < 1e-7);
        assert_eq!(e.apply(-0.5), -e.apply(0.5));
        assert_eq!(e.apply(1.0), 1.0);
        // up to 0.25 the clip blends in: half of it at 0.125
        let half = Classic::new(0.125).apply(0.5);
        assert!((half - (0.5 * 0.5 + 0.5 * 0.75)).abs() < 1e-6, "{half}");
        // beyond, driven and held at full
        let full = Classic::new(1.0);
        assert!((full.apply(0.1) - (2.0 * 0.4 - 0.16)).abs() < 1e-6);
        assert_eq!(full.apply(0.9), 1.0);
        assert_eq!(full.apply(-0.9), -1.0);
    }

    #[test]
    fn the_table_ends_and_the_drive_law() {
        assert_eq!(ENHANCED[0], [1.0, 1.0, 0.0]);
        for (i, r) in ENHANCED.iter().enumerate() {
            let law = 100f32.powf(i as f32 / 127.0);
            assert!((r[0] / law - 1.0).abs() < 0.001, "{i}: {} vs {law}", r[0]);
        }
        // shape −1 is position 0: no drive, dry
        assert_eq!(enhanced(0.5, enhanced_at(-1.0)), 0.5);
    }
}
