//! Where the store's files are: the disk ([`Disk`], what Studio runs on a
//! computer), or files held in memory ([`MemoryFiles`]: a browser's copy of
//! the folders, read from Drive). The store's rules are the same over both;
//! only these few reads and writes differ.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Error, ErrorKind, Result, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{PoisonError, RwLock};

/// The reads and writes the store makes. Paths are whole (the folders'
/// paths joined), as the disk has them.
pub trait Files: Send + Sync {
    /// What `folder` holds, files and folders, unsorted, hidden ones too.
    ///
    /// # Errors
    ///
    /// `folder` isn't there or can't be read.
    fn entries(&self, folder: &Path) -> Result<Vec<PathBuf>>;
    fn is_file(&self, path: &Path) -> bool;
    fn is_dir(&self, path: &Path) -> bool;
    fn exists(&self, path: &Path) -> bool {
        self.is_file(path) || self.is_dir(path)
    }
    /// # Errors
    ///
    /// It isn't there, isn't text, or its text isn't here.
    fn read(&self, path: &Path) -> Result<String>;
    /// `text` written to `path` whole or not at all, its folders made.
    ///
    /// # Errors
    ///
    /// It couldn't be written.
    fn write(&self, path: &Path, text: &str) -> Result<()>;
    /// # Errors
    ///
    /// It couldn't be removed (one that isn't there is
    /// [`ErrorKind::NotFound`]).
    fn remove(&self, path: &Path) -> Result<()>;
    /// # Errors
    ///
    /// It couldn't be moved.
    fn rename(&self, from: &Path, to: &Path) -> Result<()>;
    /// # Errors
    ///
    /// It couldn't be copied.
    fn copy(&self, from: &Path, to: &Path) -> Result<()>;
    /// `folder` removed if it's empty; else left.
    fn remove_empty_folder(&self, folder: &Path);
}

/// The disk.
#[derive(Debug, Clone, Copy, Default)]
pub struct Disk;

impl Files for Disk {
    fn entries(&self, folder: &Path) -> Result<Vec<PathBuf>> {
        std::fs::read_dir(folder)?.map(|entry| entry.map(|entry| entry.path())).collect()
    }

    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn is_dir(&self, path: &Path) -> bool {
        path.is_dir()
    }

    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn read(&self, path: &Path) -> Result<String> {
        std::fs::read_to_string(path)
    }

    fn write(&self, path: &Path, text: &str) -> Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        // A file beside it, then renamed over it.
        let (writing, mut file) = staging(path)?;
        let written = file.write_all(text.as_bytes()).and_then(|()| {
            drop(file);
            std::fs::rename(&writing, path)
        });
        if written.is_err() {
            // What failed is what's said, not that this couldn't be tidied.
            let _ = std::fs::remove_file(&writing);
        }
        written
    }

    fn remove(&self, path: &Path) -> Result<()> {
        std::fs::remove_file(path)
    }

    fn rename(&self, from: &Path, to: &Path) -> Result<()> {
        std::fs::rename(from, to)
    }

    fn copy(&self, from: &Path, to: &Path) -> Result<()> {
        std::fs::copy(from, to).map(|_| ())
    }

    fn remove_empty_folder(&self, folder: &Path) {
        // Not empty (something else was put there): kept.
        let _ = std::fs::remove_dir(folder);
    }
}

/// A new file beside `path`, this write's alone: `<file>.writing`, numbered
/// past any there (another store's, writing the same folder: the people's).
fn staging(path: &Path) -> Result<(PathBuf, File)> {
    let mut n = 1;
    loop {
        let mut name = path.as_os_str().to_owned();
        name.push(if n == 1 { ".writing".into() } else { format!(".{n}.writing") });
        match File::create_new(&name) {
            Err(why) if why.kind() == ErrorKind::AlreadyExists => n += 1,
            made => return Ok((name.into(), made?)),
        }
    }
}

/// Files held in memory: each file's text, or `None` for one that's there
/// but whose text hasn't been fetched (a song's session, listed so the store
/// sees the song is here, read when it's opened). A folder is there when a
/// file is under it.
#[derive(Debug, Default)]
pub struct MemoryFiles {
    files: RwLock<BTreeMap<PathBuf, Option<String>>>,
}

impl MemoryFiles {
    /// These files, with their texts where known.
    pub fn new(files: impl IntoIterator<Item = (PathBuf, Option<String>)>) -> MemoryFiles {
        MemoryFiles {
            files: RwLock::new(files.into_iter().collect()),
        }
    }

    /// `path`'s text, now known (a file fetched); the file added if it
    /// wasn't listed.
    pub fn fill(&self, path: &Path, text: String) {
        self.files
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(path.to_path_buf(), Some(text));
    }

    /// Every file, and whether its text is here.
    pub fn listed(&self) -> Vec<(PathBuf, bool)> {
        self.files
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|(path, text)| (path.clone(), text.is_some()))
            .collect()
    }

    fn with<T>(&self, read: impl FnOnce(&BTreeMap<PathBuf, Option<String>>) -> T) -> T {
        read(&self.files.read().unwrap_or_else(PoisonError::into_inner))
    }

    fn change<T>(&self, change: impl FnOnce(&mut BTreeMap<PathBuf, Option<String>>) -> T) -> T {
        change(&mut self.files.write().unwrap_or_else(PoisonError::into_inner))
    }
}

