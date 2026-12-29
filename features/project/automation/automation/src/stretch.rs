//! A stretch of a curve repaired at once: raised, scaled, smoothed, thinned
//! or cleared, the curve on both sides of it left as it was. What a time
//! selection over a ride does to it.

use alloc::vec::Vec;

use curve::{Point, thin};
use parameters::Unit;
use tempo_map::TempoMap;

use crate::edits::{from_space, is_gain, pin_edges, to_space};
use crate::{AutomationAction, AutomationError, Envelope, EnvelopeTime, Span, range};

/// The quietest a gain counts as when a stretch is scaled or smoothed, in
/// dB: a fade to silence isn't a slope down to −150.
const QUIET_DB: f64 = -60.0;

/// How far to each side a value is averaged over, in seconds: a hand's
/// wobble goes, a move over a bar stays.
const REACH_SECONDS: f64 = 0.3;

/// How many times the curve is read within that reach.
const STEPS_IN_REACH: usize = 6;

/// The most the curve is read at: a longer stretch is read in bigger steps.
const MOST_STEPS: usize = 20_000;

/// What to do to a stretch.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Repair {
    /// Every value by this much (dB on a gain).
    Raise(f64),
    /// The moves made this many times as big, about the middle of them.
    Scale(f64),
    /// The wobble taken out of it; the values at its ends stay.
    Smooth,
    /// The points it can lose and stay within this much of what it was.
    Thin(f64),
    /// One straight line from its first value to its last.
    Clear,
}

/// `at` seconds as `envelope` counts its time.
fn counted(envelope: &Envelope, tempo: &TempoMap, at: f64) -> f64 {
    match envelope.time {
        EnvelopeTime::Seconds => at,
        EnvelopeTime::Beats => tempo.beats_at(time::Seconds(at)).0,
    }
}

/// Whether `envelope`'s parameter has a value between two others: a mute
/// or a choice can't be smoothed.
#[must_use]
pub fn is_continuous(envelope: &Envelope) -> bool {
    match &envelope.target.parameter {
        parameters::ParameterId::Name(name) => {
            parameters::strip::describe(envelope.target.holder, name).is_none_or(|parameter| parameter.unit != Unit::Toggle)
        }
        parameters::ParameterId::Number(_) => true,
    }
}

/// `repair` done to `envelope` between `seconds`: one action, so one undo.
/// None where it would change nothing.
#[must_use]
pub fn repair(envelope: &Envelope, tempo: &TempoMap, seconds: Span, repair: Repair) -> Option<AutomationAction> {
    let seconds = seconds.check().ok()?;
    if envelope.points.is_empty() || seconds.to <= seconds.from {
        return None;
    }
    let span = Span {
        from: counted(envelope, tempo, seconds.from),
        to: counted(envelope, tempo, seconds.to),
    };
    let pinned = pin_edges(envelope, span);
    let was = inside(&pinned.points, span);
    let points = match repair {
        Repair::Raise(by) => valued(envelope, &was, |value| value + by),
        Repair::Scale(factor) => {
            let heard = || {
                was.iter()
                    .filter(|point| !silent(envelope, point.value))
                    .map(|point| quiet(envelope, point.value))
            };
            let low = heard().fold(f64::INFINITY, f64::min);
            let high = heard().fold(f64::NEG_INFINITY, f64::max);
            let middle = (low + high) / 2.0;
            valued(envelope, &was, |value| middle + (value - middle) * factor)
        }
        Repair::Smooth => {
            // The reach in seconds, as the envelope counts here.
            let reach = REACH_SECONDS * (span.to - span.from) / (seconds.to - seconds.from);
            let id = envelope.id;
            return (is_continuous(envelope) && smoothed(envelope, &was, reach) != was).then_some(AutomationAction::SmoothSpan {
                id,
                span,
                reach,
            });
        }
        Repair::Thin(tolerance) => thinned(envelope, &was, tolerance),
        Repair::Clear => {
            let (first, last) = (was.first()?, was.last()?);
            [Point::new(first.at, first.value), *last].into()
        }
    };
    (points != was).then(|| AutomationAction::WritePoints {
        id: envelope.id,
        points: laid(envelope, &pinned, span, &points),
    })
}

