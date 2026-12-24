//! Charts written back to their files: one write at a time, and never an
//! older chart over a newer.
//!
//! Each save takes a [`Ticket`] on the window's thread, in the order the
//! edits were made, and is written on a thread of its own, in whatever order
//! those run. A chart's own revision can't say which is newer: it starts at
//! 0 again each time the chart is opened.
//!
//! A chart is written beside its file and put in its place whole, so one
//! that can't be written (a full disk, the app closing) leaves the last one
//! as it was; and the app waits for those under way before it ends
//! ([`Saver::finish`]).

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Duration;

/// A save's place among all the saves asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Ticket(u64);

/// The files written, and the newest ticket each was written with.
#[derive(Debug, Default)]
pub struct Saver {
    next: AtomicU64,
    written: Mutex<BTreeMap<PathBuf, Ticket>>,
    under_way: Mutex<usize>,
    ended: Condvar,
}

/// A save under way, until it's dropped.
#[derive(Debug)]
pub struct UnderWay<'a>(&'a Saver);

impl Drop for UnderWay<'_> {
    fn drop(&mut self) {
        *self.0.under_way.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
        self.0.ended.notify_all();
    }
}

impl Saver {
    /// None written yet.
    pub const fn new() -> Saver {
        Saver {
            next: AtomicU64::new(0),
            written: Mutex::new(BTreeMap::new()),
            under_way: Mutex::new(0),
            ended: Condvar::new(),
        }
    }

    /// A save begun, on whichever thread: [`Self::finish`] waits for it.
    pub fn begin(&self) -> UnderWay<'_> {
        *self.under_way.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        UnderWay(self)
    }

    /// Every save under way ended, or `longest` gone by. Answers whether
    /// they had ended.
    pub fn finish(&self, longest: Duration) -> bool {
        let under_way = self.under_way.lock().unwrap_or_else(PoisonError::into_inner);
        let (left, _) = self
            .ended
            .wait_timeout_while(under_way, longest, |left| *left > 0)
            .unwrap_or_else(PoisonError::into_inner);
        *left == 0
    }

    /// The next save's place: taken as the edit is made.
    pub fn ticket(&self) -> Ticket {
        Ticket(self.next.fetch_add(1, Ordering::Relaxed))
    }

    /// Write `text` to `path`, unless a later ticket's was written there
    /// already. Answers whether it was written.
    ///
    /// # Errors
    /// The file can't be written.
    pub fn write(&self, ticket: Ticket, path: &Path, text: impl FnOnce() -> String) -> std::io::Result<bool> {
        let mut written = self.written.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if written.get(path).is_some_and(|last| *last > ticket) {
            return Ok(false);
        }
        replace(path, &text())?;
        written.insert(path.to_path_buf(), ticket);
        Ok(true)
    }
}

