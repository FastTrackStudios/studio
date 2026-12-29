//! Editing points as values and rules (automation 03): what a selection
//! is, what a span is, and one pure `plan_*` function per edit, so a lane
//! previews a drag with the same code `Automation::apply` runs.
//!
//! **Values move in the parameter's own space** ([`to_space`]): a strip's
//! gain in dB (so +3 dB is +3 dB at any level), everything else as stored
//! (a pan's balance, a normalized position). Results are held in the
//! parameter's range (bulk edits clamp; a typed single value is refused by
//! `add_point`/`move_point` instead).
//!
//! **Edits bounded by a span leave the curve outside it alone**: before
//! the edit, a point is put at each edge carrying the value the curve has
//! there ([`pin_edges`]).

use alloc::vec::Vec;

use curve::{Point, Shape};
use parameters::{Address, ParameterId, Unit, strip};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{AutomationError, Envelope, EnvelopeId, PointId, range};

/// Some of one envelope's points, by id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PointSet {
    pub envelope: EnvelopeId,
    pub ids: Vec<PointId>,
}

/// A stretch of an envelope's time, `from` up to `to` (in its count).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Span {
    pub from: f64,
    pub to: f64,
}

impl Span {
    pub fn check(self) -> Result<Span, AutomationError> {
        if !(self.from.is_finite() && self.to.is_finite()) || self.to < self.from {
            return Err(AutomationError::BackwardsRange {
                from: self.from,
                to: self.to,
            });
        }
        Ok(self)
    }

    fn holds(self, at: f64) -> bool {
        (self.from..=self.to).contains(&at)
    }
}

/// What a scale or a compression is centred on, in the parameter's space.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Pivot {
    /// The lowest selected value.
    Min,
    /// The highest.
    Max,
    /// Halfway between them.
    Centre,
    /// This value (dB on a strip's gain).
    Value(f64),
    /// The first selected point's.
    FirstPoint,
    /// The last selected point's.
    LastPoint,
}

/// How a copy between parameters carries values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Convert {
    /// Along each range, 0 to 1 (a filter's sweep onto a send's level).
    Normalised,
    /// As they are: only between parameters of one unit (a volume onto a
    /// send's volume keeps its decibels).
    Plain,
}

/// The lowest dB a gain is edited at: what 0 (−inf) becomes, and back.
const FLOOR_DB: f64 = -150.0;

/// Whether the parameter at `address` is a strip's gain, edited in dB.
#[must_use]
pub fn is_gain(address: &Address) -> bool {
    matches!(&address.parameter, ParameterId::Name(name)
        if strip::describe(address.holder, name).is_some_and(|parameter| parameter.unit == Unit::Gain))
}

/// `value` as edits move it: a strip gain in dB, anything else as it is.
#[must_use]
pub fn to_space(address: &Address, value: f64) -> f64 {
    if is_gain(address) {
        if value <= 0.0 {
            FLOOR_DB
        } else {
            (20.0 * libm_log10(value)).max(FLOOR_DB)
        }
    } else {
        value
    }
}

/// Back from [`to_space`], held in the parameter's range.
#[must_use]
pub fn from_space(address: &Address, value: f64) -> f64 {
    let (low, high) = range(address);
    let plain = if is_gain(address) {
        if value <= FLOOR_DB { 0.0 } else { libm_exp10(value / 20.0) }
    } else {
        value
    };
    if plain.is_nan() { low } else { plain.clamp(low, high) }
}

/// The positions of `ids` in `envelope`, in time order; refused when one
/// isn't there or there are none.
fn positions(envelope: &Envelope, ids: &[PointId]) -> Result<Vec<usize>, AutomationError> {
    if ids.is_empty() {
        return Err(AutomationError::EmptySelection);
    }
    let mut at: Vec<usize> = ids
        .iter()
        .map(|id| envelope.index_of(*id).ok_or(AutomationError::NoSuchPointId { point: *id }))
        .collect::<Result<_, _>>()?;
    at.sort_unstable();
    at.dedup();
    Ok(at)
}

/// The envelope with its points put back in time order (ids with them; ties
/// keep id order), after an edit moved times.
fn sorted(mut envelope: Envelope) -> Envelope {
    let mut pairs: Vec<(PointId, Point)> = envelope.point_ids.iter().copied().zip(envelope.points.iter().copied()).collect();
    pairs.sort_by(|a, b| a.1.at.total_cmp(&b.1.at).then(a.0.cmp(&b.0)));
    envelope.point_ids = pairs.iter().map(|(id, _)| *id).collect();
    envelope.points = pairs.into_iter().map(|(_, point)| point).collect();
    envelope
}

