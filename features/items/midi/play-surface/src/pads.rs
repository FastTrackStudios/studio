//! A kit's named notes as pads, sixteen to a bank, in the kit's own names
//! and colours.

use note_map::{NoteMap, Row, Shape};

/// The pads of a bank, four by four.
pub const BANK: usize = 16;
/// The most banks: what's past them is seldom struck.
const BANKS: usize = 4;

/// One pad.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pad {
    pub note: u8,
    pub name: String,
    pub colour: Option<[u8; 3]>,
    /// Sent before the note: the pedal where this sound needs it.
    pub controller: Option<(u8, u8)>,
}

/// Whether `map` is a kit's: its notes are struck, not held.
#[must_use]
pub fn is_kit(map: &NoteMap) -> bool {
    map.rows.iter().filter(|row| row.shape == Shape::Hit).count() * 2 > map.rows.len()
}

/// The pads of `map`: its kicks first, for a kit is played up from them,
/// then its rows from there up, then what it lists under them.
#[must_use]
pub fn pads(map: &NoteMap) -> Vec<Pad> {
    let rows = &map.rows;
    let first = rows.iter().position(is_kick).unwrap_or(rows.len());
    let after = rows.iter().rposition(is_kick).map_or(rows.len(), |last| last + 1);
    let above = rows[..first].iter().rev();
    let ordered = rows[first..after].iter().chain(above).chain(&rows[after..]);
    ordered.take(BANK * BANKS).map(pad).collect()
}

fn is_kick(row: &Row) -> bool {
    let said = if row.part.is_empty() { &row.name } else { &row.part };
    said.to_lowercase().starts_with("kick")
}

fn pad(row: &Row) -> Pad {
    Pad {
        note: row.pitch,
        name: row.name.clone(),
        colour: row.colour,
        controller: row.held.map(|held| (held.controller, held.low)),
    }
}
