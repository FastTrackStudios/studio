//! What every conversion to a REAPER project shares, so that each source
//! DAW's crate (`daw-convert-ableton`, `daw-convert-protools`,
//! `daw-convert-interchange`, `daw-convert-logic`) only maps its own format.
//!
//! The pieces, each written once:
//!
//! - [`reaper_color`]: a colour as REAPER writes one;
//! - [`deterministic_guid`]: the same GUID for the same track on every run;
//! - [`fixed_lane_settings`] and [`default_fixed_lanes`]: a track whose
//!   takes (a Pro Tools playlist, a Logic take folder) sit on fixed lanes;
//! - [`ConvertedFx`]: a plug-in's state already written as a REAPER FX block;
//! - [`with_track_notes`]: track notes, which the builder has no field for.
//!
//! These were private functions in `project-conversion`, moved here
//! unchanged.

mod colour;
mod fx;
mod guid;
mod lanes;
mod notes;

pub use colour::reaper_color;
pub use fx::ConvertedFx;
pub use guid::deterministic_guid;
pub use lanes::{default_fixed_lanes, fixed_lane_settings};
pub use notes::with_track_notes;

#[cfg(test)]
mod tests;
