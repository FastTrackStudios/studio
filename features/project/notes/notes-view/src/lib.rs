//! The notes panel: the song's review notes (its points of interest, each a
//! note at a place in the song, to check off), at the window's far right.
//! A note is added where the playhead is, typed into, ticked done, gone to
//! (a press on its time), or taken off; done ones cleared together. Every
//! gesture is one `marker::PointOfInterestAction`, the value `session do
//! points_of_interest.*` sends: [`model`] decides which, the component only
//! draws and forwards.

pub mod model;
mod view;

pub use view::NotesPanel;

#[cfg(test)]
mod tests;
