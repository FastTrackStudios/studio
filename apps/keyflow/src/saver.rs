//! Charts written back to their files: one write at a time, and never an
//! older chart over a newer.
//!
//! Each save takes a [`Ticket`] on the window's thread, in the order the
//! edits were made, and is written on a thread of its own, in whatever order
//! those run. A chart's own revision can't say which is newer: it starts at
//! 0 again each time the chart is opened.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

/// A save's place among all the saves asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Ticket(u64);

/// The files written, and the newest ticket each was written with.
#[derive(Debug, Default)]
pub struct Saver {
    next: AtomicU64,
    written: Mutex<BTreeMap<PathBuf, Ticket>>,
}

impl Saver {
    /// None written yet.
    pub const fn new() -> Saver {
        Saver {
            next: AtomicU64::new(0),
            written: Mutex::new(BTreeMap::new()),
        }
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
        std::fs::write(path, text())?;
        written.insert(path.to_path_buf(), ticket);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::Saver;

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
}