/// The curve in `span` averaged over `reach` to each side
/// ([`AutomationAction::SmoothSpan`]).
pub(crate) fn plan_smooth(envelope: &Envelope, span: Span, reach: f64) -> Result<Envelope, AutomationError> {
    let span = span.check()?;
    if !(reach.is_finite() && reach > 0.0) {
        return Err(AutomationError::BadReach { reach });
    }
    if !is_continuous(envelope) {
        return Err(AutomationError::NotContinuous);
    }
    let mut next = envelope.clone();
    if envelope.points.is_empty() || span.to <= span.from {
        return Ok(next);
    }
    let pinned = pin_edges(envelope, span);
    let points = smoothed(envelope, &inside(&pinned.points, span), reach);
    let points = laid(envelope, &pinned, span, &points);
    if let (Some(first), Some(last)) = (points.first(), points.last()) {
        next.number_points();
        next.retain_points(|point| point.at < first.at || point.at > last.at);
        for point in &points {
            let id = next.next_point_id();
            next.insert(id, *point);
        }
    }
    Ok(next)
}

/// The curve `envelope` has between `seconds`, as points at their own
/// times with one at each end: what a copy of it carries.
#[must_use]
pub fn take(envelope: &Envelope, tempo: &TempoMap, seconds: Span) -> Vec<Point> {
    let span = Span {
        from: counted(envelope, tempo, seconds.from),
        to: counted(envelope, tempo, seconds.to),
    };
    if envelope.points.is_empty() || span.check().is_err() || span.to <= span.from {
        return Vec::new();
    }
    inside(&pin_edges(envelope, span).points, span)
}

/// `points` (in time order) laid into `envelope` in place of what it has
/// from the first to the last, the curve on both sides as it was.
#[must_use]
pub fn lay(envelope: &Envelope, points: &[Point]) -> Option<AutomationAction> {
    let span = Span {
        from: points.first()?.at,
        to: points.last()?.at,
    };
    let pinned = pin_edges(envelope, span);
    Some(AutomationAction::WritePoints {
        id: envelope.id,
        points: laid(envelope, &pinned, span, points),
    })
}

/// The points in `span`, one at each end: where the curve jumps on an end,
/// the side of the jump that's inside.
fn inside(points: &[Point], span: Span) -> Vec<Point> {
    let first = points.partition_point(|point| point.at <= span.from).saturating_sub(1);
    let last = points.partition_point(|point| point.at < span.to);
    points.get(first..=last).unwrap_or_default().to_vec()
}

/// `points` in place of what `pinned` (`envelope` with a point at each end
/// of `span`) has inside `span`, as one stretch to write: with the values
/// the curve comes in and goes out at, so repairing it again adds nothing
/// more there, and a bent segment across an end as it was pinned.
fn laid(envelope: &Envelope, pinned: &Envelope, span: Span, points: &[Point]) -> Vec<Point> {
    let outside = |points: &[Point]| points.iter().filter(|point| point.at < span.from || point.at > span.to).count();
    let straightened = outside(&pinned.points) > outside(&envelope.points);
    let own = envelope.points.iter().map(|point| point.at).filter(|_| straightened);
    let before = own.clone().rfind(|at| *at < span.from).unwrap_or(span.from);
    let after = own.clone().find(|at| *at > span.to).unwrap_or(span.to);
    let coming_in = pinned
        .points
        .iter()
        .filter(|point| (before..span.from).contains(&point.at))
        .chain(pinned.points.iter().find(|point| point.at == span.from));
    let going_out = pinned.points.iter().filter(|point| point.at > span.to && point.at <= after);
    let out = pinned.points.iter().rfind(|point| point.at == span.to);
    let mut all: Vec<Point> = coming_in.copied().collect();
    let same = |a: &Point, b: &Point| a.at == b.at && a.value == b.value;
    if all.last().zip(points.first()).is_some_and(|(a, b)| same(a, b)) {
        all.pop();
    }
    all.extend_from_slice(points);
    if all.last().zip(out).is_some_and(|(a, b)| same(a, b)) {
        all.pop();
    }
    all.extend(out.into_iter().chain(going_out));
    all
}

