//! The moves as stretch markers, for sustained parts and voices.

use super::{Move, Settings};

/// The slowest a stretch between two markers plays,
const SLOWEST: f64 = 0.7;
/// and the fastest. In between it is hardly heard.
const FASTEST: f64 = 1.4;

/// A stretch marker: `source` in the recording plays at `position`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Marker {
    pub position: f64,
    pub source: f64,
}

/// The stretch markers that carry out `moves` within `span`, whose ends stay.
///
/// Both columns rise. Between two markers the recording plays at 0.7 to 1.4
/// times its speed: where the moves ask for more, the notes on both sides
/// share what is missing. Of notes closer than `least_note` the surest has
/// the marker.
#[must_use]
pub fn markers(moves: &[Move], span: (f64, f64), settings: &Settings) -> Vec<Marker> {
    let (start, end) = span;
    if end <= start {
        return Vec::new();
    }
    let least = settings.least_note.max(1e-3);
    let mut kept: Vec<&Move> = Vec::new();
    // Up to the edge itself: a note there cannot move without the edge.
    for m in moves.iter().filter(|m| m.from > start + 1e-3 && m.from < end - 1e-3) {
        match kept.last_mut() {
            Some(last) if m.from - last.from < least => {
                if m.sure > last.sure {
                    *last = m;
                }
            }
            _ => kept.push(m),
        }
    }
    let wanted: Vec<(f64, f64)> = kept.iter().map(|m| (m.from - start, m.to - start)).collect();
    let forward = held(&wanted, end - start);
    // The same from the other end, so that neither side of a tight spot gives way alone.
    let turned: Vec<(f64, f64)> = wanted.iter().rev().map(|w| (end - start - w.0, end - start - w.1)).collect();
    let mut backward = held(&turned, end - start);
    backward.reverse();

    let edge = |at: f64| Marker { position: at, source: at };
    let inside = kept.iter().zip(forward.iter().zip(&backward)).map(|(m, (f, b))| Marker {
        position: start + (f + (end - start - b)) / 2.0,
        source: m.from,
    });
    std::iter::once(edge(start))
        .chain(inside)
        .chain(std::iter::once(edge(end)))
        .collect()
}

/// Positions as near to the `wanted` (source, position) as the speeds allow,
/// each after the one before it, from 0 to `length`, which both stay.
fn held(wanted: &[(f64, f64)], length: f64) -> Vec<f64> {
    let (mut source, mut position) = (0.0, 0.0);
    wanted
        .iter()
        .map(|&(at, to)| {
            let (gone, left) = (at - source, length - at);
            let from = (position + gone / FASTEST).max(length - left / SLOWEST);
            let until = (position + gone / SLOWEST).min(length - left / FASTEST);
            source = at;
            position = to.max(from).min(until);
            position
        })
        .collect()
}
