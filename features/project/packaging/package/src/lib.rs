//! A song or a set collected into one folder, to be given to somebody with
//! no account and nothing of it on their computer.
//!
//! - [`needs_of`]: everything a song names that isn't in its text: its
//!   recordings, its plug-ins, and the files its instruments and models
//!   play from.
//! - [`Manifest`]: what a package holds, file by file, and of each song
//!   what went with it and what is only named. Recordings go; a plug-in, a
//!   library or a model that isn't in the song's own folder is somebody
//!   else's to give, so it's named and never copied.
//! - [`PackageAction`]: collecting one, checking it arrived whole, and
//!   bringing its songs and its set in.
//!
//! A package is laid out as a library is (`Songs/`, `Setlists/`), so a song
//! in it opens where it stands.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::string::{String, ToString};
use alloc::vec::Vec;

use effect_chains::Owner;
use project::ProjectState;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use signal::BlockKind;

#[cfg(test)]
mod tests;

/// The list of what a package holds, at its root.
pub const MANIFEST: &str = "package.json";
/// Where its songs are, each in a folder of its own.
pub const SONGS: &str = "Songs";
pub const SETLISTS: &str = "Setlists";
/// The version of [`Manifest`] written here.
pub const FORMAT: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NeedKind {
    /// A sound file an item plays.
    Recording,
    PlugIn,
    /// The instrument a sampler plays, or the kit of a guide.
    Instrument,
    /// An amp's capture, a cabinet's impulse.
    Model,
}

/// Something a song names and doesn't hold.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Need {
    pub kind: NeedKind,
    /// What a person calls it.
    pub name: String,
    /// As the song has it: a path, or a plug-in's id.
    pub written: String,
    /// The tracks that use it, each once; `Master`, `Monitoring` and `Mastering` too.
    pub wanted_by: Vec<String>,
    /// The effect blocks that use it, by id; none for a recording.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocks: Vec<String>,
}

/// Where a need is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "where", rename_all = "snake_case")]
pub enum Place {
    /// On this computer, or in the package.
    Here,
    /// Not in the package: it comes from its maker.
    Named,
    /// Nowhere: why.
    Missing { why: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Found {
    #[serde(flatten)]
    pub need: Need,
    #[serde(flatten)]
    pub place: Place,
}

/// `path`'s last part, whichever computer wrote it.
pub fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).find(|part| !part.is_empty()).unwrap_or(path)
}

/// Everything `song` names and doesn't hold, by kind and then by name.
pub fn needs_of(song: &ProjectState) -> Vec<Need> {
    let mut needs: Vec<Need> = Vec::new();
    let mut need = |kind, name: &str, written: &str, by: String, block: Option<&str>| {
        let known = needs.iter().position(|need| need.kind == kind && need.written == written);
        let at = known.unwrap_or_else(|| {
            needs.push(Need {
                kind,
                name: name.to_string(),
                written: written.to_string(),
                wanted_by: Vec::new(),
                blocks: Vec::new(),
            });
            needs.len() - 1
        });
        let need = &mut needs[at];
        if !need.wanted_by.contains(&by) {
            need.wanted_by.push(by);
        }
        need.blocks.extend(block.map(ToString::to_string));
    };
    let track = |id| song.tracks.get(id).map(|track| track.name.trim().to_string()).unwrap_or_default();
    for item in song.items.all() {
        for source in audio_item::sources([item]).filter(|source| !source.is_empty()) {
            need(NeedKind::Recording, file_name(source), source, track(item.track), None);
        }
    }
    let tracks = song
        .tracks
        .all()
        .iter()
        .flat_map(|track| [Owner::Track(track.id), Owner::Input(track.id)]);
    let items = song.items.all().iter().map(|item| Owner::Item(item.id));
    for owner in tracks.chain(items).chain([Owner::Master, Owner::Monitoring, Owner::Mastering]) {
        let by = || match owner {
            Owner::Track(id) | Owner::Input(id) => track(id),
            Owner::Item(id) => song.items.get(id).map(|item| track(item.track)).unwrap_or_default(),
            Owner::Master => "Master".to_string(),
            Owner::Monitoring => "Monitoring".to_string(),
            Owner::Mastering => "Mastering".to_string(),
        };
        let blocks = song
            .effects
            .chain(owner)
            .into_iter()
            .flat_map(|chain| &chain.lanes)
            .flat_map(|lane| &lane.blocks);
        for block in blocks {
            let id = Some(block.id.as_str());
            match &block.kind {
                // As its host knows it, `clap:com.example.reverb`.
                BlockKind::Plugin(_) => need(NeedKind::PlugIn, block.shown_name(), &block.kind.processor().to_string(), by(), id),
                // Signal's own keep the file they play from as their state;
                // one that keeps settings there has no path in it.
                BlockKind::Signal(_) => {
                    if let Some(path) = block.state.as_deref().filter(|state| is_a_path(state)) {
                        need(NeedKind::Instrument, file_name(path), path, by(), id);
                    }
                }
            }
            if let Some(asset) = &block.asset {
                need(NeedKind::Model, file_name(&asset.path), &asset.path, by(), id);
            }
        }
    }
    needs.sort_by(|a, b| (a.kind, &a.name, &a.written).cmp(&(b.kind, &b.name, &b.written)));
    needs
}

fn is_a_path(state: &str) -> bool {
    !state.contains(['{', '\n']) && state.contains(['/', '\\'])
}