fn silent(envelope: &Envelope, value: f64) -> bool {
    is_gain(&envelope.target) && value <= 0.0
}

/// `value` as edits move it, a gain no lower than [`QUIET_DB`].
fn quiet(envelope: &Envelope, value: f64) -> f64 {
    let value = to_space(&envelope.target, value);
    if is_gain(&envelope.target) { value.max(QUIET_DB) } else { value }
}

/// `points` with each value through `change`; silence stays silent.
fn valued(envelope: &Envelope, points: &[Point], change: impl Fn(f64) -> f64) -> Vec<Point> {
    let changed = |point: &Point| match silent(envelope, point.value) {
        true => *point,
        false => Point {
            value: from_space(&envelope.target, change(to_space(&envelope.target, point.value))),
            ..*point
        },
    };
    points.iter().map(changed).collect()
}

/// The points of `points` the curve needs to stay within `tolerance`.
fn thinned(envelope: &Envelope, points: &[Point], tolerance: f64) -> Vec<Point> {
    let in_space: Vec<Point> = points
        .iter()
        .map(|point| Point {
            value: quiet(envelope, point.value),
            ..*point
        })
        .collect();
    let keep = thin(&in_space, tolerance);
    points.iter().zip(keep).filter(|(_, kept)| *kept).map(|(point, _)| *point).collect()
}

/// `points` read in even steps and averaged over `reach` to each side, near
/// an end only as far as the end is: the ends keep their values and a
/// straight line stays one.
fn smoothed(envelope: &Envelope, points: &[Point], reach: f64) -> Vec<Point> {
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return Vec::new();
    };
    let (from, to) = (first.at, last.at);
    let steps = (((to - from) / reach * STEPS_IN_REACH as f64) as usize).clamp(2, MOST_STEPS);
    let reach = ((reach / (to - from) * steps as f64) as usize).max(1);
    let at = |n: usize| {
        if n == steps {
            to
        } else {
            from + (to - from) * n as f64 / steps as f64
        }
    };
    let mut values: Vec<f64> = (0..=steps)
        .map(|n| quiet(envelope, curve::value_at(points, at(n)).unwrap_or(first.value)))
        .collect();
    // Where it jumps on an end, the side of the jump that's inside.
    values[0] = quiet(envelope, first.value);
    values[steps] = quiet(envelope, last.value);
    // Twice over: once leaves corners where a jump comes into reach.
    for _ in 0..2 {
        let mut sums = Vec::with_capacity(steps + 2);
        sums.push(0.0);
        for value in &values {
            sums.push(sums[sums.len() - 1] + value);
        }
        values = (0..=steps)
            .map(|n| {
                let near = reach.min(n).min(steps - n);
                (sums[n + near + 1] - sums[n - near]) / (2 * near + 1) as f64
            })
            .collect();
    }
    let even: Vec<Point> = values
        .iter()
        .enumerate()
        .map(|(n, value)| {
            let gone = is_gain(&envelope.target) && *value <= QUIET_DB + 0.01;
            Point::new(at(n), if gone { 0.0 } else { from_space(&envelope.target, *value) })
        })
        .collect();
    thinned(envelope, &even, fine(envelope))
}

/// A difference nobody hears: 0.05 dB on a gain, 0.2 % of any other range.
#[must_use]
pub fn fine(envelope: &Envelope) -> f64 {
    if is_gain(&envelope.target) {
        0.05
    } else {
        let (low, high) = range(&envelope.target);
        (high - low) * 0.002
    }
}

#[cfg(test)]
mod tests {
    use alloc::{vec, vec::Vec};

    use super::*;
    use crate::{Automation, EnvelopeId, Target, edits};
    use track::TrackId;

