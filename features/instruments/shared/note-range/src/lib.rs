//! Which strengths or keys something answers, and how a strike's strength
//! is bent.
//!
//! One pair of values for every sound that answers part of a keyboard: a
//! layer inside an instrument (`sound-layers`) and a layer of a chain
//! (`signal::Notes`).
#![no_std]
#![forbid(unsafe_code)]

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The hardest strike and the highest key.
pub const TOP: u8 = 127;

/// A stretch of strengths or keys: nothing outside `low..=high`, all of it
/// from `full_low` to `full_high`, fading in and out between: silent at
/// `low` itself when it fades in from there.
///
/// Two layers with the same fade, one out and one in, share a strike: their
/// [`share`](Span::share)s add up to one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Span {
    pub low: u8,
    pub full_low: u8,
    pub full_high: u8,
    pub high: u8,
}

impl Span {
    /// Everything there is.
    pub const ALL: Span = Span::hard(0, TOP);

    /// `low..=high` with hard edges.
    #[must_use]
    pub const fn hard(low: u8, high: u8) -> Span {
        Span {
            low,
            full_low: low,
            full_high: high,
            high,
        }
    }

    /// Whether its four points are in order and on the scale.
    #[must_use]
    pub const fn in_order(self) -> bool {
        self.low <= self.full_low && self.full_low <= self.full_high && self.full_high <= self.high && self.high <= TOP
    }

    /// How much of it sounds at `at`: 0 outside, 1 in the middle, a straight
    /// line between.
    #[must_use]
    pub fn share(self, at: f32) -> f32 {
        let [low, full_low, full_high, high] = [self.low, self.full_low, self.full_high, self.high].map(f32::from);
        if at < low || at > high {
            0.0
        } else if at < full_low {
            (at - low) / (full_low - low)
        } else if at > full_high {
            (high - at) / (high - full_high)
        } else {
            1.0
        }
    }
}

impl Default for Span {
    fn default() -> Span {
        Span::ALL
    }
}

/// How hard a part plays for how hard it is struck.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Strength {
    /// Above 0 soft strikes come out harder, below 0 softer
    /// (−[`MAX_BEND`](Strength::MAX_BEND) to `MAX_BEND`).
    pub bend: f32,
    /// What the softest strike plays as.
    pub softest: u8,
    /// What the hardest strike plays as.
    pub hardest: u8,
}

impl Default for Strength {
    /// As struck.
    fn default() -> Strength {
        Strength {
            bend: 0.0,
            softest: 1,
            hardest: TOP,
        }
    }
}

impl Strength {
    pub const MAX_BEND: f32 = 0.9;

    /// The strength a strike of `velocity` (1 to 127) plays at.
    #[must_use]
    pub fn played(self, velocity: u8) -> f32 {
        let struck = f32::from(velocity.clamp(1, TOP));
        if self == Strength::default() {
            return struck;
        }
        let along = (struck - 1.0) / f32::from(TOP - 1);
        let ratio = (1.0 - self.bend) / (1.0 + self.bend);
        let bent = along / (along + (1.0 - along) * ratio);
        let (softest, hardest) = (f32::from(self.softest), f32::from(self.hardest));
        softest + (hardest - softest) * bent
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;

    #[test]
    fn two_layers_with_the_same_fade_share_every_strike() {
        let below = Span {
            low: 0,
            full_low: 0,
            full_high: 46,
            high: 78,
        };
        let above = Span {
            low: 46,
            full_low: 78,
            full_high: 127,
            high: 127,
        };
        for strength in 1..=127u8 {
            let at = f32::from(strength);
            assert!((below.share(at) + above.share(at) - 1.0).abs() < 1e-6, "at {strength}");
        }
        assert_eq!((below.share(46.0), below.share(62.0), below.share(78.0)), (1.0, 0.5, 0.0));
    }

    #[test]
    fn hard_edges_are_inside_and_nothing_beyond_them_sounds() {
        let span = Span::hard(40, 60);
        assert_eq!([39.0, 40.0, 60.0, 61.0].map(|at| span.share(at)), [0.0, 1.0, 1.0, 0.0]);
        assert_eq!([0.0, 127.0].map(|at| Span::ALL.share(at)), [1.0, 1.0]);
    }

    #[test]
    fn a_part_left_alone_plays_every_strike_as_struck() {
        for velocity in 1..=127 {
            assert_eq!(Strength::default().played(velocity), f32::from(velocity));
        }
    }

    #[test]
    fn a_bend_lifts_or_lowers_the_middle_and_keeps_the_ends() {
        let bent = |bend| Strength {
            bend,
            softest: 20,
            hardest: 110,
        };
        for bend in [-0.9, -0.5, 0.0, 0.5, 0.9] {
            let strength = bent(bend);
            assert_eq!((strength.played(1), strength.played(127)), (20.0, 110.0));
            let all: std::vec::Vec<f32> = (1..=127).map(|velocity| strength.played(velocity)).collect();
            assert!(all.windows(2).all(|pair| pair[0] < pair[1]), "harder is always louder, bend {bend}");
        }
        let middle = |bend| bent(bend).played(64);
        assert!(middle(-0.5) < middle(0.0) && middle(0.0) < middle(0.5));
        assert_eq!(middle(0.0), 65.0);
    }
}
