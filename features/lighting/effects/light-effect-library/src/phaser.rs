//! A grandMA3 phaser as data, evaluated per frame by the runtime.
//!
//! ```lua
//! return {
//!   family = "intensity",
//!   about = "…",
//!   matricks = "wings 2",                -- a preset's name, or a table
//!   phaser = {
//!     speed = { beats = 4 },             -- one cycle; or { bpm = 30 }
//!     phase = { from = 0, to = 360 },    -- spread across the selection
//!     direction = "forward",             -- "backward", "bounce"
//!     width = 1,                         -- the share of the cycle the steps play
//!     accel = 0, decel = 0,              -- every step's default
//!     steps = {
//!       { Dimmer = 1, transition = 1, curve = "linear" },
//!       { Dimmer = 0 },
//!       { Pan = { rel = 30 } },          -- relative: added to what is set
//!     },
//!   },
//! }
//! ```
//!
//! Every attribute keys only off the steps that name it: a step that
//! doesn't name `Pan` holds the last `Pan` keyframe. A step moves to its
//! values over `transition` (its share of the step, 0 snaps, 1 never
//! holds), shaped by its `curve` and its `accel` and `decel` (0 to 1).

use std::collections::BTreeMap;

use fixture::Attribute;
use serde::{Deserialize, Serialize};

use crate::frame::{Fixture, Frame, FrameValue, attribute};
use crate::matricks::{Cell, FromTo};

/// One cycle's length.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Speed {
    /// Beats a cycle, on the song's beats.
    Beats(f32),
    /// Cycles a minute, on the wall clock.
    Bpm(f32),
}

impl Default for Speed {
    fn default() -> Self {
        Self::Beats(4.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    #[default]
    Forward,
    Backward,
    /// Out and back in one cycle.
    Bounce,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Curve {
    #[default]
    Linear,
    Sine,
    /// Jumps at the start of the step.
    Snap,
}

/// A keyframe's value: absolute, or `{ rel = v }` added to what is set.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Key {
    Absolute(f32),
    Relative { rel: f32 },
}

impl Key {
    const fn value(self) -> f32 {
        match self {
            Self::Absolute(v) | Self::Relative { rel: v } => v,
        }
    }

    const fn relative(self) -> bool {
        matches!(self, Self::Relative { .. })
    }
}

/// One step: keyframes by attribute name, and how it is reached.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct PhaserStep {
    #[serde(default)]
    pub transition: Option<f32>,
    #[serde(default)]
    pub curve: Option<Curve>,
    #[serde(default)]
    pub accel: Option<f32>,
    #[serde(default)]
    pub decel: Option<f32>,
    #[serde(flatten)]
    pub keys: BTreeMap<String, Key>,
}

/// A phaser.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Phaser {
    pub speed: Speed,
    pub phase: Option<FromTo>,
    pub direction: Direction,
    pub width: Option<f32>,
    pub accel: f32,
    pub decel: f32,
    pub transition: Option<f32>,
    pub steps: Vec<PhaserStep>,
}

impl Phaser {
    /// How far through its cycle the fixture in `cell` is at `frame`, 0
    /// to 1, after its speed, delay, phase and direction.
    #[must_use]
    pub fn position(&self, frame: &Frame<'_>, cell: &Cell) -> f32 {
        let secs = (frame.secs - cell.delay).max(0.0);
        let cycles = match self.speed {
            Speed::Beats(beats) if beats > 0.0 => {
                let delay_beats = cell.delay * frame.tempo / 60.0;
                (frame.beats - delay_beats).max(0.0) / beats
            }
            Speed::Beats(_) => 0.0,
            Speed::Bpm(bpm) => secs * bpm / 60.0,
        } * cell.speed;
        let u = (cycles - cell.phase / 360.0).rem_euclid(1.0);
        match self.direction {
            Direction::Forward => u,
            Direction::Backward => 1.0 - u,
            Direction::Bounce => 1.0 - (2.0 * u - 1.0).abs(),
        }
    }

    /// Every attribute's value at cycle position `u`.
    pub fn values(&self, u: f32, chan: u32, out: &mut Vec<FrameValue>) {
        self.values_of(u, chan, &self.written(), out);
    }

    /// The attributes its steps write, each by its name: what
    /// [`Phaser::values_of`] is given, made once.
    #[must_use]
    pub fn written(&self) -> Vec<(String, Attribute)> {
        let names: std::collections::BTreeSet<&String> = self.steps.iter().flat_map(|s| s.keys.keys()).collect();
        names.into_iter().map(|name| (name.clone(), attribute(name))).collect()
    }

