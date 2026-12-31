//! Modulation: what swings an effect's parameters while it plays.
//!
//! A [`Route`] takes a [`Source`] (a wave, a drawn pattern, a follower of
//! some sound) to one parameter of the block it's on, by a depth. What the
//! effect hears is [`heard`]: `clamp(base + Σ depth · source)`, each from 0
//! to 1 of the parameter's range, where the **base** is the parameter's
//! envelope if one plays, a hand's hold while there is one, else its
//! control. Automation owns the base and is written; modulation is an
//! offset on top and is never written into an envelope (only baked into
//! one on request).
//!
//! Routes live on their block, so they travel with a chain or preset;
//! envelopes live in the song.
//!
//! A wave or a pattern is a pure function of its place ([`Source::at`]), so
//! a seek, a loop's wrap and a render hear what playing there hears. A
//! follower is of the sound going by: it has no value without it.
//!
//! A route's own depth is a parameter too ([`depth_key`]): an envelope can
//! ride it and another route can swing it. Nothing may swing itself that
//! way round ([`check`]).
//!
//! `modulation` is the chorus's and the flanger's contract; this is its
//! own, under `signal` (a block keeps its routes) and the slot that sums
//! them.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use curve::{Point, Wave, value_at};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// How many routes a block has at most.
pub const MOST: usize = 16;

/// One source taken to one parameter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Route {
    /// Unique on its block.
    pub id: u32,
    pub source: Source,
    /// The parameter it swings, by its block's key (`cutoff`, a hosted
    /// plug-in's number), or another route's depth ([`depth_key`]).
    pub parameter: String,
    /// How far, −1 to 1 of the parameter's range; below 0, upside down.
    pub depth: f64,
    /// Swings both ways around the base (−depth to depth), as a wave does;
    /// off, away from it only (0 to depth), as a follower does.
    #[serde(default = "on", skip_serializing_if = "is_on")]
    pub bipolar: bool,
    /// Off, it's kept and does nothing.
    #[serde(default = "on", skip_serializing_if = "is_on")]
    pub enabled: bool,
}

const fn on() -> bool {
    true
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "serde passes a reference")]
const fn is_on(value: &bool) -> bool {
    *value
}

/// Where a route's movement comes from. Each gives 0 to 1.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// A wave over and over, started `phase` (0 to 1) of a cycle in.
    /// [`Wave::Random`] and [`Wave::Steps`] hold a value a cycle.
    Wave {
        wave: Wave,
        rate: Rate,
        #[serde(default)]
        phase: f64,
    },
    /// A drawn shape over and over: its points' times from 0 to 1 of a cycle.
    Pattern { points: Vec<Point>, rate: Rate },
    /// How loud a sound is (its peak, 1 at full scale): rising within
    /// `attack` seconds, falling within `release` (each the time to go 63 %
    /// of the way).
    Follower { of: Listen, attack: f64, release: f64 },
}

/// What a follower listens to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Listen {
    /// The sound going into its own block.
    #[default]
    Input,
    /// The block's sidechain: what is sent into its key.
    Key,
}

/// How fast a wave or pattern comes round.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Rate {
    /// Times a second, whatever the tempo.
    Hertz(f64),
    /// One cycle every so many quarter notes, through the tempo's changes.
    Quarters(f64),
}

impl Rate {
    /// How many cycles have gone by at `place`.
    #[must_use]
    pub fn cycles(self, place: Place) -> f64 {
        match self {
            Rate::Hertz(rate) => place.seconds * rate,
            Rate::Quarters(length) => place.quarters / length,
        }
    }
}

/// A place in the song (or, stopped, since the engine started).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Place {
    pub seconds: f64,
    pub quarters: f64,
}

impl Source {
    /// What it gives at `place`, 0 to 1. `None` for a follower, whose value
    /// is of the sound going by. No allocation.
    #[must_use]
    pub fn at(&self, place: Place) -> Option<f64> {
        match self {
            Source::Wave { wave, rate, phase } => Some(wave.at(rate.cycles(place) + phase)),
            Source::Pattern { points, rate } => {
                let cycles = rate.cycles(place) % 1.0;
                value_at(points, if cycles < 0.0 { cycles + 1.0 } else { cycles })
            }
            Source::Follower { .. } => None,
        }
    }

    /// Whether it listens to its block's sidechain.
    #[must_use]
    pub fn listens_to_the_key(&self) -> bool {
        matches!(self, Source::Follower { of: Listen::Key, .. })
    }
}

impl Route {
    /// What it adds when its source gives `source` (0 to 1) and its depth,
    /// as automated and modulated itself, is `depth`.
    #[must_use]
    pub fn offset(&self, source: f64, depth: f64) -> f64 {
        depth * if self.bipolar { 2.0 * source - 1.0 } else { source }
    }
}

/// What a parameter plays at: `base` moved by `offset`, inside its range.
#[must_use]
pub fn heard(base: f64, offset: f64) -> f64 {
    (base + offset).clamp(0.0, 1.0)
}

/// The key route `id`'s depth is addressed by, as any parameter of its
/// block: from −1 at 0 to 1 at 1 ([`depth_from`]).
#[must_use]
pub fn depth_key(id: u32) -> String {
    format!("modulation/{id}")
}

