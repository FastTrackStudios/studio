//! The tempo map of a song whose time is rearranged: each stretch's tempo
//! and meter moved with it, new time taking the tempo and meter of the
//! time it's like, and a stretch that no longer follows what it followed
//! starting with the tempo and meter it started with.

use alloc::vec::Vec;

use time::Seconds;

use crate::{SAME_TIME, TempoMap, TempoPoint, TempoShape};

/// Two tempos closer than this are one.
const SAME_TEMPO: f64 = 1e-9;

/// How long before a cut a ramp that no longer gets where it went ends.
const JUST_BEFORE: f64 = 1e-4;

/// Where one stretch of a rearranged song comes from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Stretch {
    /// The old song's `[from, to)`.
    Old { from: f64, to: f64 },
    /// Nothing: new time, in the tempo and meter at `like`.
    New { like: f64 },
}

impl TempoMap {
    /// The map with `stretches` of the song put where each says.
    #[must_use]
    pub fn laid_out(&self, stretches: impl IntoIterator<Item = (f64, Stretch)>) -> TempoMap {
        let mut stretches: Vec<(f64, Stretch)> = stretches.into_iter().collect();
        stretches.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut points: Vec<(TempoPoint, bool)> = Vec::new();
        for (n, (at, stretch)) in stretches.iter().copied().enumerate() {
            match stretch {
                Stretch::Old { from, to } => {
                    points.extend(moved(self, from, to, at));
                    let next = stretches.get(n + 1).map(|(_, next)| match next {
                        Stretch::Old { from, .. } => *from,
                        Stretch::New { like } => *like,
                    });
                    points.extend(next.and_then(|next| ramp_ended(self, from, to, at, next)).map(|end| (end, true)));
                }
                Stretch::New { like } => points.push((
                    TempoPoint {
                        shape: TempoShape::Hold,
                        tension: 0.0,
                        ..state(self, like, at)
                    },
                    true,
                )),
            }
        }
        TempoMap::from_points(self.bpm, self.signature, without_repeats(self, points))
    }

    /// The map with `seconds` put in at `at`, in the tempo and meter there.
    #[must_use]
    pub fn opened(&self, at: f64, seconds: f64) -> TempoMap {
        let before = (at > SAME_TIME).then_some((0.0, Stretch::Old { from: 0.0, to: at }));
        let after = Stretch::Old {
            from: at,
            to: f64::INFINITY,
        };
        self.laid_out(before.into_iter().chain([(at, Stretch::New { like: at }), (at + seconds, after)]))
    }

    /// The map with the stretches `taken` (in order, apart) gone and closed
    /// up.
    #[must_use]
    pub fn closed(&self, taken: &[(f64, f64)]) -> TempoMap {
        let starts = core::iter::once(0.0).chain(taken.iter().map(|(_, end)| *end));
        let ends = taken.iter().map(|(start, _)| *start).chain([f64::INFINITY]);
        let mut at = 0.0;
        let left = starts.zip(ends).filter(|(from, to)| to - from > SAME_TIME).map(|(from, to)| {
            let place = at;
            at += to - from;
            (place, Stretch::Old { from, to })
        });
        self.laid_out(left)
    }
}

/// Where the ramp `[from, to)` ends in, moved to start at `at`, has to end:
/// what follows it, `next` in the old song, isn't in the tempo it went to.
fn ramp_ended(map: &TempoMap, from: f64, to: f64, at: f64, next: f64) -> Option<TempoPoint> {
    let end = to - JUST_BEFORE;
    let ramps = end > from && state(map, end, at).shape != TempoShape::Hold;
    let apart = (map.tempo_at(Seconds(next)) - map.tempo_at(Seconds(to))).abs() > SAME_TEMPO;
    (ramps && apart).then(|| TempoPoint {
        shape: TempoShape::Hold,
        tension: 0.0,
        signature: None,
        ..state(map, end, at + (end - from))
    })
}

/// The points of `[from, to)` moved to start at `at`, each marked whether
/// it was made here: a block starts with its own point, or one made with
/// the tempo and meter it started with (none for the song's start, which
/// the map's own tempo holds).
fn moved(map: &TempoMap, from: f64, to: f64, at: f64) -> Vec<(TempoPoint, bool)> {
    let first = match map.points().iter().find(|point| (point.at - from).abs() < SAME_TIME) {
        Some(point) => Some((TempoPoint { at, ..*point }, false)),
        None if from <= SAME_TIME && at <= SAME_TIME => None,
        None => Some((state(map, from, at), true)),
    };
    let inside = map
        .points()
        .iter()
        .filter(|point| point.at > from + SAME_TIME && point.at < to - SAME_TIME)
        .map(|point| {
            (
                TempoPoint {
                    at: at + (point.at - from),
                    ..*point
                },
                false,
            )
        });
    first.into_iter().chain(inside).collect()
}

/// A point at `at` holding what `map` plays at `from`: its tempo, its
/// meter, and how the segment there goes.
fn state(map: &TempoMap, from: f64, at: f64) -> TempoPoint {
    let in_force = map.points().iter().rev().find(|point| point.at <= from + SAME_TIME);
    TempoPoint {
        at,
        bpm: map.tempo_at(Seconds(from)),
        signature: Some(map.signature_at(Seconds(from))),
        shape: in_force.map_or(TempoShape::Hold, |point| point.shape),
        tension: in_force.map_or(0.0, |point| point.tension),
    }
}

/// The points in order, with each one made here that changes nothing
/// dropped (and its meter, when it's the one already in force): the map
/// keeps only the song's own changes.
fn without_repeats(map: &TempoMap, mut points: Vec<(TempoPoint, bool)>) -> Vec<TempoPoint> {
    points.sort_by(|a, b| a.0.at.total_cmp(&b.0.at));
    let (mut bpm, mut shape, mut signature) = (map.bpm, TempoShape::Hold, map.signature);
    let mut kept = Vec::with_capacity(points.len());
    for (mut point, made) in points {
        if made {
            if point.signature == Some(signature) {
                point.signature = None;
            }
            let changes_nothing = shape == TempoShape::Hold
                && point.shape == TempoShape::Hold
                && (point.bpm - bpm).abs() < SAME_TEMPO
                && point.signature.is_none();
            if changes_nothing {
                continue;
            }
        }
        (bpm, shape) = (point.bpm, point.shape);
        if let Some(now) = point.signature {
            signature = now;
        }
        kept.push(point);
    }
    kept
}
