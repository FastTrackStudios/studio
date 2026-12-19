//! The tempo map after a structure edit: each block's tempo segment moved
//! with it, an inserted span taking the tempo and meter of the time it's
//! like, and a block that no longer follows what it followed starting
//! with the tempo and meter it started with.

use tempo_map::{SAME_TIME, TempoMap, TempoPoint, TempoShape};
use time::Seconds;

use crate::layout::Layout;

/// Two tempos closer than this are one.
const SAME_TEMPO: f64 = 1e-9;

/// Where one piece of the new song comes from.
enum Source {
    /// The old song's `[from, to)`.
    Old { from: f64, to: f64 },
    /// Nothing: a new span, in the tempo and meter at `like`.
    New { like: f64 },
}

/// `map` laid out as `layout` lays the song.
pub(crate) fn rebuilt(map: &TempoMap, layout: &Layout) -> TempoMap {
    let mut pieces: Vec<(f64, Source)> = layout
        .blocks
        .iter()
        .map(|block| {
            (
                block.at,
                Source::Old {
                    from: block.from,
                    to: block.to,
                },
            )
        })
        .chain(layout.inserted.map(|inserted| (inserted.at, Source::New { like: inserted.like })))
        .collect();
    pieces.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut points: Vec<(TempoPoint, bool)> = Vec::new();
    for (at, source) in pieces {
        match source {
            Source::Old { from, to } => points.extend(moved(map, from, to, at)),
            Source::New { like } => points.push((
                TempoPoint {
                    shape: TempoShape::Hold,
                    tension: 0.0,
                    ..state(map, like, at)
                },
                true,
            )),
        }
    }
    TempoMap::from_points(map.bpm, map.signature, without_repeats(map, points))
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
