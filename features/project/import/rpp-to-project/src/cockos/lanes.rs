//! The envelopes of one of REAPER's effects as Studio's: several of its
//! parameters can move one of Studio's, and one can move several (a
//! threshold, its make-up), so what they make together is worked out
//! wherever any of them bends, and drawn as a lane for each that moves.

use std::collections::HashMap;

use automation::{Envelope, ParameterRange};
use curve::{Point, Shape};
use parameters::{Parameter, ParameterId};

use super::{Settings, Values};

/// How far a straight line between two points may be from the curve, of a
/// parameter's whole range.
const NEAR: f64 = 0.002;
/// How often a stretch is halved at most.
const HALVED: u32 = 9;

/// One envelope as REAPER has it.
pub(crate) struct Curve {
    /// Its parameter's number, and name.
    pub(crate) index: u32,
    pub(crate) name: String,
    /// Its points, 0 to 1 over the range.
    pub(crate) envelope: Envelope,
    pub(crate) range: ParameterRange,
}

impl Curve {
    fn at(&self, at: f64) -> Option<f64> {
        Some(self.range.plain(self.envelope.value_at(at)?))
    }

    /// Where it starts.
    pub(super) fn first(&self) -> Option<f64> {
        self.at(f64::NEG_INFINITY)
    }
}

/// Where every parameter is at one time, each 0 to 1. `steps`: they stay
/// there up to the next.
struct Knot {
    at: f64,
    places: Vec<f64>,
    steps: bool,
}

/// `curves` over `settings` as lanes, each by its parameter's number: one
/// for each parameter that leaves what it's set to in `set`.
pub(super) fn lanes(
    settings: &Settings,
    curves: &[&Curve],
    parameters: &[Parameter],
    set: &Values,
    near: &mut Vec<&'static str>,
) -> Result<Vec<(u32, Vec<Point>)>, &'static str> {
    let mut times: Vec<f64> = curves
        .iter()
        .flat_map(|curve| curve.envelope.points.iter().map(|point| point.at))
        .collect();
    times.sort_by(f64::total_cmp);
    times.dedup();
    if times.is_empty() {
        return Ok(Vec::new());
    }
    let numbers: HashMap<&ParameterId, usize> = parameters
        .iter()
        .enumerate()
        .map(|(index, parameter)| (&parameter.id, index))
        .collect();
    let places = |values: &Values| {
        let mut places: Vec<f64> = parameters
            .iter()
            .map(|parameter| parameter.normalize(parameter.default).get())
            .collect();
        for (name, value) in values {
            if let Some(index) = numbers.get(&ParameterId::name(name.as_str())) {
                places[*index] = parameters[*index].normalize(*value).get();
            }
        }
        places
    };
    let mut settings = settings.clone();
    let mut at = |time: f64| -> Result<Vec<f64>, &'static str> {
        for curve in curves {
            if let Some(value) = curve.at(time) {
                settings.set(curve.index, value);
            }
        }
        Ok(places(&settings.studio(parameters, near)?))
    };
    let mut knots = Vec::new();
    for pair in times.windows(2) {
        // Up to the next point, not on it: two there are a jump.
        let last = pair[1] - (pair[1] - pair[0]) * 1e-6;
        let (first, end) = (at(pair[0])?, at(last)?);
        stretch(&mut at, &mut knots, (pair[0], first), (last, &end), 0)?;
        if !knots.last().is_some_and(|knot| knot.steps) {
            knots.push(Knot {
                at: pair[1],
                places: end,
                steps: false,
            });
        }
    }
    let end = times[times.len() - 1];
    knots.push(Knot {
        at: end,
        places: at(end)?,
        steps: false,
    });
    let set = places(set);
    Ok(parameters
        .iter()
        .enumerate()
        .filter(|(index, parameter)| parameter.automatable && knots.iter().any(|knot| (knot.places[*index] - set[*index]).abs() > 1e-6))
        .map(|(index, _)| (index as u32, points(&knots, index)))
        .collect())
}

/// The knots from `from` up to `to`, close enough together that a straight
/// line runs along the curve; one that steps, where nothing moves.
fn stretch(
    at: &mut impl FnMut(f64) -> Result<Vec<f64>, &'static str>,
    knots: &mut Vec<Knot>,
    from: (f64, Vec<f64>),
    to: (f64, &[f64]),
    halved: u32,
) -> Result<(), &'static str> {
    let along = |part: f64| from.0 + (to.0 - from.0) * part;
    let between = [at(along(0.25))?, at(along(0.5))?, at(along(0.75))?];
    let off = |line: &dyn Fn(usize, f64) -> f64, most: f64| {
        between.iter().zip([0.25, 0.5, 0.75]).any(|(places, part)| {
            places
                .iter()
                .enumerate()
                .any(|(index, place)| (place - line(index, part)).abs() > most)
        })
    };
    let still = !off(&|index, _| from.1[index], 1e-6) && to.1.iter().zip(&from.1).all(|(a, b)| (a - b).abs() < 1e-6);
    if still || halved == HALVED || !off(&|index, part| from.1[index] + (to.1[index] - from.1[index]) * part, NEAR) {
        knots.push(Knot {
            at: from.0,
            places: from.1,
            steps: still,
        });
        return Ok(());
    }
    let [_, middle, _] = between;
    let half = along(0.5);
    stretch(at, knots, from, (half, &middle), halved + 1)?;
    stretch(at, knots, (half, middle), to, halved + 1)
}

/// Parameter `index`'s points along `knots`, thinned.
fn points(knots: &[Knot], index: usize) -> Vec<Point> {
    let mut points: Vec<Point> = Vec::new();
    for knot in knots {
        let point = Point {
            shape: if knot.steps { Shape::Square } else { Shape::Linear },
            ..Point::new(knot.at, knot.places[index])
        };
        match points.last_mut().filter(|last| (last.value - point.value).abs() < 1e-6) {
            Some(last) if last.at == point.at => *last = point,
            Some(last) => {
                // Another parameter's step: this one stays where it is.
                last.shape = Shape::Linear;
                points.push(point);
            }
            None => points.push(point),
        }
    }
    let first = points[0];
    if points.iter().all(|point| (point.value - first.value).abs() < 1e-6) {
        return vec![Point::new(first.at, first.value)];
    }
    let mut keep = curve::thin(&points, NEAR / 2.0).into_iter();
    points.retain(|_| keep.next().unwrap_or(true));
    points
}
