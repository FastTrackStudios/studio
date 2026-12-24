//! Tightening a recorded part: a bass or a guitar to the edited drums
//! ([`against_hits`]), a doubled vocal or guitar to its lead
//! ([`against_lead`]).
//!
//! Both answer [`Move`]s: where each note was played and where it goes.
//! [`tightness`] says what that is worth, for a preview; [`pieces`] turns
//! the moves into slices and [`markers`] into stretch markers. Nothing here
//! touches a document: the plan is for somebody else to carry out.
//!
//! All times are seconds on one clock: the notes', the hits', the samples'.

mod hits;
mod lead;
mod markers;
mod pieces;
mod settle;

pub use hits::against_hits;
pub use lead::against_lead;
pub use markers::{Marker, markers};
pub use pieces::{Piece, pieces};

/// Under this, a move is a guess that somebody should listen to.
const SURE: f64 = 0.5;
/// A shorter move than this is none at all, seconds.
const STILL: f64 = 1e-4;

/// What a part and its lead are, for how the two are compared.
pub use alignment::Material;

/// One played note, or one drum hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Note {
    /// Its onset, seconds.
    pub at: f64,
    /// How hard it was played, 0 to 1.
    pub strength: f64,
}

/// How a part is tightened.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// How much of the way each note goes, 0 to 1.
    pub strength: f64,
    /// The furthest a note is matched and moved, seconds.
    pub window: f64,
    /// A note already this close is not moved, seconds.
    pub leave: f64,
    /// Notes closer together than this are one (a flam, a grace note), seconds.
    pub least_note: f64,
    /// Against a lead: a voice doubled, or an instrument.
    pub material: Material,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            strength: 1.0,
            window: 0.08,
            leave: 0.004,
            least_note: 0.04,
            material: Material::DoubleTrack,
        }
    }
}

/// Where one note goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Move {
    /// Where it was played.
    pub from: f64,
    /// Where it goes.
    pub to: f64,
    /// The reference onset it follows; `None` when it only keeps its place
    /// among its neighbours.
    pub against: Option<f64>,
    /// How sure the match is, 0 to 1.
    pub sure: f64,
}

impl Move {
    /// How far it goes: positive is later.
    #[must_use]
    pub fn shift(&self) -> f64 {
        self.to - self.from
    }
}

/// How close a part is to its reference, before and after.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tightness {
    /// How many notes there are.
    pub notes: usize,
    /// The average distance to the reference as played, over the notes that follow one.
    pub before_ms: f64,
    /// The same after the moves.
    pub after_ms: f64,
    /// The furthest any of them still is after the moves.
    pub worst_ms: f64,
    /// How many notes move.
    pub moved: usize,
    /// The ones worth listening to.
    pub unsure: Vec<Move>,
}

/// What `moves` does to the part, for a preview.
#[must_use]
pub fn tightness(moves: &[Move]) -> Tightness {
    let distances: Vec<(f64, f64)> = moves
        .iter()
        .filter_map(|m| m.against.map(|r| ((m.from - r).abs(), (m.to - r).abs())))
        .collect();
    let count = distances.len().max(1) as f64;
    Tightness {
        notes: moves.len(),
        before_ms: 1e3 * distances.iter().map(|d| d.0).sum::<f64>() / count,
        after_ms: 1e3 * distances.iter().map(|d| d.1).sum::<f64>() / count,
        worst_ms: 1e3 * distances.iter().map(|d| d.1).fold(0.0, f64::max),
        moved: moves.iter().filter(|m| m.shift().abs() > STILL).count(),
        unsure: moves.iter().filter(|m| m.sure < SURE).copied().collect(),
    }
}

#[cfg(test)]
mod tests;
