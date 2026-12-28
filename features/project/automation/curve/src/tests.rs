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
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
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
                assert!(
                    (now - point.value).abs() <= tolerance + 1e-9,
                    "seed {seed}: {} off at {}",
                    (now - point.value).abs(),
                    point.at
                );
            }
        }
    }
}

#[test]
fn a_cursor_gives_exactly_what_value_at_gives_for_every_shape_and_tension() {
    let shapes = [
        Shape::Linear,
        Shape::Square,
        Shape::SlowStartEnd,
        Shape::FastStart,
        Shape::FastEnd,
        Shape::Bezier,
    ];
    for seed in 0..100 {
        let mut points = wobbly(seed, 40);
        for (n, point) in points.iter_mut().enumerate() {
            point.shape = shapes[(n + seed as usize) % shapes.len()];
            point.tension = ((n as f64) * 0.37).sin();
        }
        // Two points at one time: a jump.
        points[10].at = points[9].at;
        let end = points[points.len() - 1].at + 1.0;
        let mut cursor = Cursor::new();
        let mut at = -1.0;
        while at < end {
            assert_eq!(
                cursor.value(&points, at).map(f64::to_bits),
                value_at(&points, at).map(f64::to_bits),
                "seed {seed} at {at}"
            );
            at += 0.003_7;
        }
        // Jumps back (a loop's wrap) and forward (a locate).
        for at in [0.5, end * 0.9, 0.1, end * 0.3, end * 0.2, -3.0, end + 5.0] {
            cursor = Cursor::from_segment(cursor.segment());
            assert_eq!(
                cursor.value(&points, at).map(f64::to_bits),
                value_at(&points, at).map(f64::to_bits),
                "seed {seed} jump to {at}"
            );
        }
    }
}

#[test]
fn fill_is_the_cursor_along_a_row() {
    let points = line(&[(0.0, 0.0), (1.0, 1.0)]);
    let mut out = [0.0; 5];
    fill(&points, &mut Cursor::new(), 0.0, 0.25, 9.0, &mut out);
    assert_eq!(out, [0.0, 0.25, 0.5, 0.75, 1.0]);
    fill(&[], &mut Cursor::new(), 0.0, 0.25, 9.0, &mut out);
    assert_eq!(out, [9.0; 5], "no points: the fallback");
}

/// REAPER 7's bezier segments (a pan envelope from 0 to 1 over a second,
/// read off a constant signal; bezier/renders): the progress at a tenth, a
/// quarter, a half, three quarters and nine tenths of the way.
#[test]
fn a_bezier_segment_is_reapers() {
    let measured: [(f64, [f64; 5]); 5] = [
        (0.0, [0.06990, 0.21618, 0.50000, 0.78382, 0.93010]),
        (0.3, [0.02529, 0.08959, 0.27184, 0.56148, 0.80079]),
        (0.5, [0.01317, 0.04681, 0.15621, 0.38895, 0.66555]),
        (-0.5, [0.33445, 0.61105, 0.84379, 0.95319, 0.98683]),
        (-0.1, [0.10591, 0.28385, 0.58041, 0.83664, 0.95095]),
    ];
    for (tension, levels) in measured {
        for (f, reaper) in [0.1, 0.25, 0.5, 0.75, 0.9].into_iter().zip(levels) {
            let ours = crate::bezier(f, tension);
            assert!(
                (ours - reaper).abs() < 2e-5,
                "tension {tension}, {f}: {ours} against REAPER's {reaper}"
            );
        }
    }
    assert_eq!(
        (crate::bezier(0.0, 0.7), crate::bezier(1.0, -0.7)),
        (0.0, 1.0),
        "it starts and ends where the segment does"
    );
}

/// A strip's fader ramps into a square segment's step over the 4 ms before
/// it, in a straight line, as REAPER does (shapes/renders-steps); exactly,
/// with no blocks, it steps.
#[test]
fn a_square_step_is_ramped_into_over_four_milliseconds() {
    let points = [
        Point {
            at: 0.0,
            value: 0.5,
            shape: Shape::Square,
            tension: 0.0,
        },
        Point::new(0.512, 1.0),
    ];
    let block = 512.0 / 48_000.0;
    let at = |frames: f64| crate::value_at_in_blocks(&points, frames / 48_000.0, block).unwrap();
    assert_eq!(at(24_576.0 - 192.0), 0.5);
    assert!((at(24_576.0 - 96.0) - 0.75).abs() < 1e-12);
    assert_eq!(at(24_576.0), 1.0);
    assert_eq!(crate::value_at(&points, 0.511), Some(0.5), "exactly: held to the step");
}
