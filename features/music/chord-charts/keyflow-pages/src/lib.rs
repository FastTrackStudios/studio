//! Keyflow's screens (docs/apps.md, "Keyflow"): Home and the chart, in the
//! family's window (`app-frame`), configured as Keyflow's:
//!
//! - the toolbar row: the input mode (Text, Note, Duration), the note
//!   values, dot, tie, rest, triplet, the accidentals;
//! - the left panel: the palette ([`palette`], MuseScore's: palettes that
//!   open and shut, searched), inserting at the selection;
//! - the centre: the engraved chart (`notation_view::EngravedPage`), edited
//!   on the page;
//! - the right panel: the chart's Text (typed, engraved as it's typed,
//!   what doesn't read said by line) or the Inspector of what's selected;
//! - the status line: the mode, where the editing is, the errors.
//!
//! Every button and key is an [`actions::Action`], one list.

pub mod actions;
pub mod chart;
pub mod import;
pub mod link;
pub mod live;
pub mod notes;
pub mod palette;
pub mod playback;
pub mod parts;
pub mod remote;
pub mod state;
pub mod supply;
pub mod theory;
pub mod window;

#[cfg(test)]
mod tests;
