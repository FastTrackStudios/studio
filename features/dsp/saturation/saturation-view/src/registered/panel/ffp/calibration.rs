//! Measured control points for conversion to native profiles. Only the
//! importer uses these curves. Native projects retain their existing sound.
const CURVES: [(usize, [(f64, f64); 3]); 28] = [
    (28, [(0.083, -0.46), (0.422, -4.07), (0.926, -7.00)]),
    (29, [(0.136, -0.37), (0.484, -3.39), (0.715, -3.52)]),
    (0, [(0.05, 1.19), (0.3, -0.76), (0.75, -1.19)]),
    (3, [(0.05, -2.21), (0.75, -11.55), (1.0, -13.19)]),
    (5, [(0.05, -0.27), (0.1, -0.82), (0.15, -1.34)]),
    (30, [(0.096, -0.45), (0.330, -3.75), (0.851, -5.33)]),
    (38, [(0.2, 0.), (0.5, 0.), (0.8, 0.)]),
    (7, [(0.05, -1.79), (0.35, -7.14), (0.85, -9.6)]),
    (31, [(0.154, -4.61), (0.575, -6.54), (0.896, -5.21)]),
    (9, [(0.05, -2.87), (0.25, -4.16), (0.9, -4.48)]),
    (32, [(0.083, -13.2), (0.457, -8.03), (0.824, -4.65)]),
    (11, [(0.45, -10.57), (0.75, -12.51), (0.95, -13.32)]),
    (8, [(0.05, 0.99), (0.1, 0.75), (0.3, -0.19)]),
    (33, [(0.203, -7.9), (0.449, -9.8), (0.73, -9.55)]),
    (34, [(0.066, -6.8), (0.37, -10.13), (0.76, -8.58)]),
    (35, [(0.052, -13.6), (0.432, -11.38), (0.969, -7.29)]),
    (36, [(0.125, -9.89), (0.582, -7.51), (0.859, -5.41)]),
    (15, [(0.05, -0.31), (0.1, -0.77), (0.5, -4.2)]),
    (18, [(0.2, -1.97), (0.45, -4.86), (1.0, -6.37)]),
    (17, [(0.15, -4.35), (0.65, -10.65), (1.0, -12.04)]),
    (37, [(0.172, 0.03), (0.406, -0.02), (0.863, 0.02)]),
    (12, [(0.05, -0.11), (0.1, -0.38), (0.55, -3.33)]),
    (14, [(0.05, -0.23), (0.3, -3.2), (1.0, -6.64)]),
    (25, [(0.05, 0.57), (0.1, -9.3), (0.15, -4.4)]),
    (26, [(0.45, -15.0), (0.8, -15.0), (0.95, -15.0)]),
    (20, [(0.25, -6.17), (0.75, -14.24), (1.0, -15.0)]),
    (23, [(0.45, -15.0), (0.8, -15.0), (1.0, -15.0)]),
    (27, [(0.2, -4.0), (0.25, -9.41), (1.0, 4.71)]),
];
pub(super) fn hz(x: f64) -> f64 {
    sample(
        x,
        &[
            0.02, 0.082, 0.145, 0.207, 0.27, 0.332, 0.395, 0.457, 0.52, 0.77, 1.02, 1.27, 1.52, 1.77, 2.02, 2.27, 2.52, 2.77, 3.02, 3.27,
            3.52, 4.957, 6.395, 7.832, 9.27, 10.707, 12.145, 13.582, 15.019, 23.769, 32.519, 41.268, 50.018, 75.017, 100.02, 125.02,
            150.01, 200.01, 250.01, 458.34, 500.0,
        ],
    )
}
pub(super) fn delay(x: f64) -> f64 {
    sample(
        x,
        &[
            0.0, 6.25, 12.5, 18.75, 25.0, 41.67, 58.33, 75.0, 91.67, 108.3, 125.0, 162.5, 200.0, 237.5, 275.0, 312.5, 350.0, 387.5, 425.0,
            462.5, 500.0, 589.3, 678.6, 767.9, 857.1, 946.4, 1036.0, 1125.0, 1214.0, 1304.0, 1393.0, 1482.0, 1571.0, 1661.0, 1750.0,
            2292.0, 2833.0, 3375.0, 3917.0, 4458.0, 5000.0,
        ],
    )
}
pub(super) fn threshold(x: f64) -> f64 {
    sample(
        x,
        &[
            -90.0, -80.99, -71.99, -62.98, -53.98, -40.0, -34.89, -31.7, -29.37, -27.54, -26.02, -24.29, -22.85, -21.62, -20.54, -19.58,
            -18.71, -17.92, -17.2, -16.54, -15.92, -14.66, -13.56, -12.58, -11.7, -10.9, -10.17, -9.5, -8.87, -7.36, -6.06, -4.94, -3.94,
            -3.05, -2.24, -1.5, -0.82, -0.61, -0.4, -0.2, 0.0,
        ],
    )
}
pub(super) fn env_attack(x: f64) -> f64 {
    sample(
        x,
        &[
            1.451, 5.199, 8.948, 12.7, 16.44, 26.44, 36.43, 46.43, 56.42, 66.42, 76.41, 98.9, 121.4, 143.9, 166.4, 188.9, 211.3, 233.8,
            256.3, 278.8, 301.3, 354.9, 408.4, 461.9, 515.5, 569.0, 622.6, 676.1, 729.7, 783.2, 836.8, 890.3, 943.9, 997.4, 1051.0, 1376.0,
            1701.0, 2025.0, 2350.0, 2675.0, 3000.0,
        ],
    )
}
pub(super) fn follower_attack(x: f64) -> f64 {
    sample(
        x,
        &[
            1.0, 4.33, 7.66, 10.99, 14.32, 17.65, 20.98, 25.97, 30.97, 34.81, 38.65, 42.5, 46.34, 50.18, 56.66, 63.79, 70.93, 78.42, 85.92,
            93.41, 100.9, 108.4, 115.9, 123.4, 130.9, 143.4, 155.8, 168.3, 185.1, 202.9, 220.8, 253.2, 285.7, 318.2, 350.6, 405.6, 460.5,
            560.4, 660.3, 793.5, 1000.0,
        ],
    )
}
pub(super) fn follower_release(x: f64) -> f64 {
    sample(
        x,
        &[
            50.0, 66.5, 83.0, 99.5, 116.0, 132.5, 149.0, 173.7, 198.5, 217.5, 236.6, 255.6, 274.7, 293.7, 325.8, 361.1, 396.5, 433.6,
            470.7, 507.9, 545.0, 582.1, 619.2, 656.4, 693.5, 755.4, 817.2, 879.1, 962.2, 1051.0, 1139.0, 1300.0, 1461.0, 1622.0, 1782.0,
            2055.0, 2327.0, 2822.0, 3317.0, 3977.0, 5000.0,
        ],
    )
}
pub(super) fn depth(x: f64) -> f64 {
    sample(
        x,
        &[
            0.0, 0.001, 0.001, 0.002, 0.002, 0.01, 0.018, 0.026, 0.034, 0.042, 0.05, 0.061, 0.072, 0.083, 0.094, 0.105, 0.116, 0.127,
            0.138, 0.149, 0.16, 0.185, 0.21, 0.235, 0.26, 0.285, 0.31, 0.335, 0.36, 0.429, 0.498, 0.566, 0.635, 0.704, 0.773, 0.841, 0.91,
            0.933, 0.955, 0.978, 1.0,
        ],
    )
}

