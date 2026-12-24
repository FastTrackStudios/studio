//! A pool's curve made from a shape (REAPER's LFO shapes on an automation
//! item): a pure function of its [`Generator`], so a generated pool is
//! ordinary points afterwards, editable and the same every time. Values
//! run from 0 to 1; an item's baseline and amplitude place them along the
//! parameter's range.

use alloc::{vec, vec::Vec};

use curve::{Point, Shape};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The shape one cycle takes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Wave {
    /// Up from the middle, over the top, down through it, back: 16 points
    /// a cycle, straight between (within 2 % of the range of a true sine).
    Sine,
    /// Up from 0 to 1 and back down, its top at `skew`'s place.
    Triangle,
    /// 0 up to 1, then back to 0 at once.
    SawUp,
    /// 1 down to 0, then back to 1 at once.
    SawDown,
    /// 1 for the first half, 0 for the second.
    Square,
    /// A held value a cycle, each drawn from `seed` (the same seed, the same values).
    Random { seed: u64 },
    /// These values in turn, one a cycle, held.
    Steps { values: Vec<f64> },
}

/// How a pool is generated: `cycles` of `wave` over its length, started
/// `phase` (0 to 1) of a cycle in, the triangle's top moved by `skew`
/// (−1 to 1; 0 is the middle).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Generator {
    pub wave: Wave,
    pub cycles: u32,
    #[serde(default)]
    pub phase: f64,
    #[serde(default)]
    pub skew: f64,
}

/// Why a generator was refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum GeneratorError {
    #[error("a pool is made of at least one cycle")]
    NoCycles,
    #[error("a phase of {phase} is outside 0 to 1")]
    BadPhase { phase: f64 },
    #[error("a skew of {skew} is outside -1 to 1")]
    BadSkew { skew: f64 },
    #[error("a step's value {value} is outside 0 to 1")]
    BadStep { value: f64 },
}

/// The points `generator` makes over `length` seconds, in time order,
/// values 0 to 1.
pub fn generate(generator: &Generator, length: f64) -> Result<Vec<Point>, GeneratorError> {
    let Generator { wave, cycles, phase, skew } = generator;
    if *cycles == 0 {
        return Err(GeneratorError::NoCycles);
    }
    if !(0.0..=1.0).contains(phase) {
        return Err(GeneratorError::BadPhase { phase: *phase });
    }
    if !(-1.0..=1.0).contains(skew) {
        return Err(GeneratorError::BadSkew { skew: *skew });
    }
    if let Wave::Steps { values } = wave
        && let Some(value) = values.iter().find(|value| !(0.0..=1.0).contains(*value))
    {
        return Err(GeneratorError::BadStep { value: *value });
    }
    let cycle = length / f64::from(*cycles);
    // One cycle's points, from 0 to 1 of a cycle.
    let one: Vec<(f64, f64, Shape)> = match wave {
        Wave::Sine => (0..16)
            .map(|n| {
                // Quarter-cycle bends: middle, top, middle, bottom.
                let at = f64::from(n) / 16.0;
                let value = 0.5 + 0.5 * sine_turn(at);
                (at, value, Shape::Linear)
            })
            .collect(),
        Wave::Triangle => vec![(0.0, 0.0, Shape::Linear), ((1.0 + skew) / 2.0, 1.0, Shape::Linear)],
        Wave::SawUp => vec![(0.0, 0.0, Shape::Linear), (1.0, 1.0, Shape::Linear)],
        Wave::SawDown => vec![(0.0, 1.0, Shape::Linear), (1.0, 0.0, Shape::Linear)],
        Wave::Square => vec![(0.0, 1.0, Shape::Square), (0.5, 0.0, Shape::Square)],
        Wave::Random { .. } | Wave::Steps { .. } => vec![(0.0, 0.0, Shape::Square)],
    };
    let mut state = match wave {
        Wave::Random { seed } => *seed ^ 0x9e37_79b9_7f4a_7c15,
        _ => 0,
    };
    let mut points = Vec::new();
    for n in 0..*cycles {
        let held = match wave {
            Wave::Random { .. } => {
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                Some((state >> 11) as f64 / (1_u64 << 53) as f64)
            }
            Wave::Steps { values } if !values.is_empty() => Some(values[n as usize % values.len()]),
            _ => None,
        };
        for &(at, value, shape) in &one {
            // Wrapped round the whole length (`core` has no `rem_euclid`).
            let whole = f64::from(*cycles);
            let wrapped = (f64::from(n) + at - phase) % whole;
            let at = if wrapped < 0.0 { wrapped + whole } else { wrapped } * cycle;
            points.push(Point {
                shape,
                ..Point::new(at, held.unwrap_or(value))
            });
        }
    }
    // A phase moved some to the front: in time order, the curve closed at its end.
    points.sort_by(|a, b| a.at.total_cmp(&b.at));
    if let Some(first) = points.first().copied() {
        let end = length;
        let last = curve::value_at(&points, end).unwrap_or(first.value);
        if points.last().is_some_and(|point| point.at < end) {
            match wave {
                Wave::SawUp | Wave::SawDown | Wave::Square | Wave::Random { .. } | Wave::Steps { .. } => {
                    points.push(Point::new(end, last));
                }
                Wave::Sine | Wave::Triangle => points.push(Point::new(end, first_value(&points, *phase, wave))),
            }
        }
    }
    Ok(points)
}

/// What a smooth wave is at the curve's end: where it began (a whole
/// number of cycles).
fn first_value(points: &[Point], _phase: f64, _wave: &Wave) -> f64 {
    points.first().map_or(0.0, |point| point.value)
}

/// sin(2π·at) for `at` in sixteenths of a cycle, from a table (`core` has
/// no `sin`): exact at every sixteenth, which is all a generated sine has.
fn sine_turn(at: f64) -> f64 {
    const SIXTEENTHS: [f64; 16] = [
        0.0,
        0.382_683_432_365_089_8,
        core::f64::consts::FRAC_1_SQRT_2,
        0.923_879_532_511_286_7,
        1.0,
        0.923_879_532_511_286_7,
        core::f64::consts::FRAC_1_SQRT_2,
        0.382_683_432_365_089_8,
        0.0,
        -0.382_683_432_365_089_8,
        -core::f64::consts::FRAC_1_SQRT_2,
        -0.923_879_532_511_286_7,
        -1.0,
        -0.923_879_532_511_286_7,
        -core::f64::consts::FRAC_1_SQRT_2,
        -0.382_683_432_365_089_8,
    ];
    SIXTEENTHS[((at * 16.0) as usize) % 16]
}