fn not_found(path: &Path) -> Error {
    Error::new(ErrorKind::NotFound, format!("{} isn't there", path.display()))
}

impl Files for MemoryFiles {
    fn entries(&self, folder: &Path) -> Result<Vec<PathBuf>> {
        self.with(|files| {
            let mut out: Vec<PathBuf> = files
                .keys()
                .filter_map(|path| {
                    let inside = path.strip_prefix(folder).ok()?;
                    let first = inside.components().next()?;
                    Some(folder.join(first))
                })
                .collect();
            out.dedup();
            if out.is_empty() && !files.contains_key(folder) {
                return Err(not_found(folder));
            }
            Ok(out)
        })
    }

    fn is_file(&self, path: &Path) -> bool {
        self.with(|files| files.contains_key(path))
    }

    fn is_dir(&self, path: &Path) -> bool {
        self.with(|files| files.keys().any(|file| file != path && file.starts_with(path)))
    }

    fn read(&self, path: &Path) -> Result<String> {
        self.with(|files| match files.get(path) {
            Some(Some(text)) => Ok(text.clone()),
            Some(None) => Err(Error::new(ErrorKind::Unsupported, format!("{} isn't fetched yet", path.display()))),
            None => Err(not_found(path)),
        })
    }

    fn write(&self, path: &Path, text: &str) -> Result<()> {
        self.change(|files| files.insert(path.to_path_buf(), Some(text.to_owned())));
        Ok(())
    }

    fn remove(&self, path: &Path) -> Result<()> {
        self.change(|files| files.remove(path)).map(|_| ()).ok_or_else(|| not_found(path))
    }

    fn rename(&self, from: &Path, to: &Path) -> Result<()> {
        self.change(|files| {
            let text = files.remove(from).ok_or_else(|| not_found(from))?;
            files.insert(to.to_path_buf(), text);
            Ok(())
        })
    }

    fn copy(&self, from: &Path, to: &Path) -> Result<()> {
        self.change(|files| {
            let text = files.get(from).cloned().ok_or_else(|| not_found(from))?;
            files.insert(to.to_path_buf(), text);
            Ok(())
        })
    }

    fn remove_empty_folder(&self, _folder: &Path) {
        // A folder is only its files: an empty one is already gone.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files() -> MemoryFiles {
        MemoryFiles::new([
            (PathBuf::from("/s/Songs/A/A.song"), Some("song".to_owned())),
            (PathBuf::from("/s/Songs/A/A.session"), None),
            (PathBuf::from("/s/Setlists/x.setlist"), Some("set".to_owned())),
        ])
    }

    #[test]
    fn a_folder_lists_what_is_directly_under_it() {
        let files = files();
        assert_eq!(
            files.entries(Path::new("/s")).unwrap(),
            [PathBuf::from("/s/Setlists"), PathBuf::from("/s/Songs")]
        );
        assert_eq!(files.entries(Path::new("/s/Songs/A")).unwrap().len(), 2);
        assert!(files.entries(Path::new("/nowhere")).is_err());
        assert!(files.is_dir(Path::new("/s/Songs")) && !files.is_file(Path::new("/s/Songs")));
        assert!(files.is_file(Path::new("/s/Songs/A/A.session")));
    }

    #[test]
    fn a_file_another_is_writing_is_never_written_over() {
        let folder = tempfile::tempdir().unwrap();
        let (path, theirs) = (folder.path().join("amy.person"), folder.path().join("amy.person.writing"));
        std::fs::write(&theirs, "half of ano").unwrap();
        Disk.write(&path, "ours").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "ours");
        assert_eq!(std::fs::read_to_string(&theirs).unwrap(), "half of ano");
        assert_eq!(Disk.entries(folder.path()).unwrap().len(), 2, "nothing of ours is left beside it");
    }

    #[test]
    fn a_file_not_fetched_is_there_but_says_so_when_read() {
        let files = files();
        assert_eq!(
            files.read(Path::new("/s/Songs/A/A.session")).unwrap_err().kind(),
            ErrorKind::Unsupported
        );
        files.fill(Path::new("/s/Songs/A/A.session"), "session".to_owned());
        assert_eq!(files.read(Path::new("/s/Songs/A/A.session")).unwrap(), "session");
    }

    #[test]
    fn writes_moves_and_removals_change_what_is_there() {
        let files = files();
        files.write(Path::new("/s/Setlists/y.setlist"), "new").unwrap();
        files
            .rename(Path::new("/s/Setlists/y.setlist"), Path::new("/s/Setlists/z.setlist"))
            .unwrap();
        assert_eq!(files.read(Path::new("/s/Setlists/z.setlist")).unwrap(), "new");
        files.remove(Path::new("/s/Setlists/z.setlist")).unwrap();
        assert_eq!(
            files.remove(Path::new("/s/Setlists/z.setlist")).unwrap_err().kind(),
            ErrorKind::NotFound
        );
    }
}
