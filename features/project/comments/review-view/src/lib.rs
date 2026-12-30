//! The comments on a mix, on screen: a pin at each on the mix's waveform, the
//! list in song order with the replies under them, and the field that writes
//! one at the moment that's heard.
//!
//! The host fills a [`Review`] (what is shown, and where a press goes) and
//! draws [`ReviewPage`], or [`ReviewPanel`] beside an arrangement. The rules
//! are plain functions: [`list`] (what each row says, which one is playing)
//! and [`writing`] (the moment a comment is about, its range, what sending it
//! does).

#![forbid(unsafe_code)]

pub mod album;
pub mod list;
mod page;
pub mod writing;

use comment::{CommentAction, Writer};
use dioxus::prelude::*;
use project::ProjectState;

pub use mix_wave::Shapes;
pub use page::{ReviewPage, ReviewPanel};

/// What the page shows and where a press goes: the host's, shared down.
#[derive(Clone, Copy)]
pub struct Review {
    pub project: ReadSignal<ProjectState>,
    /// Where the song is, seconds along it.
    pub playhead: ReadSignal<f64>,
    pub playing: ReadSignal<bool>,
    /// Who writes here.
    pub me: ReadSignal<Writer>,
    /// A comment written, changed, ticked or taken back: one step of undo.
    pub run: Callback<CommentAction>,
    /// The playhead to these seconds.
    pub go: Callback<f64>,
    /// What the recordings look like; none where nobody can say.
    pub shapes: Option<Shapes>,
    /// Milliseconds since 1970.
    pub today: Callback<(), u64>,
    /// The window's keys back to it once a comment is written: none where
    /// only the field has any.
    pub rest: Option<Callback<()>>,
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod window;
