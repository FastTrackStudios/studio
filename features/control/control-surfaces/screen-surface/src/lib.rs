//! **A control surface drawn on a screen** (AbleSet's Canvas, Studio's
//! way): elements placed on a grid, each showing something of Studio's
//! state and running Studio's actions when pressed. The design is
//! `DESIGN.md` beside this crate.
//!
//! - [`document`]: the surface's file (styx): its grid, variables and
//!   elements (buttons, labels, faders, meters, panels, the song's and
//!   section's progress, the bar, a metronome, a clock, the setlist, the
//!   desk's looks, the rig's groups).
//! - [`template`]: the `${path | format}` templates, conditions and
//!   colours, reading [`readings`] (every path, typed, in
//!   [`readings::PATHS`]).
//! - [`press`]: what a press runs: a `studio do` line made a call.
//! - [`edit`]: the editor's edits, checked.
//! - [`builtin`]: the surfaces Studio ships.

pub mod document;
pub mod edit;
pub mod press;
pub mod readings;
pub mod template;

#[cfg(test)]
mod tests;

/// Why a surface or an edit of it is refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SurfaceError {
    #[error("the surface can't be read: {why}")]
    Unreadable { why: String },
    #[error("the surface's grid has no cells")]
    NoGrid,
    #[error("two elements are called {id}")]
    ElementTwice { id: String },
    #[error("two variables are called {name}")]
    VariableTwice { name: String },
    #[error("{id} is off the grid or of no size")]
    OffTheGrid { id: String },
    #[error("no element is called {id}")]
    NoSuchElement { id: String },
    #[error("a ${{…}} in {text:?} isn't closed")]
    Unclosed { text: String },
    #[error("no format is called {format:?} (time, percent, whole, places n, db, upper)")]
    UnknownFormat { format: String },
    #[error("{text:?} isn't a condition (path, !path, path == value, !=, >, <)")]
    BadCondition { text: String },
    #[error("the press names no action")]
    NoAction,
    #[error("{word:?} isn't field=value")]
    BadArgument { word: String },
}

/// The surfaces Studio ships, each its styx text.
pub mod builtin {
    /// The lighting surface: the desk's looks fired by hand, its masters,
    /// and what the lights are doing now.
    pub const LIGHTING: &str = include_str!("../surfaces/lighting.styx");
    /// Transport and navigation: play, stop, the song and section, the set.
    pub const TRANSPORT: &str = include_str!("../surfaces/transport.styx");

    /// Every one, by name.
    pub const ALL: &[(&str, &str)] = &[("Lighting", LIGHTING), ("Transport", TRANSPORT)];
}