    fn decibels(value: f64) -> f64 {
        to_space(&Target::Volume(TrackId(1)).address(), value)
    }

    /// A ride of 8 s at −6 dB that wobbles 1 dB each way ten times a second.
    fn wobbly() -> Envelope {
        let address = Target::Volume(TrackId(1)).address();
        let mut envelope = Envelope::new(EnvelopeId(1), Target::Volume(TrackId(1)));
        envelope.points = (0..=80)
            .map(|n| Point::new(f64::from(n) * 0.1, from_space(&address, -6.0 + if n % 2 == 0 { 1.0 } else { -1.0 })))
            .collect();
        envelope.number_points();
        envelope
    }

    fn after(envelope: &Envelope, seconds: (f64, f64), change: Repair) -> Envelope {
        let (from, to) = seconds;
        let action = repair(envelope, &TempoMap::default(), Span { from, to }, change).expect("a change");
        let automation = Automation::from_envelopes([envelope.clone()]).apply(&action).expect("applies");
        automation.get(EnvelopeId(1)).expect("the lane").clone()
    }

    /// Every repair leaves the curve before and after the stretch as it was.
    #[test]
    fn a_repair_changes_nothing_outside_its_stretch() {
        let was = wobbly();
        for change in [
            Repair::Raise(3.0),
            Repair::Scale(0.5),
            Repair::Smooth,
            Repair::Thin(1.5),
            Repair::Clear,
        ] {
            let now = after(&was, (2.03, 5.07), change);
            for n in (0..80).filter(|n| !(20..=50).contains(n)) {
                let at = f64::from(n) * 0.1 + 0.02;
                let (a, b) = (was.value_at(at).unwrap(), now.value_at(at).unwrap());
                assert!((a - b).abs() < 1e-9, "{change:?} at {at}: {a} then {b}");
            }
            assert_ne!(was.value_at(3.0), now.value_at(3.0), "{change:?}");
        }
    }

    /// Raised and put back over and over, the stretch gains two points at
    /// each end and no more.
    #[test]
    fn repairing_a_stretch_again_piles_nothing_up() {
        let was = wobbly();
        let mut now = was.clone();
        for n in 0..10 {
            now = after(&now, (2.03, 5.07), Repair::Raise(if n % 2 == 0 { 3.0 } else { -3.0 }));
            assert!(now.points.len() <= was.points.len() + 4, "{} points after {n}", now.points.len());
        }
        for n in 0..80 {
            let at = f64::from(n) * 0.1 + 0.02;
            assert!((was.value_at(at).unwrap() - now.value_at(at).unwrap()).abs() < 1e-6, "{at}");
        }
    }

    /// A bent segment across an end keeps its bend outside the stretch.
    #[test]
    fn a_bent_segment_across_an_end_stays_bent_outside() {
        let mut was = Envelope::new(EnvelopeId(1), Target::Pan(TrackId(1)));
        let bent = |at, value| Point {
            shape: curve::Shape::Bezier,
            tension: 0.7,
            ..Point::new(at, value)
        };
        was.points = vec![bent(0.0, -0.5), bent(4.0, 0.5), Point::new(8.0, -0.5)];
        was.number_points();
        let now = after(&was, (2.0, 6.0), Repair::Raise(0.2));
        for at in [0.5, 1.0, 1.9, 6.1, 7.0, 7.9, 9.0] {
            let (a, b) = (was.value_at(at).unwrap(), now.value_at(at).unwrap());
            assert!((a - b).abs() < 0.01, "at {at}: {a} then {b}");
        }
        assert!((now.value_at(4.0).unwrap() - 0.7).abs() < 0.01);
    }

    #[test]
    fn a_raise_is_in_decibels_and_leaves_silence_silent() {
        let mut was = wobbly();
        was.points[30].value = 0.0;
        let now = after(&was, (2.0, 5.0), Repair::Raise(3.0));
        assert!((decibels(now.value_at(2.1).unwrap()) - -4.0).abs() < 1e-6);
        assert_eq!(now.value_at(3.0), Some(0.0));
    }

