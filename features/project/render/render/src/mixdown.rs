//! **What a render or a listen plays the song through**: a mix of its own
//! ([`Mixdown::start`]), made fresh for each file or point from the song as
//! it is, apart from playback, so a render never changes what is heard.
//! The engine provides it (its graph, built for a copy of the song); a test
//! provides one of its own.

use alloc::{boxed::Box, string::String, vec::Vec};

use marker::Marks;
use track::Tracks;

use crate::{Hears, Song};

/// The song a render is planned against, owned: what [`Song`] borrows,
/// where the files go, and a key that changes whenever anything heard
/// could change (what a listen kept is keyed on it).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SongNow {
    pub title: String,
    /// The folder the song's files are in; renders go beside them.
    pub folder: String,
    pub tracks: Tracks,
    pub marks: Marks,
    pub items_end: f64,
    pub selection: Option<(f64, f64)>,
    /// Changes with anything in the song.
    pub key: u64,
}

impl SongNow {
    /// As [`plan`](crate::plan) reads it.
    pub fn song(&self) -> Song<'_> {
        Song {
            title: &self.title,
            tracks: &self.tracks,
            marks: &self.marks,
            items_end: self.items_end,
            selection: self.selection,
        }
    }
}

/// One mix rendering, from where it started, block after block.
pub trait Mixing: Send {
    /// The next `frames` frames, interleaved stereo, appended to `out`.
    ///
    /// # Errors
    ///
    /// The graph couldn't render (a plug-in, the device).
    fn render(&mut self, frames: u64, out: &mut Vec<f32>) -> Result<(), String>;
}

/// What renders and listens play the song through.
pub trait Mixdown: Send + Sync {
    /// Frames a second it renders at: the engine's rate.
    fn rate(&self) -> u32;

    /// The song as it is now.
    fn song(&self) -> SongNow;

    /// A fresh mix of the song as it is now, hearing `hears` (the master,
    /// some tracks soloed as the solo buttons would, or one point of the
    /// mix), playing from `from` seconds.
    ///
    /// # Errors
    ///
    /// What it hears can't be heard (a point it can't tap), or the mix
    /// couldn't be made.
    fn start(&self, hears: &Hears, from: f64) -> Result<Box<dyn Mixing>, String>;
}
