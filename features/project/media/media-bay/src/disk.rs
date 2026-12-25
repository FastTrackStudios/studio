//! What the bay asks of the disk: a look at the session's media ([`scan`]),
//! a file renamed ([`rename`]), unused files put aside ([`put_aside`]).
//! Each blocks on the disk: the window runs them on a thread of their own,
//! never its own.
//!
//! Nothing here destroys a sound file: what nothing uses now may be what an
//! undo brings back, and is what another song plays when two share a folder.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use media::{ASIDE, Availability};

use crate::model::{Facts, Header, Kind, Scan};

/// The folders a session keeps its media in, besides those its files are in.
const MEDIA_FOLDERS: [&str; 2] = ["Media", "media"];

/// What's on disk of the session in `folder`: each `used` file's facts
/// (`availability` is the media store's answer for an id), and the media
/// files in its media folders (`Media/`, and each folder a used file is in)
/// that nothing uses. A file is used however it's named (by its whole path
/// too), and a media folder that's a link to somewhere else is other songs'
/// as well: nothing in it is called unused.
#[must_use]
pub fn scan(folder: &Path, used: &[String], availability: &dyn Fn(&str) -> Availability) -> Scan {
    let files: BTreeMap<String, Facts> = used
        .iter()
        .map(|id| (id.clone(), facts(&path_of(folder, id), availability(id))))
        .collect();
    let taken: BTreeSet<String> = used.iter().map(|id| id.to_lowercase()).collect();
    let playing = Playing::of(folder, used);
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
        if Path::new(&relative).starts_with(ASIDE) || !is_own(folder, &real) || !looked.insert(real) {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.filter_map(Result::ok) {
            let Ok(name) = entry.file_name().into_string() else { continue };
            let id = format!("{relative}/{name}");
            let is_file = entry.file_type().is_ok_and(|kind| kind.is_file());
            if !is_file
                || name.starts_with('.')
                || Kind::of_path(&name) == Kind::Other
                || taken.contains(&id.to_lowercase())
                || playing.has(&entry.path())
            {
                continue;
            }
            unused.insert(id, facts(&entry.path(), Availability::Here));
        }
    }
    Scan { files, unused, done: true }
}

/// The files a song plays, as the disk knows them: one file has one name
/// here, whatever the song calls it, and the name it had before it was
/// renamed ([`rename`]) is that file too.
struct Playing(BTreeSet<OneFile>);

/// A file by its number where the disk has them, else by its real path.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum OneFile {
    #[cfg(unix)]
    Numbered { device: u64, inode: u64 },
    #[cfg(not(unix))]
    At(PathBuf),
}

impl OneFile {
    fn at(path: &Path) -> Option<OneFile> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            std::fs::metadata(path).ok().map(|found| OneFile::Numbered {
                device: found.dev(),
                inode: found.ino(),
            })
        }
        #[cfg(not(unix))]
        {
            path.canonicalize().ok().map(OneFile::At)
        }
    }
}

impl Playing {
    fn of(folder: &Path, used: &[String]) -> Playing {
        Playing(used.iter().filter_map(|id| OneFile::at(&path_of(folder, id))).collect())
    }

    fn has(&self, path: &Path) -> bool {
        OneFile::at(path).is_some_and(|file| self.0.contains(&file))
    }
}

/// Whether `real` (a real path) is in the song's own folder.
fn is_own(folder: &Path, real: &Path) -> bool {
    folder.canonicalize().is_ok_and(|folder| real.starts_with(folder))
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

/// Why a file couldn't be renamed or put aside.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DiskError {
    #[error("{id} isn't a file inside the session's folder")]
    Outside { id: String },
    #[error("the song plays {id}")]
    Used { id: String },
    #[error("there's already a file at {id}")]
    Exists { id: String },
    #[error("{id}: {why}")]
    Failed { id: String, why: String },
}

/// The file `from` renamed `to`, both inside the session's `folder`. Never
/// over another file. One the song plays (`used`) keeps its old name too,
/// as another name of the one file: an undo to before the rename plays it,
/// and no new take is given that name.
///
/// # Errors
/// Either isn't inside the folder, `to` is taken, or the disk refused.
pub fn rename(folder: &Path, from: &str, to: &str, used: &[String]) -> Result<(), DiskError> {
    for id in [from, to] {
        if !within(id) {
            return Err(DiskError::Outside { id: id.to_owned() });
        }
    }
    let (source, target) = (folder.join(from), folder.join(to));
    let is_played = Playing::of(folder, used).has(&source);
    if target.exists() {
        // Back to the name it had: it's there still. Told apart by capitals
        // alone, they may be one name to this disk, which is written anew.
        let is_the_same = is_played && OneFile::at(&target) == OneFile::at(&source);
        return if is_the_same && from.to_lowercase() == to.to_lowercase() {
            std::fs::rename(source, target).map_err(|why| DiskError::Failed {
                id: from.to_owned(),
                why: why.to_string(),
            })
        } else if is_the_same {
            Ok(())
        } else {
            Err(DiskError::Exists { id: to.to_owned() })
        };
    }
    // In a folder linked from elsewhere it's other songs' too, which would
    // lose it.
    if source.canonicalize().is_ok_and(|real| !is_own(folder, &real)) {
        return Err(DiskError::Outside { id: from.to_owned() });
    }
    // A disk that can't give a file two names renames it.
    if is_played && std::fs::hard_link(&source, &target).is_ok() {
        return Ok(());
    }
    std::fs::rename(source, target).map_err(|why| DiskError::Failed {
        id: from.to_owned(),
        why: why.to_string(),
    })
}

/// The files `ids`, inside the session's `folder`, moved to its
/// [`ASIDE`] folder, never over a file there: what each came to. One the
/// song plays (`used`, as it is now: more may be than when it was looked
/// at) stays, and so does one in a folder linked from somewhere else.
#[must_use]
pub fn put_aside(folder: &Path, ids: &[String], used: &[String]) -> Vec<(String, Result<(), DiskError>)> {
    let playing = Playing::of(folder, used);
    ids.iter().map(|id| (id.clone(), aside(folder, id, &playing))).collect()
}

fn aside(folder: &Path, id: &str, playing: &Playing) -> Result<(), DiskError> {
    let failed = |why: std::io::Error| DiskError::Failed {
        id: id.to_owned(),
        why: why.to_string(),
    };
    let outside = || DiskError::Outside { id: id.to_owned() };
    if !within(id) {
        return Err(outside());
    }
    let from = folder.join(id);
    if !is_own(folder, &from.canonicalize().map_err(failed)?) {
        return Err(outside());
    }
    if playing.has(&from) {
        return Err(DiskError::Used { id: id.to_owned() });
    }
    let to = free_in(&folder.join(ASIDE), id);
    std::fs::create_dir_all(to.parent().unwrap_or(folder)).map_err(failed)?;
    std::fs::rename(&from, to).map_err(failed)
}

/// Where `id` goes in `place`: the same folders and the same name, by which
/// it's told from another of that name when it's looked for; a second one
/// in a folder of its own.
fn free_in(place: &Path, id: &str) -> PathBuf {
    std::iter::once(place.join(id))
        .chain((2_u32..).map(|n| place.join(n.to_string()).join(id)))
        .find(|path| !path.exists())
        .expect("a place is free among this many")
}
