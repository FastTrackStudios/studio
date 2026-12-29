//! Which strengths or keys something answers, and how a strike's strength
//! is bent.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The hardest strike and the highest key.
pub(crate) const TOP: u8 = 127;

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