/// The envelope as its points stand, one after another, at times that
/// never go back: points that share a time are given their ids in that
/// order, since by id is how a reader puts them.
fn seamed(mut envelope: Envelope) -> Envelope {
    let mut from = 0;
    while from < envelope.points.len() {
        let at = envelope.points[from].at;
        let more = envelope.points[from..].iter().take_while(|point| point.at == at).count();
        envelope.point_ids[from..from + more].sort_unstable();
        from += more;
    }
    envelope
}

/// How many straight lines a bent segment is drawn on in where it's cut.
const BENT: u32 = 32;

/// The segment `at` is inside of, drawn in straight lines when it's bent:
/// cut in two of its own shape, each half would be another curve.
fn straightened(envelope: &mut Envelope, at: f64) {
    let after = envelope.points.partition_point(|point| point.at < at);
    let (Some(start), Some(end)) = (after.checked_sub(1), envelope.points.get(after).map(|point| point.at)) else {
        return;
    };
    let from = envelope.points[start];
    if end <= at || matches!(from.shape, Shape::Linear | Shape::Square) {
        return;
    }
    let lines: Vec<Point> = (1..BENT)
        .filter_map(|n| {
            let at = from.at + (end - from.at) * f64::from(n) / f64::from(BENT);
            Some(Point::new(at, envelope.value_at(at)?))
        })
        .collect();
    (envelope.points[start].shape, envelope.points[start].tension) = (Shape::Linear, 0.0);
    for point in lines {
        let id = envelope.next_point_id();
        envelope.insert(id, point);
    }
}

/// `envelope` with a point at each edge of `span` carrying the value the
/// curve has there (none added where a point already sits, or where the
/// curve has no points at all), so an edit inside cannot move the curve
/// outside.
#[must_use]
pub fn pin_edges(envelope: &Envelope, span: Span) -> Envelope {
    let mut pinned = envelope.clone();
    // A curve made on the way to something else has none yet.
    pinned.number_points();
    for edge in [span.from, span.to] {
        if pinned.points.iter().any(|point| point.at == edge) {
            continue;
        }
        let Some(value) = envelope.value_at(edge) else { continue };
        straightened(&mut pinned, edge);
        if pinned.points.iter().any(|point| point.at == edge) {
            continue;
        }
        // The edge carries the segment's own shape on, so the curve before it is unchanged.
        let shape = pinned
            .points
            .iter()
            .rev()
            .find(|point| point.at < edge)
            .map_or(Shape::Linear, |point| point.shape);
        let id = pinned.next_point_id();
        pinned.insert(
            id,
            Point {
                shape,
                ..Point::new(edge, value)
            },
        );
    }
    pinned
}

/// Selected points moved `by_time` and `by_value` (in the parameter's
/// space). A moved point passes its neighbours; nothing is pushed.
pub fn plan_move(envelope: &Envelope, ids: &[PointId], by_time: f64, by_value: f64) -> Result<Envelope, AutomationError> {
    let at = positions(envelope, ids)?;
    let mut next = envelope.clone();
    for n in at {
        let point = &mut next.points[n];
        point.at += by_time;
        point.value = from_space(&envelope.target, to_space(&envelope.target, point.value) + by_value);
    }
    Ok(sorted(next))
}

/// Selected points' times mapped from `span` onto `to` (a stretch or a squeeze).
pub fn plan_stretch(envelope: &Envelope, ids: &[PointId], span: Span, to: Span) -> Result<Envelope, AutomationError> {
    let (span, to) = (span.check()?, to.check()?);
    let at = positions(envelope, ids)?;
    let length = span.to - span.from;
    let mut next = envelope.clone();
    for n in at {
        let point = &mut next.points[n];
        let f = if length > 0.0 { (point.at - span.from) / length } else { 0.0 };
        point.at = to.from + f * (to.to - to.from);
    }
    Ok(sorted(next))
}

fn pivot_value(envelope: &Envelope, at: &[usize], pivot: Pivot) -> f64 {
    let values: Vec<f64> = at.iter().map(|n| to_space(&envelope.target, envelope.points[*n].value)).collect();
    let low = values.iter().copied().fold(f64::INFINITY, f64::min);
    let high = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    match pivot {
        Pivot::Min => low,
        Pivot::Max => high,
        Pivot::Centre => (low + high) / 2.0,
        Pivot::Value(value) => value,
        Pivot::FirstPoint => values[0],
        Pivot::LastPoint => values[values.len() - 1],
    }
}

