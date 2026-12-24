//! Finding a song's media again when it isn't where the song says.
//!
//! A song names each file by a path. Moved to another disk or another
//! computer, or its takes shared with a song beside it whose folder is
//! elsewhere now, that path leads nowhere and the item is silent. REAPER
//! then looks for a file of the same name; so do we, beside the song and in
//! the folders of the songs next to it ([`Near`]), and say what was found
//! ([`Finding`]).
//!
//! A name alone isn't proof: two songs each have a `Kick-001.wav`.
//! [`choose`] takes the one whose folders agree the most with the path the
//! song gave (`…/set in stone/Media/x.wav` is the one under a folder called
//! `set in stone`), and none at all when two different files agree equally:
//! a silent item is better than a wrong one.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{string::String, vec::Vec};
use core::cmp::Reverse;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Where a file of the wanted name was come upon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Near {
    /// Under the song's own folder, or the one chosen to look in.
    Here,
    /// Under a folder beside the song's: another song of the album.
    Beside,
}

/// A file of the wanted name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub path: String,
    pub bytes: u64,
    pub near: Near,
}

/// A file found again: every item playing `from` plays `to`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Found {
    pub from: String,
    pub to: String,
}

/// What looking for a song's missing media came to.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Finding {
    pub found: Vec<Found>,
    /// The paths of those still missing, as the song names them.
    pub missing: Vec<String>,
}

impl Finding {
    /// Nothing was missing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.found.is_empty() && self.missing.is_empty()
    }

    /// This as it stands in a song that names `sources`: a file found whose
    /// old path is named again (its finding was undone) is missing.
    #[must_use]
    pub fn standing<'a>(&self, sources: impl IntoIterator<Item = &'a str>) -> Finding {
        let named: alloc::collections::BTreeSet<&str> = sources.into_iter().collect();
        let (undone, found): (Vec<Found>, Vec<Found>) = self.found.iter().cloned().partition(|found| named.contains(found.from.as_str()));
        let missing = undone
            .into_iter()
            .map(|undone| undone.from)
            .chain(self.missing.iter().cloned())
            .collect();
        Finding { found, missing }
    }
}

/// What can be asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum MediaFindingAction {
    /// Look for every file the song names that isn't there: in `folder`, or
    /// beside the song and in the songs' folders next to it. Items play what
    /// is found, as one step; with `dry_run` only the answer is given.
    FindMissing {
        #[serde(default)]
        folder: Option<String>,
        #[serde(default)]
        dry_run: bool,
    },
}

/// Why it couldn't look.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum Refused {
    #[error("there's no folder {folder}")]
    NoFolder { folder: String },
    #[error("the song isn't in a folder yet: choose one to look in")]
    NoSongFolder,
}

/// A path's parts, whichever system wrote it.
fn parts(path: &str) -> impl DoubleEndedIterator<Item = &str> {
    path.split(['/', '\\']).filter(|part| !part.is_empty())
}

/// The file's name in `path`, as names are compared: whichever system wrote
/// the path, ignoring case.
#[must_use]
pub fn name_of(path: &str) -> String {
    parts(path).next_back().unwrap_or_default().to_lowercase()
}

/// How many of the folders over the file `a` and `b` agree on, from the
/// file up.
fn shared_folders(a: &str, b: &str) -> usize {
    parts(a)
        .rev()
        .skip(1)
        .zip(parts(b).rev().skip(1))
        .take_while(|(a, b)| a.eq_ignore_ascii_case(b))
        .count()
}

/// Which of `places` (each of the wanted name) is the file the song calls
/// `wanted`: the one agreeing on the most folders, then the nearest. None
/// when there's none, or when two that agree equally aren't the same size.
#[must_use]
pub fn choose<'a>(wanted: &str, places: &'a [Place]) -> Option<&'a Place> {
    let rank = |place: &Place| (Reverse(shared_folders(wanted, &place.path)), place.near);
    let best = places.iter().map(rank).min()?;
    let mut equal = places.iter().filter(|place| rank(place) == best);
    let first = equal.clone().min_by(|a, b| a.path.cmp(&b.path))?;
    equal.all(|place| place.bytes == first.bytes).then_some(first)
}

/// Each of `wanted` looked for with `places` (the files of a name, by
/// [`name_of`]).
#[must_use]
pub fn find<'a>(wanted: impl IntoIterator<Item = &'a str>, places: impl Fn(&str) -> Vec<Place>) -> Finding {
    let mut finding = Finding::default();
    for from in wanted {
        match choose(from, &places(&name_of(from))) {
            Some(place) => finding.found.push(Found {
                from: from.into(),
                to: place.path.clone(),
            }),
            None => finding.missing.push(from.into()),
        }
    }
    finding
}

#[cfg(test)]
mod tests;