/// The route whose depth `key` addresses, if it does one's.
#[must_use]
pub fn depth_of(key: &str) -> Option<u32> {
    key.strip_prefix("modulation/")?.parse().ok()
}

/// The depth a normalized value (0 to 1) stands for.
#[must_use]
pub fn depth_from(normalized: f64) -> f64 {
    2.0 * normalized - 1.0
}

/// The normalized value (0 to 1) of a depth.
#[must_use]
pub fn depth_to(depth: f64) -> f64 {
    (depth + 1.0) / 2.0
}

/// Why a route was refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum RouteError {
    #[error("there's no modulation route {id} on this effect")]
    NoSuchRoute { id: u32 },
    #[error("route {id} would end up moving itself")]
    WouldCycle { id: u32 },
    #[error("an effect has at most {most} modulation routes")]
    MatrixFull { most: usize },
    #[error("a depth of {depth} is outside -1 to 1")]
    BadDepth { depth: f64 },
    #[error("a rate has to be above 0, not {rate}")]
    BadRate { rate: f64 },
    #[error("a follower's times have to be 0 or more, not {seconds} s")]
    BadTime { seconds: f64 },
    #[error("{value} is outside 0 to 1")]
    BadValue { value: f64 },
    #[error("a pattern needs points, in time order")]
    BadPattern,
    #[error("a route needs a parameter to move")]
    NoParameter,
}

/// Whether `route` may join `routes` (taking the place of the one with its
/// id, if there is one).
pub fn check(routes: &[Route], route: &Route) -> Result<(), RouteError> {
    let within = |value: f64| match (0.0..=1.0).contains(&value) {
        true => Ok(()),
        false => Err(RouteError::BadValue { value }),
    };
    let rated = |rate: Rate| {
        let (Rate::Hertz(rate) | Rate::Quarters(rate)) = rate;
        match rate.is_finite() && rate > 0.0 {
            true => Ok(()),
            false => Err(RouteError::BadRate { rate }),
        }
    };
    if route.parameter.is_empty() {
        return Err(RouteError::NoParameter);
    }
    if !(-1.0..=1.0).contains(&route.depth) {
        return Err(RouteError::BadDepth { depth: route.depth });
    }
    match &route.source {
        Source::Wave { wave, rate, phase } => {
            rated(*rate)?;
            within(*phase)?;
            if let Wave::Steps { values } = wave {
                values.iter().try_for_each(|value| within(*value))?;
            }
        }
        Source::Pattern { points, rate } => {
            rated(*rate)?;
            if points.is_empty() || !points.is_sorted_by(|a, b| a.at <= b.at) {
                return Err(RouteError::BadPattern);
            }
            points
                .iter()
                .try_for_each(|point| within(point.at).and_then(|()| within(point.value)))?;
        }
        Source::Follower { attack, release, .. } => {
            if let Some(seconds) = [*attack, *release].into_iter().find(|time| !time.is_finite() || *time < 0.0) {
                return Err(RouteError::BadTime { seconds });
            }
        }
    }
    let others = || routes.iter().filter(|other| other.id != route.id);
    if others().count() >= MOST {
        return Err(RouteError::MatrixFull { most: MOST });
    }
    // Where it leads: each depth it moves, on to what that route moves.
    let mut at = depth_of(&route.parameter);
    while let Some(id) = at {
        if id == route.id {
            return Err(RouteError::WouldCycle { id });
        }
        // The others hold no cycle (each was checked), so this ends.
        let next = others().find(|other| other.id == id).ok_or(RouteError::NoSuchRoute { id })?;
        at = depth_of(&next.parameter);
    }
    Ok(())
}

/// `route` among `routes`, in the place of the one with its id if there is
/// one.
pub fn set(routes: &mut Vec<Route>, route: Route) -> Result<(), RouteError> {
    check(routes, &route)?;
    match routes.iter_mut().find(|each| each.id == route.id) {
        Some(was) => *was = route,
        None => routes.push(route),
    }
    Ok(())
}

/// Route `id` taken away, and those that moved its depth with it.
pub fn remove(routes: &mut Vec<Route>, id: u32) -> Result<(), RouteError> {
    if !routes.iter().any(|route| route.id == id) {
        return Err(RouteError::NoSuchRoute { id });
    }
    let mut gone = alloc::vec![id];
    while let Some(id) = gone.pop() {
        routes.retain(|route| {
            let moved_it = depth_of(&route.parameter) == Some(id);
            if moved_it {
                gone.push(route.id);
            }
            route.id != id && !moved_it
        });
    }
    Ok(())
}

/// `routes` in the order they can be [`set`] one by one: each after the one
/// whose depth it moves.
pub fn in_order(routes: &[Route]) -> impl Iterator<Item = &Route> {
    // How far it is from a parameter of the effect's own.
    let depth = |route: &Route| {
        let mut at = depth_of(&route.parameter);
        let mut far = 0;
        while let Some(id) = at.filter(|_| far < MOST) {
            far += 1;
            at = routes
                .iter()
                .find(|other| other.id == id)
                .and_then(|other| depth_of(&other.parameter));
        }
        far
    };
    (0..=MOST).flat_map(move |far| routes.iter().filter(move |route| depth(route) == far))
}

#[cfg(test)]
mod tests;
