//! What the engine asks of whoever imports and exports songs: a REAPER
//! project read into document actions and written from the song, and a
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

/// What an app imports and exports.
pub trait Importing: Send + Sync {
    /// A REAPER project's text, read; its file is in `folder`, where media
    /// it names by a path that's gone is looked for.
    ///
    /// # Errors
    /// It isn't one: why, in words.
    fn reaper(&self, text: &str, folder: &Path) -> Result<Imported, String>;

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
