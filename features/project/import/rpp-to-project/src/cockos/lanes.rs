//! The envelopes of one of REAPER's effects as Studio's: several of its
//! parameters can move one of Studio's, and one can move several (a
//! threshold, its make-up), so what they make together is worked out
//! wherever any of them bends, and drawn as a lane for each that moves.

use automation::{Envelope, ParameterRange};
use curve::{Point, Shape};
use parameters::{Parameter, ParameterId};

use super::{Settings, Values};

/// How far a straight line between two points may be from the curve, of a
/// parameter's whole range.
const NEAR: f64 = 0.002;
/// How often a stretch is halved at most.
const HALVED: u32 = 9;
/// How many points the envelopes on one effect may have.
const POINTS: usize = 100_000;

/// One envelope as REAPER has it.
pub(crate) struct Curve {
    /// Its parameter's number, and name.
    pub(crate) index: u32,
    pub(crate) name: String,
    /// Its points, 0 to 1 over the range; bypassed when it's off.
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

/// Where every parameter with a value is at one time, each 0 to 1. `steps`: they stay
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
    if times.len() > POINTS {
        return Err("its automation has more points than an import takes");
    }
    // An effect's values come in one order, whatever they are.
    let numbers: Vec<Option<usize>> = set
        .iter()
        .map(|(name, _)| {
            let id = ParameterId::name(name.as_str());
            parameters.iter().position(|parameter| parameter.id == id)
        })
        .collect();
    let places = |values: &Values| -> Vec<f64> {
        debug_assert!(values.iter().map(|(name, _)| name).eq(set.iter().map(|(name, _)| name)));
        values
            .iter()
            .zip(&numbers)
            .map(|((_, value), number)| number.map_or(0.0, |number| parameters[number].normalize(*value).get()))
            .collect()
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
    // Two points at the first time: the earlier holds up to there.
    let before = at(f64::NEG_INFINITY)?;
    if apart(&before, &at(times[0])?, 1e-6) {
        knots.push(Knot {
            at: times[0],
            places: before,
            steps: false,
        });
    }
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
    Ok(numbers
        .iter()
        .enumerate()
        .filter_map(|(value, number)| Some((value, (*number)?)))
        .filter(|(value, number)| {
            parameters[*number].automatable && knots.iter().any(|knot| (knot.places[*value] - set[*value]).abs() > 1e-6)
        })
        .map(|(value, number)| (number as u32, points(&knots, value)))
        .collect())
}

/// Whether any of `a` is more than `most` from its one in `b`.
fn apart(a: &[f64], b: &[f64], most: f64) -> bool {
    a.iter().zip(b).any(|(a, b)| (a - b).abs() > most)
}

/// Whether one of the parameters does all its moving between two of
/// `along`, as a switch or a filter going off does: no line is near that.
fn jumps(along: [&[f64]; 5]) -> bool {
    (0..along[0].len()).any(|index| {
        let whole = (along[4][index] - along[0][index]).abs();
        whole > 0.05 && along.windows(2).any(|pair| (pair[1][index] - pair[0][index]).abs() > 0.99 * whole)
    })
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
    let still = !off(&|index, _| from.1[index], 1e-6) && !apart(to.1, &from.1, 1e-6);
    if still || halved == HALVED || !off(&|index, part| from.1[index] + (to.1[index] - from.1[index]) * part, NEAR) {
        let [first, second, third] = &between;
        let steps = still || halved == HALVED && jumps([&from.1, first, second, third, to.1]);
        knots.push(Knot {
            at: from.0,
            places: from.1,
            steps,
        });
        return Ok(());
    }
    let [_, middle, _] = between;
    let half = along(0.5);
    stretch(at, knots, from, (half, &middle), halved + 1)?;
    stretch(at, knots, (half, middle), to, halved + 1)
}

/// Value `index`'s points along `knots`, thinned.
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