/// `path`'s text made `text`, whole or not at all: written beside it, then
/// put in its place. A link's file is the one written.
fn replace(path: &Path, text: &str) -> std::io::Result<()> {
    let file = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    // A new chart: nothing to lose, and it's made as any file is.
    let Ok(kept) = std::fs::metadata(&file).map(|about| about.permissions()) else {
        return std::fs::write(&file, text);
    };
    if kept.readonly() {
        return Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "the file is read-only"));
    }
    let folder = file
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut beside = match tempfile::NamedTempFile::new_in(folder) {
        Ok(beside) => beside,
        // A folder nothing can be added to: the file itself still can be.
        Err(why) if why.kind() == std::io::ErrorKind::PermissionDenied => return std::fs::write(&file, text),
        Err(why) => return Err(why),
    };
    beside.write_all(text.as_bytes())?;
    beside.as_file().sync_all()?;
    beside.as_file().set_permissions(kept)?;
    beside.persist(&file)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::Saver;
    use std::time::Duration;

    #[test]
    fn an_older_save_never_lands_over_a_newer() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("a.kf");
        let saver = Saver::new();
        let (first, second) = (saver.ticket(), saver.ticket());
        assert!(saver.write(second, &path, || "second".to_owned()).expect("written"));
        assert!(!saver.write(first, &path, || "first".to_owned()).expect("nothing to write"));
        assert_eq!(std::fs::read_to_string(&path).expect("read"), "second");
    }

    #[test]
    fn charts_saved_in_turn_each_keep_their_own_newest() {
        let folder = tempfile::tempdir().expect("a folder");
        let (a, b) = (folder.path().join("a.kf"), folder.path().join("b.kf"));
        let saver = Saver::new();
        let (old_a, new_a, only_b) = (saver.ticket(), saver.ticket(), saver.ticket());
        assert!(saver.write(new_a, &a, || "new".to_owned()).expect("written"));
        assert!(saver.write(only_b, &b, || "b".to_owned()).expect("written"));
        assert!(!saver.write(old_a, &a, || "old".to_owned()).expect("nothing to write"));
        assert_eq!(std::fs::read_to_string(&a).expect("read"), "new");
    }

    #[test]
    fn a_chart_opened_again_saves_its_first_edit() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("a.kf");
        let saver = Saver::new();
        for text in ["one", "two", "opened again"] {
            assert!(saver.write(saver.ticket(), &path, || text.to_owned()).expect("written"));
        }
        assert_eq!(std::fs::read_to_string(&path).expect("read"), "opened again");
    }

    #[test]
    fn a_chart_that_can_t_be_written_is_as_it_was_and_said() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("a.kf");
        std::fs::write(&path, "kept").expect("written");
        let mut about = std::fs::metadata(&path).expect("there").permissions();
        about.set_readonly(true);
        std::fs::set_permissions(&path, about).expect("set");
        let saver = Saver::new();
        assert!(saver.write(saver.ticket(), &path, || "new".to_owned()).is_err());
        assert_eq!(std::fs::read_to_string(&path).expect("read"), "kept");
        assert_eq!(
            std::fs::read_dir(folder.path()).expect("listed").count(),
            1,
            "nothing left beside it"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_chart_stays_a_link_and_keeps_its_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().expect("a folder");
        let (file, link) = (folder.path().join("a.kf"), folder.path().join("link.kf"));
        std::fs::write(&file, "old").expect("written");
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o664)).expect("set");
        std::os::unix::fs::symlink(&file, &link).expect("linked");
        let saver = Saver::new();
        assert!(saver.write(saver.ticket(), &link, || "new".to_owned()).expect("written"));
        assert!(std::fs::symlink_metadata(&link).expect("there").is_symlink());
        assert_eq!(std::fs::read_to_string(&file).expect("read"), "new");
        assert_eq!(std::fs::metadata(&file).expect("there").permissions().mode() & 0o777, 0o664);
    }

    #[cfg(unix)]
    #[test]
    fn a_new_chart_and_one_in_a_locked_folder_are_written() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().expect("a folder");
        let (path, plain) = (folder.path().join("a.kf"), folder.path().join("plain"));
        std::fs::write(&plain, "").expect("written");
        let mode = |path: &std::path::Path| std::fs::metadata(path).expect("there").permissions().mode();
        let saver = Saver::new();
        assert!(saver.write(saver.ticket(), &path, || "new".to_owned()).expect("written"));
        assert_eq!(mode(&path), mode(&plain), "open to whoever any new file is");
        std::fs::set_permissions(folder.path(), std::fs::Permissions::from_mode(0o555)).expect("locked");
        let wrote = saver.write(saver.ticket(), &path, || "again".to_owned());
        std::fs::set_permissions(folder.path(), std::fs::Permissions::from_mode(0o755)).expect("unlocked");
        assert!(wrote.expect("written"));
        assert_eq!(std::fs::read_to_string(&path).expect("read"), "again");
    }

    #[test]
    fn the_app_waits_for_the_saves_under_way() {
        static SAVER: Saver = Saver::new();
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("a.kf");
        let (ticket, begun, to) = (SAVER.ticket(), SAVER.begin(), path.clone());
        let (go, wait) = std::sync::mpsc::channel::<()>();
        std::thread::spawn(move || {
            let _begun = begun;
            wait.recv().expect("told to go");
            SAVER.write(ticket, &to, || "last edit".to_owned()).expect("written");
        });
        assert!(!SAVER.finish(Duration::from_millis(1)), "one is under way");
        go.send(()).expect("told");
        assert!(SAVER.finish(Duration::from_secs(20)));
        assert_eq!(std::fs::read_to_string(&path).expect("read"), "last edit");
    }
}