    /// [`Phaser::values`] of the attributes in `written` ([`Phaser::written`]).
    pub fn values_of(&self, u: f32, chan: u32, written: &[(String, Attribute)], out: &mut Vec<FrameValue>) {
        let n = self.steps.len();
        if n == 0 {
            return;
        }
        let width = self.width.unwrap_or(1.0).clamp(f32::EPSILON, 1.0);
        // Past the width, the table rests on its first step.
        let u = if u < width { u / width } else { 0.0 };
        let span = u * len(n);
        let step = index(span.floor(), n);
        let progress = span - span.floor();
        for (name, attr) in written {
            let Some((to, at)) = self.key_at(name, step) else { continue };
            let reached = self.reached(at, step, progress);
            let value = match self.key_at(name, (at + n - 1) % n) {
                Some((from, _)) if reached < 1.0 => (to.value() - from.value()).mul_add(reached, from.value()),
                _ => to.value(),
            };
            out.push(FrameValue {
                chan,
                attr: attr.clone(),
                value,
                relative: to.relative(),
            });
        }
    }

    /// The keyframe of `name` that holds at `step`: the step's own, or the
    /// last one before it (wrapping), with the step it is on.
    fn key_at(&self, name: &str, step: usize) -> Option<(Key, usize)> {
        let n = self.steps.len();
        (0..n)
            .map(|back| (step + n - back) % n)
            .find_map(|i| self.steps.get(i)?.keys.get(name).map(|k| (*k, i)))
    }

    /// How far the move into keyframe step `at` has got, `progress`
    /// through step `now`: 1 once it has arrived.
    fn reached(&self, at: usize, now: usize, progress: f32) -> f32 {
        if at != now {
            return 1.0;
        }
        let Some(step) = self.steps.get(at) else { return 1.0 };
        let transition = step.transition.or(self.transition).unwrap_or(1.0).clamp(0.0, 1.0);
        if transition <= 0.0 || step.curve == Some(Curve::Snap) {
            return 1.0;
        }
        let t = (progress / transition).clamp(0.0, 1.0);
        let t = match step.curve.unwrap_or_default() {
            Curve::Sine => 0.5 - 0.5 * (t * std::f32::consts::PI).cos(),
            Curve::Linear | Curve::Snap => t,
        };
        shape(t, step.accel.unwrap_or(self.accel), step.decel.unwrap_or(self.decel))
    }

    /// One frame of the phaser over `fixtures`, each with its cell.
    pub fn frame(&self, frame: &Frame<'_>, fixtures: &[Fixture<'_>], cells: &[Cell], out: &mut Vec<FrameValue>) {
        self.frame_of(frame, fixtures, cells, &self.written(), out);
    }

    /// [`Phaser::frame`] of the attributes in `written` ([`Phaser::written`]).
    pub fn frame_of(
        &self,
        frame: &Frame<'_>,
        fixtures: &[Fixture<'_>],
        cells: &[Cell],
        written: &[(String, Attribute)],
        out: &mut Vec<FrameValue>,
    ) {
        for (fixture, cell) in fixtures.iter().zip(cells) {
            self.values_of(self.position(frame, cell), fixture.chan, written, out);
        }
    }
}

/// Accel bends the start of a move slow, decel its end, each 0 to 1.
fn shape(t: f32, accel: f32, decel: f32) -> f32 {
    let accel = accel.clamp(0.0, 1.0);
    let decel = decel.clamp(0.0, 1.0);
    let t = t.powf(3.0f32.mul_add(accel, 1.0));
    1.0 - (1.0 - t).powf(3.0f32.mul_add(decel, 1.0))
}

fn len(n: usize) -> f32 {
    f32::from(u16::try_from(n).unwrap_or(u16::MAX))
}

fn index(at: f32, n: usize) -> usize {
    let mut i = 0;
    while i + 1 < n && len(i + 1) <= at {
        i += 1;
    }
    i
}

/// The attribute names a phaser writes, for what a fixture can take.
#[must_use]
pub fn attributes(phaser: &Phaser) -> Vec<Attribute> {
    let names: std::collections::BTreeSet<&String> = phaser.steps.iter().flat_map(|s| s.keys.keys()).collect();
    names.into_iter().map(|n| attribute(n)).collect()
}
