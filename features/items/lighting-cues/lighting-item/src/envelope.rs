//! A clip's envelopes: its level, its effect's size and rate, and how far
//! into its content it is, each a curve over the clip's own beats.

use curve::{Point, Shape};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::Clip;

/// What of a clip an envelope moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ClipParam {
    /// Its intensity, times 0 to 1.
    Level,
    /// How far its effect swings, times 0 to 2 (an effect clip's).
    Size,
    /// How fast its content plays, times 0 (held still) to 4.
    Rate,
    /// How much further into its content it is, in beats, −16 to 16.
    Offset,
}

impl ClipParam {
    pub const ALL: [ClipParam; 4] = [ClipParam::Level, ClipParam::Size, ClipParam::Rate, ClipParam::Offset];

    /// The lowest and highest a point may be.
    #[must_use]
    pub fn range(self) -> (f64, f64) {
        match self {
            ClipParam::Level => (0.0, 1.0),
            ClipParam::Size => (0.0, 2.0),
            ClipParam::Rate => (0.0, 4.0),
            ClipParam::Offset => (-16.0, 16.0),
        }
    }

    /// What it is with no envelope.
    #[must_use]
    pub fn rest(self) -> f64 {
        match self {
            ClipParam::Offset => 0.0,
            _ => 1.0,
        }
    }

    /// Its name, as stored.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            ClipParam::Level => "level",
            ClipParam::Size => "size",
            ClipParam::Rate => "rate",
            ClipParam::Offset => "offset",
        }
    }

    pub(crate) fn named(name: &str) -> Option<ClipParam> {
        ClipParam::ALL.into_iter().find(|param| param.name() == name)
    }

    /// `points` are in time order, finite and in range.
    pub(crate) fn allows(self, points: &[Point]) -> bool {
        let (low, high) = self.range();
        points
            .iter()
            .all(|p| p.at.is_finite() && p.tension.is_finite() && (low..=high).contains(&p.value))
            && points.windows(2).all(|pair| pair[0].at <= pair[1].at)
    }
}

/// How much of a segment's change has gone by, summed up to `f` of the way
/// along it: the area under [`Shape::ease`].
fn eased(point: &Point, f: f64) -> f64 {
    let f2 = f * f;
    match point.shape {
        Shape::Linear => f2 / 2.0,
        Shape::Square => 0.0,
        Shape::SlowStartEnd => f2 * f - f2 * f2 / 2.0,
        Shape::FastStart => {
            let left = (1.0 - f) * (1.0 - f);
            f - (1.0 - left * left) / 4.0
        }
        Shape::FastEnd => f2 * f2 / 4.0,
        // Simpson's rule: no closed form.
        Shape::Bezier => {
            const PIECES: u32 = 32;
            let step = f / f64::from(PIECES);
            let at = |n: u32| point.shape.ease(step * f64::from(n), point.tension);
            let inner: f64 = (1..PIECES).map(|n| at(n) * if n % 2 == 1 { 4.0 } else { 2.0 }).sum();
            (at(0) + inner + at(PIECES)) * step / 3.0
        }
    }
}

/// The area under `points` from the first of them to `at` (less than none
/// before it). Allocates nothing.
fn area_to(points: &[Point], at: f64) -> f64 {
    let Some(first) = points.first() else { return 0.0 };
    if at <= first.at {
        return (at - first.at) * first.value;
    }
    let mut area = 0.0;
    for (n, a) in points.iter().enumerate().take_while(|(_, a)| a.at < at) {
        area += match points.get(n + 1) {
            Some(b) if b.at > a.at => {
                let span = b.at - a.at;
                let f = ((at - a.at) / span).min(1.0);
                span * (a.value * f + (b.value - a.value) * eased(a, f))
            }
            Some(_) => 0.0,
            None => (at - a.at) * a.value,
        };
    }
    area
}

impl Clip {
    /// Where `param` is `t` beats into the clip.
    #[must_use]
    pub fn param_at(&self, param: ClipParam, t: f64) -> f64 {
        self.envelopes
            .get(&param)
            .and_then(|points| curve::value_at(points, t))
            .unwrap_or_else(|| param.rest())
    }

    /// How many beats of content, at the clip's speed, its rate envelope has
    /// put it ahead of a steady clip `t` beats in.
    #[must_use]
    pub(crate) fn rate_ahead(&self, t: f64) -> f64 {
        match self.envelopes.get(&ClipParam::Rate) {
            Some(points) if !points.is_empty() => self.speed * (area_to(points, t) - area_to(points, 0.0) - t),
            _ => 0.0,
        }
    }

    /// Where in its content it is `t` beats in, before its offset envelope
    /// and its loop.
    #[must_use]
    pub(crate) fn content_at(&self, t: f64) -> f64 {
        self.offset + t * self.speed + self.rate_ahead(t)
    }

    /// Its start put `by` beats later (earlier, below 0), what it plays
    /// staying where it was: its content and its envelopes' points.
    #[must_use]
    pub(crate) fn started_later(&self, by: f64) -> Clip {
        let mut later = Clip {
            start: self.start + by,
            length: self.length - by,
            offset: self.content_at(by),
            ..self.clone()
        };
        for point in later.envelopes.values_mut().flatten() {
            point.at -= by;
        }
        later
    }

    /// Its length `by` times as long, its fades and envelopes with it.
    #[must_use]
    pub(crate) fn stretched(&self, by: f64) -> Clip {
        let mut stretched = Clip {
            length: self.length * by,
            fade_in: self.fade_in * by,
            fade_out: self.fade_out * by,
            ..self.clone()
        };
        for point in stretched.envelopes.values_mut().flatten() {
            point.at *= by;
        }
        stretched
    }
}
