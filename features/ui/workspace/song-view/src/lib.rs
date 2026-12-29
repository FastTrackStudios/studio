//! How one song looked in this computer's window when it was left, so it
//! looks the same when it's opened again.
//!
//! It's the person's, not the song's: a file of this computer's own
//! ([`file_name`]), never in the song's folder, never sent to anyone, no
//! undo step and nothing to save. A song never opened here has none and
//! opens as it always did; so does one whose file doesn't read, or says
//! something no window could show ([`SongView::read`]).
//!
//! - [`Arrangement`]: where the arrangement is zoomed and scrolled to, its
//!   open and shut folders, the tracks' heights, the lanes and takes shown,
//!   the tracks selected.
//! - [`Panels`]: the window's panels (the mixer open and how high, an
//!   effect's window and where it is). A layout made for other panels than
//!   the app has now is left alone ([`Panels::layout`]).
//!
//! The song goes on without this window (an edit from another computer, a
//! track gone): what a view names and the song no longer has is dropped by
//! whoever puts it back, the rest is put back.
#![forbid(unsafe_code)]

mod arrangement;
mod panels;

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

pub use self::arrangement::{Across, Arrangement};
pub use self::panels::{ByHand, Panels};

/// The format written. Another isn't read.
const FORMAT: u32 = 1;

/// The most a view is read of, bytes: far over any song's.
pub const AT_MOST: usize = 1024 * 1024;

/// The stretch a song was looped over, seconds, and whether it went round
/// it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Looped {
    pub start: f64,
    pub end: f64,
    pub on: bool,
}

/// How a song looked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SongView {
    format: u32,
    /// What the song held then (its version): a song that doesn't hold all
    /// of it is another one in the same place.
    pub held: Vec<u8>,
    /// Where it was played to, seconds.
    #[serde(default)]
    pub seconds: Option<f64>,
    /// Whether the metronome clicked.
    #[serde(default)]
    pub click: Option<bool>,
    /// Its loop; none if it had none.
    #[serde(default)]
    pub looped: Option<Looped>,
    pub arrangement: Arrangement,
    /// The panels; none when no window showed the song's.
    #[serde(default)]
    pub panels: Option<Panels>,
}

impl SongView {
    #[must_use]
    pub fn new(held: Vec<u8>, arrangement: Arrangement, panels: Option<Panels>) -> SongView {
        SongView {
            format: FORMAT,
            held,
            seconds: None,
            click: None,
            looped: None,
            arrangement,
            panels,
        }
    }

    /// The view in `text`; none for one that doesn't read, is of another
    /// format, or that no window could show.
    #[must_use]
    pub fn read(text: &[u8]) -> Option<SongView> {
        if text.len() > AT_MOST {
            return None;
        }
        let view: SongView = serde_json::from_slice(text).ok()?;
        let played = view.seconds.is_none_or(|at| at.is_finite() && at >= 0.0);
        let looped = |of: Looped| of.start.is_finite() && of.end.is_finite() && 0.0 <= of.start && of.start < of.end;
        let played = played && view.looped.is_none_or(looped);
        (view.format == FORMAT && !view.held.is_empty() && played && view.arrangement.can_be_shown()).then_some(view)
    }

    /// The text it's kept in; none for what couldn't be read again.
    #[must_use]
    pub fn text(&self) -> Option<Vec<u8>> {
        serde_json::to_vec(self).ok().filter(|text| SongView::read(text).is_some())
    }
}

/// The file the view of the song in `folder` is kept in. `folder` is the
/// real one (links followed), so one song has one view however it's named.
#[must_use]
pub fn file_name(folder: &std::path::Path) -> String {
    format!("{:x}.json", Sha256::digest(folder.as_os_str().as_encoded_bytes()))
}

#[cfg(test)]
mod tests;