fn plan_values(envelope: &Envelope, ids: &[PointId], change: impl Fn(f64, f64, usize) -> f64) -> Result<Envelope, AutomationError> {
    let at = positions(envelope, ids)?;
    let mut next = envelope.clone();
    for (place, n) in at.iter().enumerate() {
        let point = &mut next.points[*n];
        let value = change(to_space(&envelope.target, point.value), point.at, place);
        point.value = from_space(&envelope.target, value);
    }
    Ok(next)
}

/// Selected values scaled by `factor` about `pivot` (in the parameter's space).
pub fn plan_scale(envelope: &Envelope, ids: &[PointId], factor: f64, pivot: Pivot) -> Result<Envelope, AutomationError> {
    let at = positions(envelope, ids)?;
    let centre = pivot_value(envelope, &at, pivot);
    plan_values(envelope, ids, |value, _, _| centre + (value - centre) * factor)
}

/// Selected values offset by `by` (dB on a strip's gain).
pub fn plan_offset(envelope: &Envelope, ids: &[PointId], by: f64) -> Result<Envelope, AutomationError> {
    plan_values(envelope, ids, |value, _, _| value + by)
}

/// Selected values compressed towards `pivot` by `ratio` (2 halves every
/// distance from it; below 1 expands).
pub fn plan_compress(envelope: &Envelope, ids: &[PointId], ratio: f64, pivot: Pivot) -> Result<Envelope, AutomationError> {
    if !(ratio.is_finite() && ratio > 0.0) {
        return Err(AutomationError::BadRatio { ratio });
    }
    plan_scale(envelope, ids, 1.0 / ratio, pivot)
}

/// Selected values tilted: offset by `left_by` at the first selected point,
/// `right_by` at the last, and in proportion to time between (REAPER's
/// area tilt).
pub fn plan_tilt(envelope: &Envelope, ids: &[PointId], left_by: f64, right_by: f64) -> Result<Envelope, AutomationError> {
    let at = positions(envelope, ids)?;
    let (first, last) = (envelope.points[at[0]].at, envelope.points[at[at.len() - 1]].at);
    plan_values(envelope, ids, |value, time, _| {
        let f = if last > first { (time - first) / (last - first) } else { 0.0 };
        value + left_by + (right_by - left_by) * f
    })
}

/// Selected points' segments given `shape` (and `tension`, when given).
pub fn plan_shapes(envelope: &Envelope, ids: &[PointId], shape: Shape, tension: Option<f64>) -> Result<Envelope, AutomationError> {
    if let Some(tension) = tension.filter(|tension| !(-1.0..=1.0).contains(tension)) {
        return Err(AutomationError::TensionOutOfRange { tension });
    }
    let at = positions(envelope, ids)?;
    let mut next = envelope.clone();
    for n in at {
        next.points[n].shape = shape;
        if let Some(tension) = tension {
            next.points[n].tension = tension;
        }
    }
    Ok(next)
}

/// One segment from `from` to `to` in `shape`: what lay between them goes.
pub fn plan_ramp(envelope: &Envelope, from: PointId, to: PointId, shape: Shape) -> Result<Envelope, AutomationError> {
    let a = envelope.index_of(from).ok_or(AutomationError::NoSuchPointId { point: from })?;
    let b = envelope.index_of(to).ok_or(AutomationError::NoSuchPointId { point: to })?;
    let (a, b) = (a.min(b), a.max(b));
    let mut next = envelope.clone();
    for n in (a + 1..b).rev() {
        next.remove(n);
    }
    next.points[a].shape = shape;
    Ok(next)
}

/// The points `ids` (or every point in `span`, or all) that `curve::thin`
/// drops at `tolerance` (in the parameter's space), removed.
pub fn plan_thin(envelope: &Envelope, ids: Option<&[PointId]>, span: Option<Span>, tolerance: f64) -> Result<Envelope, AutomationError> {
    let chosen: Vec<usize> = match (ids, span) {
        (Some(ids), _) => positions(envelope, ids)?,
        (None, Some(span)) => {
            let span = span.check()?;
            (0..envelope.points.len()).filter(|n| span.holds(envelope.points[*n].at)).collect()
        }
        (None, None) => (0..envelope.points.len()).collect(),
    };
    let points: Vec<Point> = chosen.iter().map(|n| envelope.points[*n]).collect();
    let keep = thinned(envelope, &points, tolerance);
    let mut next = envelope.clone();
    for (n, kept) in chosen.iter().zip(keep).rev() {
        if !kept {
            next.remove(*n);
        }
    }
    Ok(next)
}

