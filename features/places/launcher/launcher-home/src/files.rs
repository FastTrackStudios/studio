//! Where Home reads a library's files from: a disk ([`Disk`], the desktop
//! and the phone's Documents) or a library held in memory (the web's,
//! fetched from Drive). Home reads only through this, so every platform
//! lists and reads the same way.

use std::path::{Path, PathBuf};

/// A library's files, read.
pub trait SongFiles {
    /// What `folder` holds, files and folders, unsorted; none when it isn't
    /// there.
    fn entries(&self, folder: &Path) -> Vec<PathBuf>;
    fn is_file(&self, path: &Path) -> bool;
    fn is_dir(&self, path: &Path) -> bool;
    /// Recursive browsing must not follow links outside the library or back into it.
    fn descend(&self, _path: &Path) -> bool {
        true
    }
    fn exists(&self, path: &Path) -> bool {
        self.is_file(path) || self.is_dir(path)
    }
    /// `path`'s text.
    ///
    /// # Errors
    ///
    /// It isn't there, isn't text, or isn't here yet (the words).
    fn read(&self, path: &Path) -> Result<String, String>;
    /// `path`'s bytes, at most `most` of them (art): none when it's larger,
    /// not there, or this library holds text only.
    fn read_bytes(&self, path: &Path, most: u64) -> Option<Vec<u8>> {
        let _ = (path, most);
        None
    }
    /// When `path` was last saved, ms since 1970, and its size: what a read
    /// is kept by. None when that isn't known (read it each time).
    fn version(&self, path: &Path) -> Option<(i64, u64)> {
        let _ = path;
        None
    }
}

/// The files on this machine's disk.
#[derive(Debug, Clone, Copy, Default)]
pub struct Disk;

impl SongFiles for Disk {
    fn entries(&self, folder: &Path) -> Vec<PathBuf> {
        std::fs::read_dir(folder)
            .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
            .unwrap_or_default()
    }

    fn descend(&self, path: &Path) -> bool {
        !path.is_symlink()
    }
    fn is_file(&self, path: &Path) -> bool {
        path.is_file()
    }

    fn is_dir(&self, path: &Path) -> bool {
        path.is_dir()
    }

    fn read(&self, path: &Path) -> Result<String, String> {
        std::fs::read_to_string(path).map_err(|why| format!("{}: {why}", path.display()))
    }

    fn read_bytes(&self, path: &Path, most: u64) -> Option<Vec<u8>> {
        if std::fs::metadata(path).ok()?.len() > most {
            return None;
        }
        std::fs::read(path).ok()
    }

    fn version(&self, path: &Path) -> Option<(i64, u64)> {
        let meta = std::fs::metadata(path).ok()?;
        let at = meta
            .modified()
            .ok()
            .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |since| i64::try_from(since.as_millis()).unwrap_or(i64::MAX));
        Some((at, meta.len()))
    }
}
