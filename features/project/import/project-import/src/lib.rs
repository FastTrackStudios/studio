//! What the engine asks of whoever imports and exports songs: a REAPER
//! project, or another program's ([`ImportSource`]), read into document actions and written from the song, and a
//! song old Studio saved found and imported. The engine keeps opening,
//! the session folder, the backups and the answers; what the files *are*
//! comes from the [`Importing`] an app's assembly gives it (`studio_assembly::import`
//! for Studio and Session). An app given none (Ignition) links no REAPER
//! or old-session code: those files aren't recognised, and the actions
//! that need them are refused by name ([`IMPORT`]).
//!
//! Moved out of `studio-engine` (its `parts/import_export.rs` and the
//! REAPER and old-song arms of `parts/session.rs`) as it was; what wasn't
//! carried is kept as its JSON and its words, so the answers are the same.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use project::{ProjectAction, ProjectState};
use serde::Serialize;

/// The import part's name, as a refusal says it.
pub const IMPORT: &str = "import";

/// One thing a file holds that the project doesn't: where it is and what,
/// as the importer's own types serialize them, and in words.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct NotCarried {
    pub place: serde_json::Value,
    pub what: serde_json::Value,
    #[serde(skip)]
    pub said: String,
}

impl NotCarried {
    /// One of an importer's own entries: its `place` and `what` as JSON,
    /// its words its `Display`.
    #[must_use]
    pub fn of(place: &impl Serialize, what: &impl Serialize, said: &impl std::fmt::Display) -> NotCarried {
        let json = |value: Result<serde_json::Value, serde_json::Error>| value.unwrap_or(serde_json::Value::Null);
        NotCarried {
            place: json(serde_json::to_value(place)),
            what: json(serde_json::to_value(what)),
            said: said.to_string(),
        }
    }
}

impl std::fmt::Display for NotCarried {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.said)
    }
}

/// A file read as the actions that build it from an empty document.
#[derive(Debug, Clone, PartialEq)]
pub struct Imported {
    pub actions: Vec<ProjectAction>,
    pub not_carried: Vec<NotCarried>,
    /// The media that wasn't where the file says and was found: the path
    /// the file has, and the one the actions play.
    pub moved: BTreeMap<String, String>,
}

/// A song old Studio saved, found: its format's name and its files.
#[derive(Debug, Clone, PartialEq)]
pub struct OldSong {
    pub format: String,
    /// The store, the old pair's session file, a Styx folder: whichever it has.
    pub files: Vec<PathBuf>,
}

/// A song old Studio saved, read for a new session folder.
#[derive(Debug, Clone, PartialEq)]
pub struct OldImported {
    pub format: String,
    pub title: String,
    pub actions: Vec<ProjectAction>,
    pub not_carried: Vec<NotCarried>,
}

/// The song written as another program's project.
#[derive(Debug, Clone, PartialEq)]
pub struct Written {
    pub bytes: Vec<u8>,
    /// What the project holds that the file doesn't, in words.
    pub not_written: Vec<String>,
}

/// Whose project a file is, by its name: what Open takes beside a session.
/// (A song old Studio saved is found by looking in it: [`Importing::find_old`].)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportSource {
    Reaper,
    Ableton,
    ProTools,
    Logic,
    Aaf,
    Dawproject,
}

impl ImportSource {
    pub const ALL: [ImportSource; 6] = [
        ImportSource::Reaper,
        ImportSource::Ableton,
        ImportSource::ProTools,
        ImportSource::Logic,
        ImportSource::Aaf,
        ImportSource::Dawproject,
    ];

    /// The endings its files have, lower case.
    #[must_use]
    pub const fn endings(self) -> &'static [&'static str] {
        match self {
            ImportSource::Reaper => &["rpp"],
            ImportSource::Ableton => &["als"],
            ImportSource::ProTools => &["ptx", "ptf", "pts"],
            ImportSource::Logic => &["logicx"],
            ImportSource::Aaf => &["aaf"],
            ImportSource::Dawproject => &["dawproject"],
        }
    }

    /// What it is, as a person says it.
    #[must_use]
    pub const fn called(self) -> &'static str {
        match self {
            ImportSource::Reaper => "a REAPER project",
            ImportSource::Ableton => "an Ableton Live set",
            ImportSource::ProTools => "a Pro Tools session",
            ImportSource::Logic => "a Logic project",
            ImportSource::Aaf => "an AAF file",
            ImportSource::Dawproject => "a DAWproject file",
        }
    }

    /// Whether it is a folder that other programs show as one file (a
    /// Logic project), not a file.
    #[must_use]
    pub const fn is_folder(self) -> bool {
        matches!(self, ImportSource::Logic)
    }

    /// What `path` is by its ending; none for a session or anything else.
    #[must_use]
    pub fn of(path: &Path) -> Option<ImportSource> {
        let ending = path.extension()?.to_str()?.to_ascii_lowercase();
        Self::ALL.into_iter().find(|source| source.endings().contains(&ending.as_str()))
    }

    /// What is at `path` on this computer: of that ending, and a file or a
    /// folder as its kind is.
    #[must_use]
    pub fn at(path: &Path) -> Option<ImportSource> {
        Self::of(path).filter(|source| if source.is_folder() { path.is_dir() } else { path.is_file() })
    }
}

/// What an app imports and exports.
pub trait Importing: Send + Sync {
    /// Another program's project at `path`, read: media it names by a path
    /// that's gone is looked for from its folder. The project itself stays
    /// as it is; media kept inside it is put beside it.
    ///
    /// # Errors
    /// It isn't one, or it doesn't read: why, in words.
    fn open(&self, source: ImportSource, path: &Path) -> Result<Imported, String>;

    /// The song old Studio saved at `path`, if it is one.
    fn find_old(&self, path: &Path) -> Option<OldSong>;

    /// The song old Studio saved at `from`, read for a session at `to`.
    ///
    /// # Errors
    /// It isn't one, or it doesn't read: why, in words.
    fn import_old(&self, from: &Path, to: &Path) -> Result<OldImported, String>;

    /// The song written as a REAPER project.
    fn write_reaper(&self, state: &ProjectState) -> Written;

    /// The song written as a DAWproject, its media looked at in `folder`.
    ///
    /// # Errors
    /// The file couldn't be made: why, in words.
    fn write_dawproject(&self, state: &ProjectState, folder: &Path) -> Result<Written, String>;
}

#[cfg(test)]
mod tests;