/// Which of `points` `envelope` needs for its curve, as it's played, to stay
/// within `tolerance` of each of them, in the space it's edited in: a gain
/// is judged in dB, though it runs straight in amplitude (or along the
/// fader) from one point to the next, which bows up between two far apart.
#[must_use]
pub fn thinned(envelope: &Envelope, points: &[Point], tolerance: f64) -> Vec<bool> {
    let space = |value: f64| to_space(&envelope.target, value);
    curve::thin_by(points, tolerance, |from, to, point| {
        let played = crate::value_between(envelope.scaling, from, to, point.at).unwrap_or(to.value);
        (space(point.value) - space(played)).abs()
    })
}

/// Two times this close are one, rounded: 0.4 less 0.3 isn't 0.1.
const ROUNDING: f64 = 1e-9;

/// `at`, moved back to `from` or after it: on it when it's that near.
fn landed(at: f64, from: f64) -> f64 {
    if at - from < ROUNDING { from } else { at }
}

/// What the curve does from `from` on moved `by` in time (a ripple: `by`
/// below 0 pulls it back, and a point pulled to before `from` is dropped).
/// A point is pinned at `from` first, so the curve up to it is unchanged;
/// what opens up holds the value there, and what was at `from` has it
/// where it now is.
pub fn plan_shift(envelope: &Envelope, from: f64, by: f64) -> Result<Envelope, AutomationError> {
    if !(from.is_finite() && by.is_finite()) {
        return Err(AutomationError::NotATime { at: from + by });
    }
    let mut next = pin_edges(envelope, Span { from, to: from });
    if by > 0.0 {
        // Where the curve jumps at `from`, the jump moves with what follows.
        let Some(edge) = next.points.iter().position(|point| point.at == from) else {
            return Ok(next);
        };
        for point in &mut next.points[edge + 1..] {
            point.at += by;
        }
        let there = next.points[edge];
        let id = next.next_point_id();
        next.point_ids.insert(edge + 1, id);
        next.points.insert(edge + 1, Point { at: from + by, ..there });
        (next.points[edge].shape, next.points[edge].tension) = (Shape::Linear, 0.0);
        return Ok(seamed(next));
    }
    let mut n = 0;
    while n < next.points.len() {
        if next.points[n].at > from {
            let moved = next.points[n].at + by;
            if moved < from - ROUNDING {
                next.remove(n);
                continue;
            }
            next.points[n].at = landed(moved, from);
        }
        n += 1;
    }
    Ok(seamed(next))
}

/// The points in `span` deleted, edges pinned so the curve outside is
/// unchanged; with `close`, what follows moves back by the span's length.
pub fn plan_cut(envelope: &Envelope, span: Span, close: bool) -> Result<Envelope, AutomationError> {
    let span = span.check()?;
    let mut next = pin_edges(envelope, span);
    let mut n = 0;
    while n < next.points.len() {
        let at = next.points[n].at;
        if at > span.from && at < span.to {
            next.remove(n);
        } else {
            n += 1;
        }
    }
    if close {
        let length = span.to - span.from;
        // The edge at `to` lands on the one at `from`, after it: the later keeps the jump.
        for point in next.points.iter_mut().filter(|point| point.at >= span.to) {
            point.at = landed(point.at - length, span.from);
        }
    }
    Ok(seamed(next))
}

/// The points of `envelope` in `span` (edges pinned), moved to start at 0:
/// what a copy carries.
#[must_use]
pub fn take_span(envelope: &Envelope, span: Span) -> Vec<Point> {
    let pinned = pin_edges(envelope, span);
    pinned
        .points
        .iter()
        .filter(|point| span.holds(point.at))
        .map(|point| Point {
            at: point.at - span.from,
            ..*point
        })
        .collect()
}

/// Offset a section in editing units, retaining the original curve on
/// both sides. Even a selection entirely inside a ramp has two edges.
pub fn trim_seconds(envelope: &Envelope, tempo: &tempo_map::TempoMap, seconds: Span, by: f64) -> Option<crate::AutomationAction> {
    seconds.check().ok()?;
    if envelope.points.is_empty() || !by.is_finite() || by == 0. {
        return None;
    }
    let time = |s| match envelope.time {
        crate::EnvelopeTime::Seconds => s,
        crate::EnvelopeTime::Beats => tempo.beats_at(time::Seconds(s)).0,
    };
    let span = Span {
        from: time(seconds.from),
        to: time(seconds.to),
    };
    let mut points = take_span(envelope, span);
    for point in &mut points {
        if point.value != 0. || !is_gain(&envelope.target) {
            point.value = from_space(&envelope.target, to_space(&envelope.target, point.value) + by);
        }
    }
    Some(crate::AutomationAction::PasteSpan {
        id: envelope.id,
        points,
        at: span.from,
        replace: true,
    })
}

