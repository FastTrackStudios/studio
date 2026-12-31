//! A [`package`] on the disk: a folder, or that folder in one `.zip`.
//!
//! [`finish`] lists what's in a folder made ready, [`zipped`] makes it one
//! file, [`Package::at`] reads either back, [`Package::check`] says whether
//! it arrived whole and [`Package::bring_in`] copies its songs into a
//! library. Nothing in the list is trusted: a path that would leave the
//! folder is refused, and a file is only kept with the hash it was packed
//! with.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use package::{BroughtIn, Checked, FORMAT, MANIFEST, Manifest, PackageError, PackedFile, SETLISTS, stays_inside};

mod made_of;
#[cfg(test)]
mod tests;

pub use made_of::made_of;

const CHUNK: usize = 1 << 20;

fn disk(path: &Path) -> impl Fn(io::Error) -> PackageError + '_ {
    |why| PackageError::Disk {
        path: path.display().to_string(),
        why: why.to_string(),
    }
}

fn broken(path: &Path) -> impl Fn(zip::result::ZipError) -> PackageError + '_ {
    |why| PackageError::Disk {
        path: path.display().to_string(),
        why: why.to_string(),
    }
}

/// `from` read to its end into `to`: how many bytes, and their hash.
fn copied(from: &mut impl Read, to: &mut impl Write) -> io::Result<(u64, String)> {
    let mut hash = blake3::Hasher::new();
    let mut bytes = 0;
    let mut chunk = vec![0; CHUNK];
    loop {
        let read = match from.read(&mut chunk) {
            Ok(0) => return Ok((bytes, hash.finalize().to_hex().to_string())),
            Ok(read) => read,
            Err(why) if why.kind() == io::ErrorKind::Interrupted => continue,
            Err(why) => return Err(why),
        };
        hash.update(&chunk[..read]);
        to.write_all(&chunk[..read])?;
        bytes += read as u64;
    }
}

/// Every file under `folder`, from `root`, its parts apart by `/`.
fn files_in(root: &Path, folder: &Path, out: &mut Vec<String>) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if path.is_dir() {
            files_in(root, &path, out)?;
        } else if let Ok(inside) = path.strip_prefix(root) {
            let parts: Vec<_> = inside.components().map(|part| part.as_os_str().to_string_lossy()).collect();
            out.push(parts.join("/"));
        }
    }
    Ok(())
}

/// The list of everything in `root` written there, over what `manifest`
/// says of its songs.
///
/// # Errors
/// Two files whose names differ only by case, or the disk's.
pub fn finish(root: &Path, mut manifest: Manifest) -> Result<Manifest, PackageError> {
    let mut paths = Vec::new();
    files_in(root, root, &mut paths).map_err(disk(root))?;
    paths.retain(|path| path != MANIFEST);
    paths.sort();
    if let Some(same) = package::same_name(paths.iter().map(String::as_str)) {
        return Err(same);
    }
    manifest.format = FORMAT;
    manifest.files.clear();
    for path in paths {
        let at = root.join(&path);
        let read = File::open(&at).and_then(|mut file| copied(&mut file, &mut io::sink()));
        let (bytes, blake3) = read.map_err(disk(&at))?;
        manifest.files.push(PackedFile { path, bytes, blake3 });
    }
    let at = root.join(MANIFEST);
    let text = serde_json::to_string_pretty(&manifest).expect("a list is plain data");
    fs::write(&at, text).map_err(disk(&at))?;
    Ok(manifest)
}

/// The finished package in `root` as one new file `to`.
///
/// # Errors
/// `to` is there already, or the disk's.
pub fn zipped(root: &Path, to: &Path) -> Result<(), PackageError> {
    let mut paths = Vec::new();
    files_in(root, root, &mut paths).map_err(disk(root))?;
    // The list first: it's read without going through the rest.
    paths.sort_by_key(|path| (path != MANIFEST, path.clone()));
    let file = File::create_new(to).map_err(|why| match why.kind() {
        io::ErrorKind::AlreadyExists => PackageError::AlreadyThere {
            path: to.display().to_string(),
        },
        _ => disk(to)(why),
    })?;
    let write = || -> Result<(), PackageError> {
        let mut zip = zip::ZipWriter::new(io::BufWriter::new(file));
        let stored = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored)
            .large_file(true);
        for path in &paths {
            let at = root.join(path);
            zip.start_file(path.as_str(), stored).map_err(broken(to))?;
            let mut from = File::open(&at).map_err(disk(&at))?;
            io::copy(&mut from, &mut zip).map_err(disk(to))?;
        }
        let mut file = zip.finish().map_err(broken(to))?;
        file.flush().map_err(disk(to))
    };
    write().inspect_err(|_| {
        // Half a package is none; the error says what went wrong.
        let _ = fs::remove_file(to);
    })
}

enum Holds {
    Folder,
    Zip(Mutex<zip::ZipArchive<File>>),
}

/// One opened to be read.
pub struct Package {
    at: PathBuf,
    holds: Holds,
    pub manifest: Manifest,
}

