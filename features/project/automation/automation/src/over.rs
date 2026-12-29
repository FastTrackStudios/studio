//! "Only here": a parameter with a value of its own over some parts of the
//! song (the guitars up in the second chorus), and as it is everywhere else.
//!
//! It is an ordinary ride, so everything that plays or draws one knows it:
//! level over each part, level at rest between them, a short ramp at every
//! edge, every point written by [`Author::Sections`]. [`Envelope::parts`]
//! reads the parts back out of it, and [`Over::set_on`] writes it again
//! from them, so setting a part twice sets it once, two parts that touch
//! go straight from one value to the next, and a part taken away leaves
//! nothing behind. A ride anybody has drawn on isn't one of these: it is
//! left alone, and setting a part of it refused.
//!
//! Times here are seconds. The project turns a ride counted in beats into
//! seconds and back.

use alloc::{vec, vec::Vec};

use curve::Point;
use parameters::{Address, Holder};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::edits::Span;
use crate::stretch::is_continuous;
use crate::{Author, AutomationError, Envelope, EnvelopeId, EnvelopeTime, PointId};

/// How long before a part's first beat its value is reached: a hit played a
/// little early has it already.
pub const LEAD: f64 = 0.025;

/// How long a strip's control takes to get there: shorter than a sixteenth
/// at any song's tempo, so the last hit before the edge keeps its level.
const STRIP_RAMP: f64 = 0.060;

/// How long an effect's parameter takes: some take a new value once a block.
const EFFECT_RAMP: f64 = 0.150;

/// Two edges this near are one.
const NEAR: f64 = 1e-3;

/// One parameter, and its value over some parts of the song.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Over {
    pub address: Address,
    /// What it plays in the rest of the song, in its envelope's units: a
    /// ride plays the whole song, so it has to say (a trim volume: 1).
    pub rest: f64,
    /// A switch or a choice: it changes at once, as the ramps of what it is
    /// turned with begin.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub step: bool,
    /// The parts that change; the others keep what they have.
    pub parts: Vec<Part>,
}

/// A stretch of the song, in seconds, and a parameter's value over it, in
/// its envelope's units. No value: what it is in the rest of the song.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Part {
    pub from: f64,
    pub to: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
}

/// A part that has a value of its own.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Held {
    pub from: f64,
    pub to: f64,
    pub value: f64,
}

/// A ride written part by part, and where its parts are now, in seconds:
/// all of them, so one left out is gone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Carried {
    pub id: EnvelopeId,
    pub held: Vec<Held>,
}

/// A ride as the parts it was written from: in time order, apart or
/// touching, none at the value it rests at.
#[derive(Debug, Clone, PartialEq)]
pub struct Parts {
    pub rest: f64,
    pub step: bool,
    pub held: Vec<Held>,
}

/// How a ride of one parameter changes at an edge.
#[derive(Debug, Clone, Copy)]
struct Edge {
    ramp: f64,
    /// How long before the edge a step comes: as the ramps beside it begin.
    step: f64,
}

impl Edge {
    fn of(address: &Address) -> Edge {
        match address.holder {
            Holder::Slot(_) => Edge {
                ramp: EFFECT_RAMP,
                step: LEAD + EFFECT_RAMP,
            },
            Holder::Track(_)
            | Holder::Send(_)
            | Holder::Item(_)
            | Holder::Take { .. }
            | Holder::Master
            | Holder::Project
            | Holder::Lighting
            | Holder::Video => Edge {
                ramp: STRIP_RAMP,
                step: LEAD,
            },
        }
    }
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= NEAR
}

impl Parts {
    #[must_use]
    pub fn new(rest: f64) -> Parts {
        Parts {
            rest,
            step: false,
            held: Vec::new(),
        }
    }

    /// The value over `span`: the one in the middle of it, so a ride whose
    /// section has since been moved a little still answers for it. `None`
    /// where it rests.
    #[must_use]
    pub fn over(&self, span: Span) -> Option<f64> {
        let middle = f64::midpoint(span.from, span.to);
        self.held
            .iter()
            .find(|held| held.from <= middle && middle < held.to)
            .map(|held| held.value)
    }

    /// Move existing levels without letting a caller introduce a new one.
    ///
    /// # Errors
    /// A span is invalid or its value did not belong to this ride.
    pub fn carried(&self, held: &[Held]) -> Result<Parts, AutomationError> {
        for part in held {
            Span {
                from: part.from,
                to: part.to,
            }
            .check()?;
            if !self.held.iter().any(|old| old.value == part.value) {
                return Err(AutomationError::ValueOutOfRange { value: part.value });
            }
        }
        Ok(self.at(held))
    }