    #[test]
    fn scaled_down_the_moves_are_smaller_about_the_same_middle() {
        let now = after(&wobbly(), (2.0, 5.0), Repair::Scale(0.5));
        assert!((decibels(now.value_at(3.0).unwrap()) - -5.5).abs() < 1e-6);
        assert!((decibels(now.value_at(3.1).unwrap()) - -6.5).abs() < 1e-6);
    }

    /// The wobble goes, in far fewer points, and what the hand did over
    /// seconds stays; a straight line isn't touched at all.
    #[test]
    fn smoothing_takes_the_wobble_and_keeps_the_ride() {
        let address = Target::Volume(TrackId(1)).address();
        let mut was = wobbly();
        for point in &mut was.points {
            // Down 6 dB more over the eight seconds.
            let level = to_space(&address, point.value) - point.at * 0.75;
            point.value = from_space(&address, level);
        }
        let now = after(&was, (1.0, 7.0), Repair::Smooth);
        for n in 0..=20 {
            let at = 2.0 + f64::from(n) * 0.2;
            let level = decibels(now.value_at(at).unwrap());
            assert!((level - (-6.0 - at * 0.75)).abs() < 0.2, "{level} at {at}");
        }
        assert!(now.points.len() < was.points.len() / 2, "{} points", now.points.len());

        let mut line = Envelope::new(EnvelopeId(1), Target::Pan(TrackId(1)));
        line.points = vec![Point::new(0.0, -0.5), Point::new(10.0, 0.5)];
        line.number_points();
        let smooth = after(&line, (2.0, 8.0), Repair::Smooth);
        let values: Vec<_> = [3.0, 5.0, 7.0].iter().map(|at| smooth.value_at(*at).unwrap()).collect();
        for (value, there) in values.iter().zip([-0.2, 0.0, 0.2]) {
            assert!((value - there).abs() < 1e-6, "{values:?}");
        }
    }

    #[test]
    fn a_jump_smoothed_becomes_a_slope_and_a_mute_has_none() {
        let mut was = Envelope::new(EnvelopeId(1), Target::Pan(TrackId(1)));
        was.points = vec![
            Point {
                shape: curve::Shape::Square,
                ..Point::new(0.0, -0.5)
            },
            Point::new(5.0, 0.5),
        ];
        was.number_points();
        let now = after(&was, (3.0, 7.0), Repair::Smooth);
        assert!(now.value_at(4.8).unwrap() > -0.5 && now.value_at(5.2).unwrap() < 0.5);
        assert!(now.value_at(5.0).unwrap().abs() < 0.15);

        let mut mute = Envelope::new(EnvelopeId(1), Target::Mute(TrackId(1)));
        mute.points = vec![Point::new(0.0, 0.0), Point::new(5.0, 1.0)];
        assert!(!is_continuous(&mute));
        let span = Span { from: 1.0, to: 6.0 };
        assert_eq!(repair(&mute, &TempoMap::default(), span, Repair::Smooth), None);
        assert_eq!(plan_smooth(&mute, span, 0.3), Err(AutomationError::NotContinuous));
        assert_eq!(plan_smooth(&was, span, 0.0), Err(AutomationError::BadReach { reach: 0.0 }));
    }

    /// Thinned, it stays as near as it was told; again, there's nothing left to lose.
    #[test]
    fn thinned_it_stays_within_its_tolerance() {
        let was = wobbly();
        let now = after(&was, (1.0, 7.0), Repair::Thin(2.5));
        assert!(now.points.len() < 30, "{}", now.points.len());
        for n in 10..70 {
            let at = f64::from(n) * 0.1;
            let off = decibels(was.value_at(at).unwrap()) - decibels(now.value_at(at).unwrap());
            assert!(off.abs() <= 2.6, "{off} at {at}");
        }
        assert_eq!(
            repair(&now, &TempoMap::default(), Span { from: 1.0, to: 7.0 }, Repair::Thin(2.5)),
            None
        );
        assert!(edits::is_gain(&now.target));
    }
}