/// A song in a package.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PackedSong {
    pub title: String,
    /// Its folder in the package.
    pub folder: String,
    #[serde(default)]
    pub needs: Vec<Found>,
}

/// A file of a package, as it was when it was put there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PackedFile {
    /// From the package's root, its parts apart by `/`.
    pub path: String,
    pub bytes: u64,
    pub blake3: String,
}

/// What a package holds.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Manifest {
    pub format: u32,
    pub name: String,
    /// The version and the system that made it.
    #[serde(default)]
    pub made_with: String,
    /// The set's file in it, when it's a set's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setlist: Option<String>,
    #[serde(default)]
    pub songs: Vec<PackedSong>,
    /// Every file but the manifest itself.
    #[serde(default)]
    pub files: Vec<PackedFile>,
}

impl Manifest {
    pub fn bytes(&self) -> u64 {
        self.files.iter().map(|file| file.bytes).sum()
    }

    /// What didn't go with it, each once: whoever opens it needs their own.
    pub fn left_out(&self) -> Vec<&Found> {
        let mut out: Vec<&Found> = Vec::new();
        for found in self
            .songs
            .iter()
            .flat_map(|song| &song.needs)
            .filter(|found| found.place != Place::Here)
        {
            if !out
                .iter()
                .any(|known| known.need.kind == found.need.kind && known.need.written == found.need.written)
            {
                out.push(found);
            }
        }
        out
    }

    /// How the files there now, each with its size and hash, differ from
    /// what was packed. One nobody packed is no fault.
    pub fn check(&self, there: impl Fn(&PackedFile) -> Option<(u64, String)>) -> Checked {
        let mut checked = Checked::default();
        for file in &self.files {
            match there(file) {
                None => checked.missing.push(file.path.clone()),
                Some((bytes, hash)) if bytes == file.bytes && hash == file.blake3 => checked.whole += 1,
                Some(_) => checked.changed.push(file.path.clone()),
            }
        }
        checked
    }
}

/// Two of `paths` that differ only in their letters' case: one file on
/// many computers.
pub fn same_name<'a>(paths: impl IntoIterator<Item = &'a str>) -> Option<PackageError> {
    let mut seen: Vec<(String, &str)> = paths.into_iter().map(|path| (path.to_lowercase(), path)).collect();
    seen.sort();
    let same = seen.windows(2).find(|two| two[0].0 == two[1].0)?;
    Some(PackageError::SameName {
        one: same[0].1.to_string(),
        other: same[1].1.to_string(),
    })
}

/// Whether `path`, from somebody else's list, stays inside the folder it's
/// taken from.
pub fn stays_inside(path: &str) -> bool {
    let is_name = |part: &str| !part.is_empty() && part != "." && part != ".." && !part.contains(['\\', ':', '\0']);
    path.split('/').all(is_name)
}

/// How a package stands against its own list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Checked {
    /// So many files are there as they were packed.
    pub whole: usize,
    pub missing: Vec<String>,
    pub changed: Vec<String>,
}

impl Checked {
    pub fn is_whole(&self) -> bool {
        self.missing.is_empty() && self.changed.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum PackageAction {
    /// Copy the song open, or every song of `setlist` that's on this
    /// computer, with the recordings they play into a new folder in `to` (or
    /// one `.zip` there), and list what they need besides. Nothing of the
    /// songs' own changes. Answers [`Collected`].
    Collect {
        #[serde(default)]
        setlist: Option<String>,
        to: String,
        #[serde(default)]
        zip: bool,
    },
    /// Read the package at `at` (its folder or its `.zip`) file by file
    /// against its own list. Answers [`Checked`].
    CheckPackage { at: String },
    /// Copy the songs and the set of the package at `at` to this computer's
    /// songs and setlists. What's here already stays as it is. Answers
    /// [`BroughtIn`].
    BringIn { at: String },
}

/// A package made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Collected {
    /// Its folder, or its `.zip`.
    pub path: String,
    pub songs: usize,
    pub bytes: u64,
    /// What didn't go with it.
    pub left_out: Vec<Found>,
    /// Songs of the set that aren't on this computer.
    pub not_here: Vec<String>,
}

/// What came of a package.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BroughtIn {
    /// The songs copied, by folder.
    pub songs: Vec<String>,
    /// Those here already, left as they are.
    pub already: Vec<String>,
    /// The set's file, when it was copied.
    pub setlist: Option<String>,
    pub left_out: Vec<Found>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum PackageError {
    #[error("save the song first: it has no folder to collect")]
    Untitled,
    #[error("no song of that set is on this computer")]
    NothingHere,
    #[error("this window has no songs and setlists of its own")]
    NoLibrary,
    #[error("{path} is there already")]
    AlreadyThere { path: String },
    #[error("{path} is among the songs it would hold: choose a folder outside them")]
    AmongTheSongs { path: String },
    #[error("{at} isn't a package: it has no {list}", list = MANIFEST)]
    NotAPackage { at: String },
    #[error("{at} was made by a later version")]
    TooNew { at: String },
    #[error("it isn't whole: {} missing, {} changed", .checked.missing.len(), .checked.changed.len())]
    NotWhole { checked: Checked },
    #[error("{one} and {other} are one file on some computers: rename one")]
    SameName { one: String, other: String },
    #[error("{path}: {why}")]
    Disk { path: String, why: String },
}

pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(PackageAction)
}