    /// These parts at `held` instead, a later one over an earlier.
    #[must_use]
    pub fn at(&self, held: &[Held]) -> Parts {
        let mut parts = Parts {
            held: Vec::new(),
            ..self.clone()
        };
        for held in held.iter().filter(|held| held.to - held.from.max(0.0) > NEAR) {
            let from = held.from.max(0.0);
            parts.held = without(&parts.held, Span { from, to: held.to });
            parts.held.push(Held { from, ..*held });
        }
        parts.settle();
        parts
    }

    /// Whether these are parts of `was` somewhere else: no value that wasn't
    /// there.
    #[must_use]
    pub fn only_moved(&self, was: &Parts) -> bool {
        self.rest == was.rest && self.held.iter().all(|held| was.held.iter().any(|old| old.value == held.value))
    }

    /// `part` set, whatever was there.
    fn set(&mut self, part: Part) -> Result<(), AutomationError> {
        let span = Span {
            from: part.from.max(0.0),
            to: part.to,
        }
        .check()?;
        if span.to - span.from <= NEAR {
            return Err(AutomationError::BackwardsRange {
                from: part.from,
                to: part.to,
            });
        }
        self.held = without(&self.held, span);
        if let Some(value) = part.value {
            self.held.push(Held {
                from: span.from,
                to: span.to,
                value,
            });
        }
        Ok(())
    }

    /// In time order, touching parts of one value one, and none at rest.
    fn settle(&mut self) {
        let rest = self.rest;
        self.held.retain(|held| held.value != rest && held.to - held.from > NEAR);
        self.held.sort_by(|a, b| a.from.total_cmp(&b.from));
        self.held.dedup_by(|later, one| {
            let same = one.value == later.value && near(one.to, later.from);
            if same {
                one.to = later.to;
            }
            same
        });
    }

    /// `span` of the song gone; closed up, what follows comes back by it.
    pub fn cut(&mut self, span: Span, close: bool) {
        let back = if close { span.to - span.from } else { 0.0 };
        self.held = without(&self.held, span);
        for held in self.held.iter_mut().filter(|held| held.from >= span.to - NEAR) {
            held.from -= back;
            held.to -= back;
        }
        self.settle();
    }

    /// `by` seconds put in at `from`: what follows moves, and a part it is
    /// put into, or at the end of, grows by it as its section does. Below 0, as many taken out there.
    pub fn shift(&mut self, from: f64, by: f64) {
        if by < 0.0 {
            return self.cut(Span { from, to: from - by }, true);
        }
        for held in &mut self.held {
            if held.to >= from - NEAR {
                held.to += by;
            }
            if held.from >= from - NEAR {
                held.from += by;
            }
        }
    }

    /// The ride: level over each part, level at rest between them.
    fn points(&self, address: &Address) -> Vec<Point> {
        let Edge { ramp, step } = Edge::of(address);
        let mut points = Vec::new();
        // From one value to another over the ramp before `edge`, which takes
        // no more than half of what is on either side of it.
        let mut turn = |edge: f64, from: f64, to: f64, room: f64| {
            let (start, end) = if self.step {
                let at = (edge - if to == self.rest { LEAD } else { step.min(LEAD + room / 2.0) }).max(0.0);
                (at, at)
            } else {
                let end = (edge - LEAD).max(0.0);
                ((end - ramp.min(room / 2.0)).max(0.0), end)
            };
            points.push(Point::new(start, from));
            points.push(Point::new(end, to));
        };
        for (n, held) in self.held.iter().enumerate() {
            let before = n.checked_sub(1).map(|n| self.held[n]);
            let after = self.held.get(n + 1);
            let long = held.to - held.from;
            let joined = before.is_some_and(|before| near(before.to, held.from));
            if !joined && held.from > LEAD + NEAR {
                let gap = held.from - before.map_or(LEAD, |before| before.to);
                turn(held.from, self.rest, held.value, long.min(gap));
            }
            match after.filter(|after| near(held.to, after.from)) {
                Some(after) => turn(held.to, held.value, after.value, long.min(after.to - after.from)),
                None => turn(
                    held.to,
                    held.value,
                    self.rest,
                    long.min(after.map_or(f64::INFINITY, |after| after.from - held.to)),
                ),
            }
        }
        // One that begins with the song has nothing to come from.
        if let Some(first) = self.held.first().filter(|first| first.from <= LEAD + NEAR) {
            points.insert(0, Point::new(0.0, first.value));
        }
        points
    }
}