impl Package {
    /// The package whose folder, list or `.zip` is `at`.
    ///
    /// # Errors
    /// It isn't one, or a later version made it.
    pub fn at(at: &Path) -> Result<Package, PackageError> {
        let not_one = || PackageError::NotAPackage {
            at: at.display().to_string(),
        };
        let (at, holds, text) = if at.is_dir() {
            (
                at.to_owned(),
                Holds::Folder,
                fs::read_to_string(at.join(MANIFEST)).map_err(|_| not_one())?,
            )
        } else if at.file_name().is_some_and(|name| name == MANIFEST) {
            let root = at.parent().unwrap_or(Path::new(""));
            (root.to_owned(), Holds::Folder, fs::read_to_string(at).map_err(|_| not_one())?)
        } else {
            let file = File::open(at).map_err(disk(at))?;
            let mut zip = zip::ZipArchive::new(file).map_err(|_| not_one())?;
            let mut text = String::new();
            let mut list = zip.by_name(MANIFEST).map_err(|_| not_one())?;
            list.read_to_string(&mut text).map_err(|_| not_one())?;
            drop(list);
            (at.to_owned(), Holds::Zip(Mutex::new(zip)), text)
        };
        let manifest: Manifest = serde_json::from_str(&text).map_err(|_| not_one())?;
        if manifest.format > FORMAT {
            return Err(PackageError::TooNew {
                at: at.display().to_string(),
            });
        }
        let songs = manifest.songs.iter().map(|song| &song.folder);
        let named = songs.chain(manifest.files.iter().map(|file| &file.path)).chain(&manifest.setlist);
        if named.into_iter().any(|path| !stays_inside(path)) {
            return Err(not_one());
        }
        Ok(Package { at, holds, manifest })
    }

    /// `path` of it copied to `to`; none when it isn't there.
    fn read(&self, path: &str, to: &mut impl Write) -> Option<io::Result<(u64, String)>> {
        match &self.holds {
            Holds::Folder => {
                let mut file = File::open(self.at.join(path)).ok()?;
                Some(copied(&mut file, to))
            }
            Holds::Zip(zip) => {
                let mut zip = zip.lock().expect("nothing panics while reading it");
                let mut file = zip.by_name(path).ok()?;
                Some(copied(&mut file, to))
            }
        }
    }

    /// Every file read, against its list. One that can't be read is changed.
    pub fn check(&self) -> Checked {
        self.manifest
            .check(|file| Some(self.read(&file.path, &mut io::sink())?.unwrap_or_default()))
    }

    /// `file` copied to `to`, a new file.
    fn take(&self, file: &PackedFile, to: &Path) -> Result<(), PackageError> {
        if let Some(folder) = to.parent() {
            fs::create_dir_all(folder).map_err(disk(folder))?;
        }
        let mut into = File::create_new(to).map_err(disk(to))?;
        let mut checked = Checked::default();
        match self.read(&file.path, &mut into) {
            None => checked.missing.push(file.path.clone()),
            Some(Err(why)) => return Err(disk(to)(why)),
            Some(Ok((bytes, hash))) if bytes == file.bytes && hash == file.blake3 => return Ok(()),
            Some(Ok(_)) => checked.changed.push(file.path.clone()),
        }
        Err(PackageError::NotWhole { checked })
    }

    /// Its songs copied into `songs` and its set into `setlists`, each
    /// whole or not at all. One whose folder is there already is left as it
    /// is, and so is the set, which stays out altogether without `setlists`.
    ///
    /// # Errors
    /// A file of it is gone or changed, or the disk's: what was copied
    /// before that stays.
    pub fn bring_in(&self, songs: &Path, setlists: Option<&Path>) -> Result<BroughtIn, PackageError> {
        let mut brought = BroughtIn {
            left_out: self.manifest.left_out().into_iter().cloned().collect(),
            ..BroughtIn::default()
        };
        let mut by_song: BTreeMap<&str, Vec<&PackedFile>> = BTreeMap::new();
        for song in &self.manifest.songs {
            let inside = format!("{}/", song.folder);
            let files = self.manifest.files.iter().filter(|file| file.path.starts_with(&inside));
            by_song.insert(&song.folder, files.collect());
        }
        for (folder, files) in by_song {
            let own = folder
                .strip_prefix(package::SONGS)
                .and_then(|own| own.strip_prefix('/'))
                .unwrap_or(folder);
            let to = songs.join(own);
            if to.exists() {
                brought.already.push(to.display().to_string());
                continue;
            }
            // Made whole beside its place, then put there.
            let making = songs.join(format!(".{}.coming", own.replace('/', "-")));
            if making.exists() {
                fs::remove_dir_all(&making).map_err(disk(&making))?;
            }
            let made = files
                .iter()
                .try_for_each(|file| self.take(file, &making.join(&file.path[folder.len() + 1..])))
                .and_then(|()| {
                    if let Some(above) = to.parent() {
                        fs::create_dir_all(above).map_err(disk(above))?;
                    }
                    fs::rename(&making, &to).map_err(disk(&to))
                });
            if let Err(why) = made {
                // What it came to is no song; the error says why.
                let _ = fs::remove_dir_all(&making);
                return Err(why);
            }
            brought.songs.push(to.display().to_string());
        }
        let set = self.manifest.setlist.as_ref();
        if let Some(file) = set.and_then(|set| self.manifest.files.iter().find(|file| file.path == *set)) {
            let own = file
                .path
                .strip_prefix(SETLISTS)
                .and_then(|own| own.strip_prefix('/'))
                .unwrap_or(&file.path);
            match setlists.map(|setlists| setlists.join(own)) {
                Some(to) if !to.exists() => {
                    self.take(file, &to).inspect_err(|_| {
                        // Half of it reads as a set with songs gone.
                        let _ = fs::remove_file(&to);
                    })?;
                    brought.setlist = Some(to.display().to_string());
                }
                Some(there) => brought.already.push(there.display().to_string()),
                None => brought.already.push(own.to_owned()),
            }
        }
        Ok(brought)
    }
}
