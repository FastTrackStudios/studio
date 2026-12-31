//! A song's shared base (docs/apps.md, "One shared session"): what every
//! app holds of a song, whatever its own layer. Session adds tracks and
//! the mix, Ignition its lighting, Signal its chains; each shows and plays
//! against this.
//!
//! - [`SongBase`]: the song's span, its [`Section`]s, its tempo map and its
//!   [`Reference`] audio, as values.
//! - [`sections`]: which of a song's regions are its sections (the rule
//!   the progress bar and every app share).
//! - [`SongBases`]: the service an app holds for the song open now; a test
//!   hands it the generated fake.
//!
//! On disk nothing changes: a song's `.session` holds the base with
//! Session's layer, and an implementation reads it out of the project
//! (`song-base-project`).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::collections::BTreeSet;
use alloc::string::String;
use alloc::vec::Vec;

use marker::{Marks, Region};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tempo_map::TempoMap;
use track::{TrackId, Tracks};

/// A song's shared base: what every app holds of it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SongBase {
    /// Where the song starts (`=START`, or 0) and ends, in seconds.
    pub start: f64,
    pub end: f64,
    /// In time order.
    pub sections: Vec<Section>,
    /// Bars and beats follow from it.
    pub tempo: TempoMap,
    /// The song's reference audio: every clip on its reference tracks, in
    /// time order. None: the song has no reference.
    pub reference: Vec<Reference>,
}

impl SongBase {
    /// How long it is, in seconds: never negative.
    #[must_use]
    pub fn length(&self) -> f64 {
        (self.end - self.start).max(0.0)
    }

    /// The section playing at `seconds`, by its index: the last one started
    /// by then that hasn't ended.
    #[must_use]
    pub fn section_at(&self, seconds: f64) -> Option<usize> {
        self.sections
            .iter()
            .rposition(|section| section.start <= seconds && seconds < section.end)
    }
}

/// One section of a song: a named span.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Section {
    pub name: String,
    /// Its colour as `0xRRGGBB`, when it has one.
    pub colour: Option<u32>,
    /// Where it is in the song, in seconds.
    pub start: f64,
    pub end: f64,
}

/// One clip of a song's reference audio.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Reference {
    /// Its media, as the session names it (a path, or a library id).
    pub source: String,
    /// Where it starts on the timeline, and for how long, in seconds.
    pub at: f64,
    pub length: f64,
    /// How far into its media it starts, in seconds of media.
    pub offset: f64,
}

/// The named sections lane, in time order. Older songs use the
/// lane with the most regions, the lowest lane on a tie. One lane of song
/// parts, as old Studio's chart import stamped them; a song-long region on
/// another lane isn't taken for a section.
#[must_use]
pub fn sections(marks: &Marks) -> Vec<&Region> {
    let lane_of = |region: &Region| region.lane.unwrap_or(0);
    if let Some(index) = marks.lanes().iter().position(|name| name.eq_ignore_ascii_case("sections")) {
        return marks.regions().iter().filter(|region| lane_of(region) as usize == index).collect();
    }
    let mut counts: Vec<(u32, usize)> = Vec::new();
    for region in marks.regions() {
        match counts.iter_mut().find(|(lane, _)| *lane == lane_of(region)) {
            Some((_, count)) => *count += 1,
            None => counts.push((lane_of(region), 1)),
        }
    }
    let Some(lane) = counts
        .iter()
        .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))
        .map(|(lane, _)| *lane)
    else {
        return Vec::new();
    };
    marks.regions().iter().filter(|region| lane_of(region) == lane).collect()
}

/// Whether a track's own name makes it a reference: `Reference` or
/// `References` (any case: Studio's sessions, old Studio's folders and the
/// golden template's `REFERENCES` folder), or tagged `+G:REFERENCE` (old
/// Studio's group tag, on a song's `SONG REFERENCE` track).
#[must_use]
pub fn names_a_reference(name: &str) -> bool {
    let name = name.trim();
    name.eq_ignore_ascii_case("reference") || name.eq_ignore_ascii_case("references") || name.to_ascii_uppercase().contains("+G:REFERENCE")
}

/// A song's reference tracks: each named or tagged a reference
/// ([`names_a_reference`]), and every track in one (a `Reference` folder's
/// children).
#[must_use]
pub fn reference_tracks(tracks: &Tracks) -> BTreeSet<TrackId> {
    tracks_named(tracks, names_a_reference)
}

/// Each track whose name, or a folder it's in, `names` says.
#[must_use]
pub fn tracks_named(tracks: &Tracks, names: fn(&str) -> bool) -> BTreeSet<TrackId> {
    let tracks = tracks.all();
    let named = |id: TrackId| tracks.iter().find(|track| track.id == id);
    tracks
        .iter()
        .filter(|track| {
            // Up through its folders (a merged document never loops: `Tracks` drops one).
            let mut at = Some(*track);
            let mut steps = 0;
            while let Some(one) = at {
                if names(&one.name) {
                    return true;
                }
                steps += 1;
                at = one.parent.filter(|_| steps < tracks.len()).and_then(named);
            }
            false
        })
        .map(|track| track.id)
        .collect()
}

/// The base of the song open now, as every app holds it. Code that holds a
/// [`SongBasesRef`] never rebuilds when the engine changes, and a test
/// hands it the generated fake.
// conformance:none. One read of a value: the base's rules are the
// functions above, tested here, and the one implementation's reading of a
// project is tested in `song-base-project`.
#[architect::service(fake)]
pub trait SongBases {
    /// The base of the song open now; the empty base with none open.
    #[traced(skip)]
    fn base(&self) -> SongBase;
}

#[cfg(test)]
mod tests;
