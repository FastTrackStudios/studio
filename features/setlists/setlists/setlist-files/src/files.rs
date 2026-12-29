//! Where the store's files are: the disk ([`Disk`], what Studio runs on a
//! computer), or files held in memory (`text-files`'s `MemoryFiles`: a
//! browser's copy of the folders, read from Drive). The store's rules are
//! the same over both; only these few reads and writes differ.

use std::fs::File;
use std::io::{Error, ErrorKind, Result, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use text_files::Files;

/// The coarsest a disk keeps a folder's time (a memory stick's 2 s), and some.
const SETTLED: Duration = Duration::from_secs(3);

/// The disk.
#[derive(Debug, Clone, Copy, Default)]
pub struct Disk;

impl Files for Disk {
    fn entries(&self, folder: &Path) -> Result<Vec<PathBuf>> {
        std::fs::read_dir(folder)?.map(|entry| entry.map(|entry| entry.path())).collect()
    }

    fn listed(&self, folder: &Path) -> Result<Vec<(PathBuf, Option<bool>)>> {
        std::fs::read_dir(folder)?
            .map(|entry| {
                let entry = entry?;
                // A link is what it leads to, which can come and go.
                let kind = entry.file_type().ok().filter(|kind| !kind.is_symlink());
                Ok((entry.path(), kind.map(|kind| kind.is_dir())))
            })
            .collect()
    }

    fn changed(&self, folder: &Path) -> Option<SystemTime> {
        let changed = std::fs::metadata(folder).ok()?.modified().ok()?;
        changed.elapsed().is_ok_and(|past| past > SETTLED).then_some(changed)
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
            connected_drives::make_for_files(folder).map_err(Error::other)?;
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

#[cfg(test)]
mod tests {
    use super::*;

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
    fn nothing_is_made_where_the_setlists_drive_goes() {
        let gone = Path::new("/mnt/A drive that never was/Setlists");
        let why = Disk.write(&gone.join("Tour.setlist"), "a tour").unwrap_err();
        assert_eq!(
            why.to_string(),
            "The drive “A drive that never was” isn’t connected: /mnt/A drive that never was/Setlists"
        );
        assert!(!gone.exists());
        let root = tempfile::tempdir().unwrap();
        Disk.write(&root.path().join("Setlists/Tour.setlist"), "a tour").unwrap();
    }
}
