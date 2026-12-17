//! What the bay asks of the disk: a look at the session's media ([`scan`]),
//! a file renamed ([`rename`]), unused files deleted ([`delete`]). Each
//! blocks on the disk: the window runs them on a thread of their own,
//! never its own.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use media::Availability;

use crate::model::{Facts, Header, Kind, Scan};

/// The folders a session keeps its media in, besides those its files are in.
const MEDIA_FOLDERS: [&str; 2] = ["Media", "media"];

/// What's on disk of the session in `folder`: each `used` file's facts
/// (`availability` is the media store's answer for an id), and the media
/// files in its media folders (`Media/`, and each folder a used file is in)
/// that nothing uses.
#[must_use]
pub fn scan(folder: &Path, used: &[String], availability: &dyn Fn(&str) -> Availability) -> Scan {
    let files: BTreeMap<String, Facts> = used
        .iter()
        .map(|id| (id.clone(), facts(&path_of(folder, id), availability(id))))
        .collect();
    let taken: BTreeSet<String> = used.iter().map(|id| id.to_lowercase()).collect();
    let mut looked: BTreeSet<PathBuf> = BTreeSet::new();
    let mut unused = BTreeMap::new();
    let folders = MEDIA_FOLDERS.iter().map(|name| (*name).to_owned()).chain(
        used.iter()
            .filter_map(|id| within(id).then(|| id.rsplit_once('/').map(|(dir, _)| dir.to_owned())).flatten()),
    );
    for relative in folders {
        let dir = folder.join(&relative);
        // A case-insensitive disk has `Media` and `media` as one folder.
        let Ok(real) = dir.canonicalize() else { continue };
        if !looked.insert(real) {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.filter_map(Result::ok) {
            let Ok(name) = entry.file_name().into_string() else { continue };
            let id = format!("{relative}/{name}");
            let is_file = entry.file_type().is_ok_and(|kind| kind.is_file());
            if !is_file || name.starts_with('.') || Kind::of_path(&name) == Kind::Other || taken.contains(&id.to_lowercase()) {
                continue;
            }
            unused.insert(id, facts(&entry.path(), Availability::Here));
        }
    }
    Scan { files, unused, done: true }
}

/// Where `id` is: itself when absolute, else inside `folder`.
fn path_of(folder: &Path, id: &str) -> PathBuf {
    let path = Path::new(id);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        folder.join(path)
    }
}

/// Whether `id` is a path inside the session's folder: relative, never up.
fn within(id: &str) -> bool {
    let path = Path::new(id);
    !id.is_empty() && path.components().all(|part| matches!(part, Component::Normal(_)))
}

/// What a file at `path` is, given whether the store has it.
fn facts(path: &Path, availability: Availability) -> Facts {
    let here = availability == Availability::Here;
    let size = here.then(|| std::fs::metadata(path).ok().map(|meta| meta.len())).flatten();
    // A WAV's header says what it is; anything else would be decoded to
    // know, which a look doesn't do.
    let info = (here && Kind::of_path(&path.to_string_lossy()) == Kind::Audio)
        .then(|| audio_files::probe(path).ok())
        .flatten()
        .map(|info| Header {
            seconds: info.duration_secs(),
            channels: info.channels,
            rate: info.sample_rate,
        });
    Facts { availability, info, size }
}

/// Why a file couldn't be renamed or deleted.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DiskError {
    #[error("{id} isn't a file inside the session's folder")]
    Outside { id: String },
    #[error("there's already a file at {id}")]
    Exists { id: String },
    #[error("{id}: {why}")]
    Failed { id: String, why: String },
}

/// The file `from` renamed `to`, both inside the session's `folder`. Never
/// over another file.
///
/// # Errors
/// Either isn't inside the folder, `to` is taken, or the disk refused.
pub fn rename(folder: &Path, from: &str, to: &str) -> Result<(), DiskError> {
    for id in [from, to] {
        if !within(id) {
            return Err(DiskError::Outside { id: id.to_owned() });
        }
    }
    let target = folder.join(to);
    if target.exists() {
        return Err(DiskError::Exists { id: to.to_owned() });
    }
    std::fs::rename(folder.join(from), target).map_err(|why| DiskError::Failed {
        id: from.to_owned(),
        why: why.to_string(),
    })
}

/// The files `ids`, inside the session's `folder`, deleted: what each came to.
#[must_use]
pub fn delete(folder: &Path, ids: &[String]) -> Vec<(String, Result<(), DiskError>)> {
    ids.iter()
        .map(|id| {
            let done = if within(id) {
                std::fs::remove_file(folder.join(id)).map_err(|why| DiskError::Failed {
                    id: id.clone(),
                    why: why.to_string(),
                })
            } else {
                Err(DiskError::Outside { id: id.clone() })
            };
            (id.clone(), done)
        })
        .collect()
}
