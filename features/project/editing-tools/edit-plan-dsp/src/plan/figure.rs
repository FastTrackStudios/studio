//! Quick figures: three or more strokes, of one drum or several, between
//! two lines that have fewer sixteenths than there are strokes (three
//! kicks into a snare, all inside an eighth). Fitted drum by drum
//! ([`super::fit_lines`]) they would push each other off, the last a whole
//! sixteenth late. A person hears where the figure starts and ends and
//! that it is played evenly: so are its lines, on sixteenth triplets or
//! thirty-seconds.

use std::collections::BTreeMap;

use editing::plan::{PlayedEvent, Reason};

use super::{Beats, Fate, Fit, nearest_line};

/// A figure's strokes, its first and last included.
const STROKES: std::ops::RangeInclusive<usize> = 3..=7;
/// How far a stroke may be from its line, of the step between lines.
const LOOSE: f64 = 0.45;
/// How much nearer, over all its strokes, thirty-seconds (long and short
/// steps mixed) must be than even triplets to be taken, s.
const UNEVEN: f64 = 0.015;

/// What the figures are found in.
pub(super) struct Figures<'a> {
    pub hits: &'a [&'a PlayedEvent],
    pub beats: &'a Beats<'a>,
    pub triplet: &'a BTreeMap<i64, u32>,
    pub lean_at: &'a dyn Fn(f64) -> f64,
}

/// The lines of the strokes between a figure's ends, and how far they are
/// from them, together.
type Inner = (Vec<f64>, f64);

impl Figures<'_> {
    /// Every figure's strokes put on its own lines.
    pub fn place(&self, fate: &[Fate], target: &mut [Option<Fit>]) {
        let order: Vec<usize> = (0..self.hits.len())
            .filter(|i| !matches!(fate[*i], Fate::Removed | Fate::Rides(..)))
            .collect();
        let mut from = 0;
        while from + STROKES.start() <= order.len() {
            let found = STROKES
                .filter_map(|many| order.get(from..from + many))
                .take_while(|strokes| strokes.iter().all(|i| matches!(fate[*i], Fate::Lead) && target[*i].is_some()))
                .filter_map(|strokes| Some((strokes, self.lines(strokes, target)?)))
                // The one its strokes fit best, its ends too: three of four
                // even strokes are nearly another figure.
                .min_by(|(a, (_, far_a)), (b, (_, far_b))| (far_a / a.len() as f64).total_cmp(&(far_b / b.len() as f64)));
            let Some((strokes, (lines, _))) = found else {
                from += 1;
                continue;
            };
            for (i, (line, other)) in strokes.iter().zip(&lines) {
                let Some(fit) = target[*i].as_mut().filter(|fit| (fit.line - line).abs() > 0.0005) else {
                    continue;
                };
                *fit = Fit {
                    line: *line,
                    reason: Reason::Grid,
                    confidence: 0.3,
                    near: fit.near,
                    doubt: Some((*other, "a quick figure: played evenly, or on thirty-seconds".to_owned())),
                };
            }
            from += strokes.len() - 1;
        }
    }

    fn played(&self, i: usize) -> f64 {
        let at = self.hits[i].time;
        at - (self.lean_at)(at)
    }

    /// A line of `division`, in seconds from the one before it, at `t`.
    fn step(&self, t: f64, division: u32) -> f64 {
        let bar = self.beats.bar_index(t);
        self.beats.step(bar, division) * self.beats.bars[bar].beat
    }

    /// `strokes`' lines if they are a figure, each with the other line
    /// worth a listen; and how far they are from them, together.
    fn lines(&self, strokes: &[usize], target: &[Option<Fit>]) -> Option<(Vec<(f64, f64)>, f64)> {
        let played: Vec<f64> = strokes.iter().map(|i| self.played(*i)).collect();
        let (first, last) = (*played.first()?, *played.last()?);
        let sixteenth = self.step(first, 16);
        // An end on the line its drum gave it, unless that pushed it away.
        let end = |i: usize, at: f64| {
            let fit = target[i]
                .as_ref()
                .filter(|fit| fit.reason == Reason::Midi || (fit.line - at).abs() <= sixteenth / 2.0);
            fit.map_or_else(|| nearest_line(self.beats, at, 16), |fit| fit.line)
        };
        let (start, stop) = (end(*strokes.first()?, first), end(*strokes.last()?, last));
        let steps = (strokes.len() - 1) as f64;
        if stop - start < sixteenth / 2.0 || stop - start > (steps - 0.5) * sixteenth {
            return None;
        }
        let in_triplets = |t: f64| self.triplet.contains_key(&(self.beats.beat_of(t + 0.001).floor() as i64));
        if played.iter().chain([&start]).any(|t| in_triplets(*t)) {
            return None;
        }
        let between = &played[1..played.len() - 1];
        let (even, quick) = (self.even(between, (start, stop)), self.quick(between, (start, stop)));
        let quick = quick.map(|(lines, far)| (lines, far + UNEVEN));
        let ((lines, far), other) = match (even, quick) {
            (Some(even), Some(quick)) if quick.1 < even.1 => (quick, even.0),
            (Some(even), Some(quick)) => (even, quick.0),
            (Some(one), None) | (None, Some(one)) => (one.clone(), one.0),
            (None, None) => return None,
        };
        let ends = (first - start).abs() + (last - stop).abs();
        let lines = [(start, start)]
            .into_iter()
            .chain(lines.into_iter().zip(other))
            .chain([(stop, stop)])
            .collect();
        Some((lines, far + ends))
    }

    /// Lines the same distance apart, if they are sixteenth triplets.
    fn even(&self, between: &[f64], (start, stop): (f64, f64)) -> Option<Inner> {
        let step = (stop - start) / (between.len() + 1) as f64;
        let triplet = self.step(start, 24);
        let on_grid = (nearest_line(self.beats, start, 24) - start).abs() < 0.001;
        if !on_grid || (step - triplet).abs() > 0.02 * triplet {
            return None;
        }
        let lines: Vec<f64> = (1..=between.len())
            .map(|k| nearest_line(self.beats, start + k as f64 * step, 24))
            .collect();
        near(between, lines, triplet)
    }

    /// The nearest thirty-seconds, one a stroke, in order.
    fn quick(&self, between: &[f64], (start, stop): (f64, f64)) -> Option<Inner> {
        let step = self.step(start, 32);
        let room = ((stop - start) / step).round() as usize;
        let lines: Vec<f64> = (1..room).map(|k| nearest_line(self.beats, start + k as f64 * step, 32)).collect();
        chosen(lines.len(), between.len())
            .into_iter()
            .filter_map(|taken| near(between, taken.into_iter().map(|k| lines[k]).collect(), step))
            .min_by(|a, b| a.1.total_cmp(&b.1))
    }
}

/// `lines` with how far `played` is from them, when none is too far.
fn near(played: &[f64], lines: Vec<f64>, step: f64) -> Option<Inner> {
    let far: Vec<f64> = played.iter().zip(&lines).map(|(at, line)| (at - line).abs()).collect();
    far.iter().all(|far| *far <= LOOSE * step).then(|| (lines, far.iter().sum()))
}

/// Every way to take `many` of `of` in order (a figure has few of either).
fn chosen(of: usize, many: usize) -> Vec<Vec<usize>> {
    (0..many).fold(vec![Vec::new()], |ways, _| {
        ways.iter()
            .flat_map(|way: &Vec<usize>| {
                let next = way.last().map_or(0, |last| last + 1);
                (next..of).map(move |k| way.iter().copied().chain([k]).collect())
            })
            .collect()
    })
}