/// `points` (from 0) carried from `from` onto `to`'s values, by `convert`.
pub fn convert_points(points: &[Point], from: &Address, to: &Address, convert: Convert) -> Result<Vec<Point>, AutomationError> {
    let unit = |address: &Address| match &address.parameter {
        ParameterId::Name(name) => strip::describe(address.holder, name).map(|parameter| parameter.unit),
        ParameterId::Number(_) => None,
    };
    let normal = |address: &Address, value: f64| match &address.parameter {
        ParameterId::Name(name) => strip::describe(address.holder, name).map_or(value, |parameter| parameter.normalize(value).get()),
        ParameterId::Number(_) => value,
    };
    let plain = |address: &Address, value: f64| match &address.parameter {
        ParameterId::Name(name) => {
            strip::describe(address.holder, name).map_or(value, |parameter| parameter.plain(parameters::Normalized::new(value)))
        }
        ParameterId::Number(_) => value,
    };
    match convert {
        Convert::Plain => {
            if unit(from) != unit(to) {
                return Err(AutomationError::CannotConvert);
            }
            let (low, high) = range(to);
            Ok(points
                .iter()
                .map(|point| Point {
                    value: point.value.clamp(low, high),
                    ..*point
                })
                .collect())
        }
        Convert::Normalised => Ok(points
            .iter()
            .map(|point| Point {
                value: plain(to, normal(from, point.value)),
                ..*point
            })
            .collect()),
    }
}

/// `points` (from 0) laid into `envelope` at `at`: with `replace`, what was
/// under them goes first (edges pinned); new points get new ids.
#[must_use]
pub fn plan_paste(envelope: &Envelope, points: &[Point], at: f64, replace: bool) -> Envelope {
    let length = points.iter().map(|point| point.at).fold(0.0, f64::max);
    let mut next = if replace {
        let span = Span { from: at, to: at + length };
        let mut pinned = pin_edges(envelope, span);
        let mut n = 0;
        while n < pinned.points.len() {
            // Strictly inside: the pinned edges stay, and what's laid on them jumps from there.
            let at = pinned.points[n].at;
            if at > span.from && at < span.to {
                pinned.remove(n);
            } else {
                n += 1;
            }
        }
        pinned
    } else {
        envelope.clone()
    };
    let end = at + length;
    for point in points {
        let id = next.next_point_id();
        let placed = Point {
            at: point.at + at,
            ..*point
        };
        if replace && placed.at == end && length > 0.0 {
            // On the trailing edge: before the pinned point, so the curve
            // after the span is the one that was there.
            let place = next.points.partition_point(|other| other.at < placed.at);
            next.points.insert(place, placed);
            next.point_ids.insert(place, id);
        } else {
            next.insert(id, placed);
        }
    }
    seamed(next)
}

// `core` has no log10 or 10^x for f64; the same series `parameters` uses
// are not public, so these two are written out (a copy; contract-allow has
// no libm).
fn libm_log10(x: f64) -> f64 {
    ln(x) / core::f64::consts::LN_10
}

fn libm_exp10(y: f64) -> f64 {
    exp(y * core::f64::consts::LN_10)
}

fn ln(x: f64) -> f64 {
    let bits = x.to_bits();
    let mut exponent = ((bits >> 52) & 0x7ff) as i64 - 1023;
    let mut mantissa = f64::from_bits((bits & 0x000f_ffff_ffff_ffff) | (1023 << 52));
    if mantissa > core::f64::consts::SQRT_2 {
        mantissa /= 2.0;
        exponent += 1;
    }
    let s = (mantissa - 1.0) / (mantissa + 1.0);
    let s2 = s * s;
    let (mut term, mut sum) = (s, 0.0);
    for n in 0..24 {
        sum += term / f64::from(2 * n + 1);
        term *= s2;
    }
    2.0 * sum + exponent as f64 * core::f64::consts::LN_2
}

fn exp(y: f64) -> f64 {
    let k = {
        let x = y / core::f64::consts::LN_2 + 0.5;
        let whole = x as i64 as f64;
        if whole > x { whole - 1.0 } else { whole }
    };
    let r = y - k * core::f64::consts::LN_2;
    let (mut term, mut sum) = (1.0, 1.0);
    for n in 1..24 {
        term *= r / f64::from(n);
        sum += term;
    }
    sum * f64::from_bits(((k as i64 + 1023) as u64) << 52)
}
