use comp::CompressionStyle;

use crate::comp::components::{AdaptiveEnvelope, DynamicsCurve, DynamicsMode, GainComputer};
use crate::comp::styles::style_spec;

#[test]
fn downward_soft_knee_is_continuous_monotonic_and_never_boosts() {
    for knee in [0.0, 2.0, 12.0, 30.0] {
        let curve = DynamicsCurve {
            mode: DynamicsMode::DownwardComp,
            threshold_db: -18.0,
            ratio: 4.0,
            knee_db: knee,
            range_db: 60.0,
            ..DynamicsCurve::default()
        };
        let mut previous = 0.0;
        for i in 0..10_001 {
            let level = -60.0 + f64::from(i) * 0.01;
            let reduction_db = curve.reduction_db(level);
            assert!(reduction_db.is_finite() && reduction_db >= 0.0);
            assert!(reduction_db + 1e-12 >= previous);
            previous = reduction_db;
        }
        assert!(curve.reduction_db(-18.0).is_finite());
        for boundary in [-18.0 - knee * 0.5, -18.0 + knee * 0.5] {
            assert!((curve.reduction_db(boundary - 1e-6) - curve.reduction_db(boundary + 1e-6)).abs() < 1e-5);
        }
    }
}

#[test]
fn all_12_style_time_scales_keep_poles_inside_the_unit_circle() {
    for sr in [8_000.0, 48_000.0, 192_000.0] {
        let mut env = AdaptiveEnvelope::new(sr, 1.0, 100.0);
        for style in CompressionStyle::ALL {
            let spec = style_spec(style);
            for ms in [0.05, 1.0, 100.0, 10_000.0] {
                env.configure(
                    sr,
                    ms * spec.attack_scale,
                    ms * spec.release_scale,
                    0.0,
                    false,
                    0.0,
                    0.0,
                    spec.auto_release_transient_mult,
                    spec.auto_release_sustained_mult,
                    spec.opto_release_blend,
                    spec.depth_release_scale,
                );
                assert!((0.0..1.0).contains(&env.attack_coeff()));
                assert!((0.0..1.0).contains(&env.release_coeff()));
            }
        }
    }
}
