extern crate std;

use alloc::vec::Vec;

use super::*;

fn line(values: &[(f64, f64)]) -> Vec<Point> {
    values.iter().map(|(at, value)| Point::new(*at, *value)).collect()
}

#[test]
fn a_straight_run_thins_to_its_ends() {
    let points = line(&[(0.0, 0.0), (1.0, 1.0), (2.0, 2.0), (3.0, 3.0)]);
    assert_eq!(thin(&points, 0.01), [true, false, false, true]);
}

#[test]
fn a_corner_further_than_the_tolerance_stays() {
    let points = line(&[(0.0, 0.0), (1.0, 1.55), (2.0, 3.0), (3.0, 0.0)]);
    assert_eq!(thin(&points, 0.1), [true, false, true, true]);
    assert_eq!(thin(&points, 0.0), [true; 4], "no tolerance keeps everything");
}

#[test]
fn a_shaped_segment_keeps_both_its_ends() {
    let mut points = line(&[(0.0, 0.0), (1.0, 1.0), (2.0, 2.0), (3.0, 3.0)]);
    points[1].shape = Shape::Square;
    assert_eq!(thin(&points, 10.0), [true, true, true, true]);
}

/// A cheap generator of wobbly curves (no dependency): an LCG.
fn wobbly(seed: u64, count: usize) -> Vec<Point> {
    let mut state = seed;
    let mut next = || {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((state >> 33) as f64) / f64::from(u32::MAX)
    };
    let mut at = 0.0;
    (0..count)
        .map(|_| {
            at += 0.01 + next();
            Point::new(at, next() * 12.0 - 6.0)
        })
        .collect()
}

#[test]
fn thinning_never_moves_the_curve_by_more_than_the_tolerance() {
    for seed in 0..200 {
        let points = wobbly(seed, 60);
        for tolerance in [0.05, 0.5, 2.0] {
            let keep = thin(&points, tolerance);
            let kept: Vec<Point> = points.iter().zip(&keep).filter(|(_, k)| **k).map(|(p, _)| *p).collect();
            assert!(keep[0] && keep[points.len() - 1]);
            for point in &points {
                let now = value_at(&kept, point.at).expect("kept points");
                assert!((now - point.value).abs() <= tolerance + 1e-9, "seed {seed}: {} off at {}", (now - point.value).abs(), point.at);
            }
        }
    }
}