/// `held` with nothing in `span`.
fn without(held: &[Held], span: Span) -> Vec<Held> {
    held.iter()
        .flat_map(|held| {
            [
                Held {
                    to: held.to.min(span.from),
                    ..*held
                },
                Held {
                    from: held.from.max(span.to),
                    ..*held
                },
            ]
        })
        .filter(|held| held.to - held.from > NEAR)
        .collect()
}

impl Envelope {
    /// The parts this ride was written from, when it is one [`Over`] writes
    /// and nobody has drawn on it since. One with no points has none, and
    /// rests anywhere (`None` too).
    #[must_use]
    pub fn parts(&self) -> Option<Parts> {
        let last = self.points.last()?;
        if self.point_ids.len() != self.points.len() || self.point_ids.iter().any(|id| self.author_of(*id) != Author::Sections) {
            return None;
        }
        let edge = Edge::of(&self.target);
        let mut parts = Parts::new(last.value);
        let mut from = 0;
        while from < self.points.len() {
            let value = self.points[from].value;
            let end = from + self.points[from..].iter().take_while(|point| point.value == value).count();
            let (before, after) = (from.checked_sub(1).map(|n| self.points[n]), self.points.get(end));
            // A level has two ends, but for the rest the ride begins and
            // ends in: a point alone is a peak somebody drew.
            if end - from < 2 && !(value == parts.rest && (before.is_none() || after.is_none())) {
                return None;
            }
            if value != parts.rest {
                let after = after?;
                // A step comes where the ramps beside it begin.
                let stepped = |a: &Point, b: &Point| a.at == b.at;
                let start = self.points[from];
                let on_step = before.is_some_and(|before| stepped(&before, &start));
                let off_step = stepped(&self.points[end - 1], after);
                parts.step |= off_step;
                parts.held.push(Held {
                    from: match before {
                        None => 0.0,
                        Some(_) if on_step => start.at + edge.step,
                        Some(_) => start.at + LEAD,
                    },
                    to: after.at + if off_step && after.value != parts.rest { edge.step } else { LEAD },
                    value,
                });
            }
            from = end;
        }
        Some(parts)
    }

    /// Written again from `parts`: a point that stays at its time keeps its id.
    fn write_parts(&mut self, mut parts: Parts) {
        parts.settle();
        parts.step |= !is_continuous(self);
        let points = parts.points(&self.target);
        let mut was: Vec<(PointId, f64)> = self.identified().map(|(id, point)| (id, point.at)).collect();
        let mut next = self.next_point_id().0;
        self.point_ids = points
            .iter()
            .map(|point| match was.iter().position(|(_, at)| *at == point.at) {
                Some(n) => was.remove(n).0,
                None => {
                    next += 1;
                    PointId(next - 1)
                }
            })
            .collect();
        self.points = points;
        self.authors = self.point_ids.iter().map(|id| (*id, Author::Sections)).collect();
    }

    /// `change` made to the parts of a ride written from parts; whether it
    /// was one (counted in seconds), so there is nothing left to do.
    pub(crate) fn change_parts(&mut self, change: impl FnOnce(&mut Parts)) -> bool {
        if self.time != EnvelopeTime::Seconds {
            return false;
        }
        let Some(mut parts) = self.parts() else { return false };
        change(&mut parts);
        self.write_parts(parts);
        true
    }

    /// This ride, counted in seconds, written from `parts`. What it is
    /// otherwise (its lane, whether it is bypassed) stays.
    #[must_use]
    pub fn with_parts(mut self, parts: Parts) -> Envelope {
        self.write_parts(parts);
        self
    }
}

impl Over {
    /// `envelope`, its parameter's, with these parts set.
    ///
    /// # Errors
    /// Somebody has drawn on it, or a part has no length.
    pub(crate) fn set_on(&self, envelope: &mut Envelope) -> Result<(), AutomationError> {
        let mut parts = if envelope.points.is_empty() {
            Parts::new(self.rest)
        } else {
            envelope.parts().ok_or(AutomationError::RiddenByHand { id: envelope.id })?
        };
        (parts.rest, parts.step) = (self.rest, self.step);
        for part in &self.parts {
            parts.set(*part)?;
        }
        envelope.write_parts(parts);
        // One switched off plays nothing, and this is to be heard.
        envelope.bypassed &= self.parts.iter().all(|part| part.value.is_none());
        envelope.check()
    }

    /// The one part `span` of `address` at `value`.
    #[must_use]
    pub fn one(address: Address, rest: f64, span: Span, value: Option<f64>) -> Over {
        Over {
            address,
            rest,
            step: false,
            parts: vec![Part {
                from: span.from,
                to: span.to,
                value,
            }],
        }
    }
}
