//! The shapes one cycle takes: what an automation item's pool is generated
//! from, and what a modulation route swings by. One list for both, so a
//! wave picked in either is the same wave.

use alloc::vec::Vec;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::maths::floor;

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

impl Wave {
    /// Its value, 0 to 1, `cycles` cycles from its start. A pure function of
    /// the place, so a seek, a loop and a render hear the same: a random
    /// wave's value is drawn from its seed and which cycle it is (a pool
    /// generated from the same seed draws its own values, in turn).
    #[must_use]
    pub fn at(&self, cycles: f64) -> f64 {
        let cycle = floor(cycles);
        let within = cycles - cycle;
        match self {
            Wave::Sine => 0.5 + 0.5 * sine(within),
            Wave::Triangle => 1.0 - (2.0 * within - 1.0).abs(),
            Wave::SawUp => within,
            Wave::SawDown => 1.0 - within,
            Wave::Square => {
                if within < 0.5 {
                    1.0
                } else {
                    0.0
                }
            }
            Wave::Random { seed } => drawn(*seed, cycle as i64),
            Wave::Steps { values } if values.is_empty() => 0.0,
            Wave::Steps { values } => values[(cycle as i64).rem_euclid(values.len() as i64) as usize],
        }
    }
}

/// sin(2π·turn) for `turn` from 0 to 1, within 1e-12 (`core` has no `sin`).
fn sine(turn: f64) -> f64 {
    // Folded to a quarter turn either side of 0, where the series is short.
    let folded = if turn < 0.25 {
        turn
    } else if turn < 0.75 {
        0.5 - turn
    } else {
        turn - 1.0
    };
    let x = folded * core::f64::consts::TAU;
    let (mut term, mut sum) = (x, x);
    for n in 1..10 {
        let k = f64::from(2 * n);
        term *= -x * x / (k * (k + 1.0));
        sum += term;
    }
    sum
}

/// The value from 0 to 1 `seed` gives cycle `cycle` (SplitMix64).
fn drawn(seed: u64, cycle: i64) -> f64 {
    let mut z = seed.wrapping_add((cycle as u64).wrapping_add(1).wrapping_mul(0x9e37_79b9_7f4a_7c15));
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((z ^ (z >> 31)) >> 11) as f64 / (1_u64 << 53) as f64
}

#[cfg(test)]
mod tests {
    extern crate std;

    use alloc::vec;

    use super::*;

    #[test]
    fn a_sine_is_a_true_sine() {
        for n in -40..400 {
            let at = f64::from(n) / 37.0;
            let want = 0.5 + 0.5 * (core::f64::consts::TAU * at).sin();
            assert!(
                (Wave::Sine.at(at) - want).abs() < 1e-10,
                "{at}: {} against {want}",
                Wave::Sine.at(at)
            );
        }
    }

    #[test]
    fn each_wave_goes_where_its_name_says() {
        let at = |wave: &Wave| [0.0, 0.25, 0.5, 0.75, 1.0].map(|at| wave.at(at));
        assert_eq!(at(&Wave::Triangle), [0.0, 0.5, 1.0, 0.5, 0.0]);
        assert_eq!(at(&Wave::SawUp), [0.0, 0.25, 0.5, 0.75, 0.0]);
        assert_eq!(at(&Wave::SawDown), [1.0, 0.75, 0.5, 0.25, 1.0]);
        assert_eq!(at(&Wave::Square), [1.0, 1.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn steps_come_round_on_both_sides_of_the_start() {
        let steps = Wave::Steps {
            values: vec![0.1, 0.5, 0.9],
        };
        assert_eq!([-1.0, 0.0, 1.5, 2.9, 3.0].map(|at| steps.at(at)), [0.9, 0.1, 0.5, 0.9, 0.1]);
        assert_eq!(Wave::Steps { values: vec![] }.at(1.0), 0.0);
    }

    #[test]
    fn a_random_wave_holds_a_value_a_cycle_and_is_the_same_wherever_it_is_read_from() {
        let wave = Wave::Random { seed: 7 };
        assert_eq!(wave.at(3.1), wave.at(3.9), "held through its cycle");
        assert_ne!(wave.at(3.1), wave.at(4.1));
        assert_ne!(wave.at(3.1), Wave::Random { seed: 8 }.at(3.1));
        let values: Vec<f64> = (0..1_000).map(|n| wave.at(f64::from(n))).collect();
        assert!(values.iter().all(|value| (0.0..1.0).contains(value)));
        let mean = values.iter().sum::<f64>() / 1_000.0;
        assert!((mean - 0.5).abs() < 0.05, "spread over the range: {mean}");
    }
}
