//! A few text files, wherever they are: the reads and writes a store of
//! text files makes ([`Files`]), and files held in memory ([`MemoryFiles`],
//! a browser's copy of folders read from Drive). The disk is the store's
//! own (`setlist-files`'s `Disk`).

use std::collections::BTreeMap;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use std::sync::{PoisonError, RwLock};
use std::time::SystemTime;

/// The reads and writes the store makes. Paths are whole (the folders'
/// paths joined), as the disk has them.
pub trait Files: Send + Sync {
    /// What `folder` holds, files and folders, unsorted, hidden ones too.
    ///
    /// # Errors
    ///
    /// `folder` isn't there or can't be read.
    fn entries(&self, folder: &Path) -> Result<Vec<PathBuf>>;
    /// [`entries`](Self::entries), each with whether it's a folder where
    /// listing them says so: asking for each is slow in a folder of thousands.
    ///
    /// # Errors
    ///
    /// `folder` isn't there or can't be read.
    fn listed(&self, folder: &Path) -> Result<Vec<(PathBuf, Option<bool>)>> {
        Ok(self.entries(folder)?.into_iter().map(|path| (path, None)).collect())
    }
    /// When an entry of `folder` was last added, removed or renamed: the
    /// same time, the same entries. None where that isn't known, or it's so
    /// lately that the next change could carry the same time.
    fn changed(&self, _folder: &Path) -> Option<SystemTime> {
        None
    }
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

/// A store whose files are held in memory: what copies them from and to
/// somewhere else (Drive) reaches them by this, whatever the store.
pub trait InMemory {
    fn in_memory(&self) -> &MemoryFiles;
}

impl InMemory for MemoryFiles {
    fn in_memory(&self) -> &MemoryFiles {
        self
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
