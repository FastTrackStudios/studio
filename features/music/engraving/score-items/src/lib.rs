//! A MIDI item engraved as a staff along the arrangement's time (#1139):
//! the item's notes written for its track's instrument (clef, a grand staff
//! for harp and piano, a transposing part at its interval) with their
//! spelling and notation, cut into the bars the tempo map gives it, and laid
//! out by the one engraver as a single system whose barlines fall where the
//! arrangement's do. Pure code: what's engraved is a recording a Frame
//! canvas replays.
//!
//! - [`staff`]: an item and the tempo map as a staff's input.
//! - [`instrument`]: a track's clef, staves and written interval.
//! - [`written`]: the notes as the part is written (the score model).
//! - [`engrave`]: laid out at the bars' widths on screen, recorded.
//! - [`musicxml()`]: the same score as a file other notation programs open.

pub mod engrave;
pub mod instrument;
mod musicxml;
pub mod staff;
pub mod written;

pub use engrave::{Engraved, Geometry, Head, Inks, engrave, engrave_chart, engrave_chart_form, engrave_staff};
pub use instrument::{Instrument, StaffClef};
pub use musicxml::musicxml;
pub use staff::{Bar, Staff, StaffNote};
