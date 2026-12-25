//! A user library folder, hot reloaded over the shipped library.
//!
//! [`Watch::poll`] reads what changed since the last poll (a file's
//! modified time and length), and loads it. A file that fails keeps the
//! last good version playing; a deleted file brings the shipped version
//! of its name back, or takes the effect out when there is none.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::{EffectError, Library, Loaded, is_module, shipped, stem};

/// What one poll did, file by file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Loaded(String),
    /// It failed; the last good version still plays.
    Kept(EffectError),
    /// Deleted: the shipped one plays again.
    Restored(String),
    Removed(String),
    /// A module changed, so every effect was loaded again.
    Module(String),
}

/// A folder of `.luau` files and what each was when last read.
pub struct Watch {
    folder: PathBuf,
    seen: BTreeMap<PathBuf, (SystemTime, u64)>,
}

impl Watch {
    #[must_use]
    pub fn new(folder: impl Into<PathBuf>) -> Self {
        Self {
            folder: folder.into(),
            seen: BTreeMap::new(),
        }
    }

    #[must_use]
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Loads what changed in the folder into `library`.
    pub fn poll(&mut self, library: &mut Library) -> Vec<Change> {
        let now = scan(&self.folder);
        let mut changes = Vec::new();
        let gone: Vec<PathBuf> = self.seen.keys().filter(|path| !now.contains_key(*path)).cloned().collect();
        for path in gone {
            self.seen.remove(&path);
            changes.push(forget(library, &path));
        }
        let changed: Vec<PathBuf> = now
            .iter()
            .filter(|(path, stamp)| self.seen.get(*path) != Some(*stamp))
            .map(|(path, _)| path.clone())
            .collect();
        // Modules before effects, so an effect loads against the new ones.
        let (modules, effects): (Vec<_>, Vec<_>) = changed.into_iter().partition(|path| is_module(&file_name(path)));
        for path in &modules {
            if let Ok(text) = std::fs::read_to_string(path) {
                let name = stem(&file_name(path));
                library.set_module(&name, &text);
                changes.extend(library.reload_all().into_iter().map(Change::Kept));
                changes.push(Change::Module(name));
            }
        }
        for path in &effects {
            if let Ok(text) = std::fs::read_to_string(path) {
                let name = stem(&file_name(path));
                changes.push(match library.load(&name, &text) {
                    Loaded::Ok => Change::Loaded(name),
                    Loaded::Kept(error) => Change::Kept(error),
                });
            }
        }
        self.seen = now;
        changes
    }
}

/// A file left the folder: its shipped version comes back, if any.
fn forget(library: &mut Library, path: &Path) -> Change {
    let file = file_name(path);
    let name = stem(&file);
    match shipped::FILES.iter().find(|(shipped, _)| *shipped == file) {
        Some((_, text)) if is_module(&file) => {
            library.set_module(&name, text);
            library.reload_all();
            Change::Module(name)
        }
        Some((_, text)) => {
            library.load(&name, text);
            Change::Restored(name)
        }
        // A module of the user's own: what used it says so, and keeps playing.
        None if is_module(&file) => {
            library.remove_module(&name);
            library.reload_all();
            Change::Module(name)
        }
        None => {
            library.remove(&name);
            Change::Removed(name)
        }
    }
}

fn file_name(path: &Path) -> String {
    path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Every `.luau` file in `folder` (not below it), with its stamp.
fn scan(folder: &Path) -> BTreeMap<PathBuf, (SystemTime, u64)> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return BTreeMap::new();
    };
    entries
        .filter_map(Result::ok)
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "luau"))
        .filter_map(|entry| {
            let meta = entry.metadata().ok()?;
            Some((entry.path(), (meta.modified().ok()?, meta.len())))
        })
        .collect()
}