fn sample(x: f64, points: &[f64; 41]) -> f64 {
    let at = x.clamp(0., 1.) * 40.;
    let i = (at as usize).min(39);
    points[i] + (points[i + 1] - points[i]) * (at - i as f64)
}
pub(super) fn attack(x: f64) -> f64 {
    (env_attack(x) / 0.5).log(1000.).clamp(0., 1.)
}
pub(super) fn release(x: f64) -> f64 {
    ((1.451 + delay(x)) / 5.).log(400.).clamp(0., 1.)
}
pub(super) fn follower(x: f64, release: bool) -> f64 {
    if release {
        (follower_release(x) / 5.).log(300.)
    } else {
        (follower_attack(x) / 0.5).log(500.)
    }
    .clamp(0., 1.)
}
pub(super) fn translate(index: usize, drive: f64) -> (usize, f64, f64) {
    let (style, [low, mid, high]) = CURVES[index];
    let d = drive.clamp(0., 1.);
    // No drive must remain clean. Preserve movement above the last test point.
    let (a, b, t) = if d < 0.2 {
        ((0., 0.), low, d / 0.2)
    } else if d < 0.5 {
        (low, mid, (d - 0.2) / 0.3)
    } else if d < 0.8 {
        (mid, high, (d - 0.5) / 0.3)
    } else {
        (high, ((high.0 + (high.0 - mid.0) * 2. / 3.).min(1.), high.1), (d - 0.8) / 0.2)
    };
    (style, a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use saturation_dsp::multiband::{MultibandConfig, MultibandProcessor, ProcessSpec};
    use std::f64::consts::TAU;

    #[test]
    fn tape_import_preserves_drive_and_native_level() {
        for drive in [0., 0.25, 0.6, 0.875, 1.] {
            let (style, mapped, trim) = translate(6, drive);
            assert_eq!(Some(style), saturation::styles::style_index("punch_tape"));
            assert!((mapped - drive).abs() < 1e-12);
            assert_eq!(trim, 0.);
        }
    }

    #[test]
    fn each_imported_style_selects_a_distinct_profile_at_every_drive() {
        let mut selected = [false; saturation::STYLE_COUNT];
        for source in 0..CURVES.len() {
            let (style, _, _) = translate(source, 0.);
            assert!(!selected[style], "duplicate profile for source {source}");
            selected[style] = true;
            let mut last = 0.;
            for step in 0..=100 {
                let (profile, drive, trim) = translate(source, f64::from(step) / 100.);
                assert_eq!(profile, style);
                assert!((last..=1.).contains(&drive) && trim.is_finite());
                last = drive;
            }
        }
    }

    fn measure(style: usize, drive: f64, trim: f64, amplitude: f64) -> [f64; 8] {
        let mut config = MultibandConfig::new();
        config.bands[0].style_index = style;
        config.bands[0].drive = drive;
        config.bands[0].level_db = trim;
        config.bands[0].auto_gain = false;
        config.global_auto_gain = false;
        let mut dsp = MultibandProcessor::new(&config.prepare(ProcessSpec::new(48000., 256).unwrap()).unwrap()).unwrap();
        let mut l: Vec<_> = (0..24000).map(|i| amplitude * (TAU * i as f64 / 120.).sin()).collect();
        let mut r = l.clone();
        dsp.process_stereo(&mut l, &mut r).unwrap();
        core::array::from_fn(|i| {
            let mut re = 0.;
            let mut im = 0.;
            for (j, x) in l[12000..].iter().enumerate() {
                let (sin, cos) = (TAU * ((i + 1) * j) as f64 / 120.).sin_cos();
                re += x * cos;
                im += x * sin;
            }
            20. * (re.hypot(im) / 6000. + 1e-10).log10()
        })
    }
    fn thd(db: &[f64]) -> f64 {
        let sum: f64 = db[1..].iter().map(|v| 10f64.powf((v - db[0]) / 10.)).sum();
        (10. * sum.log10()).max(-72.)
    }
    #[test]
    #[ignore = "run against the in-memory validation probe output"]
    fn held_out_harmonics() {
        let data = std::fs::read_to_string(std::env::var("SATURN_VALIDATION").unwrap()).unwrap();
        let mut errors: [Vec<f64>; 4] = Default::default();
        for line in data.lines() {
            let row: Vec<f64> = line.split_whitespace().map(|s| s.parse().unwrap()).collect();
            let drive = row[1] / 100.;
            let (style, mapped, trim) = translate(row[0] as usize, drive);
            for (i, (d, g)) in [(drive, 0.), (mapped, trim)].into_iter().enumerate() {
                let signal = measure(style, d, g, row[2]);
                errors[2 * i].push((signal[0] - row[3]).abs());
                errors[2 * i + 1].push((thd(&signal) - thd(&row[3..])).abs());
            }
        }
        let median = errors.map(|mut values| {
            assert_eq!(values.len(), 112);
            values.sort_by(f64::total_cmp);
            (values[55] + values[56]) / 2.
        });
        eprintln!("Median absolute error in dB [level, THD] before and after conversion {median:?}");
        assert!(median[2] < median[0] && median[3] < median[1]);
    }
}
