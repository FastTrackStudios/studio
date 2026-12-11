//! A setlist the owner keeps outside Studio (a setlist note in his vault,
//! each song's REAPER project and Keyflow chart beside its note) made
//! Studio's own: its songs' sessions, the library's songs and the setlist,
//! as values and actions. Pure code: the texts come in, values go out; the
//! app reads the files and writes what comes back (`studio import-setlist`).
//!
//! - [`vault`]: the setlist note read (its sets, each song's line).
//! - [`session`]: a `.rpp` made a session by the tree's importer, its media
//!   played where it is.
//! - [`chart`]: a song's `.kf` laid into its session (the in-session chart
//!   the arrangement's chart lane and the Music Stand read), and how its
//!   sections line up with the session's regions.
//! - [`show`]: where each song is in a show kept as one session.
//! - [`sections`]: the sections coloured by kind, as old Studio did on opening.
//! - [`plan`]: the library's and the setlist's actions.

pub mod chart;
pub mod plan;
pub mod sections;
pub mod session;
pub mod show;
pub mod vault;

#[cfg(test)]
mod tests;
