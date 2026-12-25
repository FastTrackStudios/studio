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
//!
//! A file changed by something else since it was read or written here (Session
//! saving the song, a sync) isn't written over: a song's changes from here are
//! made on the song that is there ([`together`]), and what can't be put together
//! for certain is kept in a copy beside it.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Duration;

use session_text::together;

/// A save's place among all the saves asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Ticket(u64);

/// The last text written to a file.
#[derive(Debug)]
struct Written {
    ticket: Ticket,
    /// The chart's text here, and what was written for it (with someone
    /// else's changes in it).
    here: String,
    file: String,
}

/// The files written, and what was written to each last.
#[derive(Debug, Default)]
pub struct Saver {
    next: AtomicU64,
    written: Mutex<BTreeMap<PathBuf, Written>>,
    /// Those whose last save didn't get through.
    failed: Mutex<BTreeSet<PathBuf>>,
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
            failed: Mutex::new(BTreeSet::new()),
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

    /// `path` read to be opened here: `here` is the chart's text in `file`,
    /// the file's. A save still under way says better what's in it.
    pub fn opened(&self, path: &Path, here: String, file: String) {
        let saving = *self.under_way.lock().unwrap_or_else(PoisonError::into_inner) > 0;
        let mut written = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        let ticket = written.get(path).map_or(Ticket(0), |last| last.ticket);
        if ticket == Ticket(0) || !saving {
            written.insert(path.to_path_buf(), Written { ticket, here, file });
            self.failed.lock().unwrap_or_else(PoisonError::into_inner).remove(path);
        }
    }

    /// The next save's place: taken as the edit is made.
    pub fn ticket(&self) -> Ticket {
        Ticket(self.next.fetch_add(1, Ordering::Relaxed))
    }

    /// Whether the last change to `path` was asked to be saved and couldn't be.
    pub fn has_failed(&self, path: &Path) -> bool {
        self.failed.lock().unwrap_or_else(PoisonError::into_inner).contains(path)
    }

    /// Write `text` to `path`, unless a later ticket's was written there
    /// already. Answers whether it was written. `read` is the text the chart
    /// was first opened from.
    ///
    /// # Errors
    /// The file can't be written.
    pub fn write(
        &self,
        ticket: Ticket,
        path: &Path,
        read: impl FnOnce() -> Option<String>,
        text: impl FnOnce() -> String,
    ) -> std::io::Result<bool> {
        let mut written = self.written.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if written.get(path).is_some_and(|last| last.ticket > ticket) {
            return Ok(false);
        }
        // Until it's through; the lock is held meanwhile.
        self.failed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(path.to_path_buf());
        let here = text();
        let there = match std::fs::read(path) {
            Ok(there) => Some(there),
            Err(why) if why.kind() == std::io::ErrorKind::NotFound => None,
            Err(why) => return Err(why),
        };
        let last = written.get(path);
        let song = path.extension().is_some_and(|ext| ext == "session");
        // As it was left here, a song's file still has the name of its light
        // show and others' changes this page doesn't.
        let mut beside = None;
        let file = match there {
            Some(there) if song || last.is_none_or(|last| last.file.as_bytes() != there) => {
                let base = last.map(|last| last.here.clone()).or_else(read);
                let (file, certain) = match std::str::from_utf8(&there) {
                    Ok(there) if song => together::texts(base.as_deref(), &here, there),
                    Ok(there) => (here.clone(), base.as_deref() == Some(there) || here == there),
                    Err(_) => (here.clone(), false),
                };
                if !certain {
                    beside = keep_beside(path, &there)?;
                }
                file
            }
            _ => here.clone(),
        };
        // Not written: the file is still what the copy is of.
        replace(path, &file).inspect_err(|_| _ = beside.map(std::fs::remove_file))?;
        written.insert(path.to_path_buf(), Written { ticket, here, file });
        self.failed.lock().unwrap_or_else(PoisonError::into_inner).remove(path);
        Ok(true)
    }
}

/// What was in `path`'s file, in a copy beside it with a name of its own.
fn keep_beside(path: &Path, there: &[u8]) -> std::io::Result<Option<PathBuf>> {
    // Not a chart by its ending: a folder's song is looked for by it.
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    for number in 1.. {
        let copy = path.with_file_name(format!("{name}.changed-elsewhere-{number}"));
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&copy) {
            Ok(mut file) => {
                tracing::warn!(keyflow.path = %path.display(), keyflow.copy = %copy.display(), "keyflow: changed by something else; that version is kept beside it");
                file.write_all(there)
                    .and_then(|()| file.sync_all())
                    .inspect_err(|_| _ = std::fs::remove_file(&copy))?;
                return Ok(Some(copy));
            }
            Err(why) if why.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(why) => return Err(why),
        }
    }
    Ok(None)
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
        assert!(saver.write(second, &path, || None, || "second".to_owned()).expect("written"));
        assert!(!saver.write(first, &path, || None, || "first".to_owned()).expect("nothing to write"));
        assert_eq!(std::fs::read_to_string(&path).expect("read"), "second");
    }

    #[test]
    fn charts_saved_in_turn_each_keep_their_own_newest() {
        let folder = tempfile::tempdir().expect("a folder");
        let (a, b) = (folder.path().join("a.kf"), folder.path().join("b.kf"));
        let saver = Saver::new();
        let (old_a, new_a, only_b) = (saver.ticket(), saver.ticket(), saver.ticket());
        assert!(saver.write(new_a, &a, || None, || "new".to_owned()).expect("written"));
        assert!(saver.write(only_b, &b, || None, || "b".to_owned()).expect("written"));
        assert!(!saver.write(old_a, &a, || None, || "old".to_owned()).expect("nothing to write"));
        assert_eq!(std::fs::read_to_string(&a).expect("read"), "new");
    }

    #[test]
    fn a_chart_opened_again_saves_its_first_edit() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("a.kf");
        let saver = Saver::new();
        for text in ["one", "two", "opened again"] {
            assert!(saver.write(saver.ticket(), &path, || None, || text.to_owned()).expect("written"));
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
        assert!(saver.write(saver.ticket(), &path, || None, || "new".to_owned()).is_err());
        assert!(saver.has_failed(&path));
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
        assert!(saver.write(saver.ticket(), &link, || None, || "new".to_owned()).expect("written"));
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
        assert!(saver.write(saver.ticket(), &path, || None, || "new".to_owned()).expect("written"));
        assert_eq!(mode(&path), mode(&plain), "open to whoever any new file is");
        std::fs::set_permissions(folder.path(), std::fs::Permissions::from_mode(0o555)).expect("locked");
        let wrote = saver.write(saver.ticket(), &path, || None, || "again".to_owned());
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
            SAVER.write(ticket, &to, || None, || "last edit".to_owned()).expect("written");
        });
        assert!(!SAVER.finish(Duration::from_millis(1)), "one is under way");
        go.send(()).expect("told");
        assert!(SAVER.finish(Duration::from_secs(20)));
        assert_eq!(std::fs::read_to_string(&path).expect("read"), "last edit");
    }

    fn song(actions: &[project::ProjectAction]) -> project::ProjectState {
        project::ProjectState::default().apply_all(actions).expect("a song")
    }

    fn track(id: u64, name: &str) -> project::ProjectAction {
        track::TrackAction::AddTrack {
            track: track::Track::new(track::TrackId(id), name),
        }
        .into()
    }

    fn chart(text: &str) -> project::ProjectAction {
        project::ProjectAction::SongChart(song_chart::SongChartAction::SetChart { text: text.into() })
    }

    /// Opened here, then saved by Session with a track more: the chart edited
    /// here is saved into that song, twice.
    #[test]
    fn a_song_session_saved_since_keeps_what_it_saved() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("a.session");
        let text = |song: &project::ProjectState| session_text::to_text(song);
        let read = song(&[track(1, "Bass"), chart("one")]);
        std::fs::write(&path, text(&song(&[track(1, "Bass"), chart("one"), track(2, "Keys")]))).expect("written");
        let saver = Saver::new();
        for chart_here in ["two", "three"] {
            let here = song(&[track(1, "Bass"), chart(chart_here)]);
            assert!(
                saver
                    .write(saver.ticket(), &path, || Some(text(&read)), || text(&here))
                    .expect("written")
            );
            let saved = session_text::from_text(&std::fs::read_to_string(&path).expect("read")).expect("a song");
            assert_eq!(saved, song(&[track(1, "Bass"), chart(chart_here), track(2, "Keys")]));
        }
        assert_eq!(
            std::fs::read_dir(folder.path()).expect("listed").count(),
            1,
            "nothing to keep apart"
        );
    }

    /// Read again to be opened again: what it was the last time doesn't count.
    #[test]
    fn a_song_opened_again_is_edited_from_what_it_is_then() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("a.session");
        let text = |chart_text: &str| session_text::to_text(&song(&[chart(chart_text)]));
        let saver = Saver::new();
        for (there, here) in [("one", "two"), ("three", "two")] {
            std::fs::write(&path, text(there)).expect("written");
            saver.opened(&path, text(there), text(there));
            assert!(saver.write(saver.ticket(), &path, || None, || text(here)).expect("written"));
            assert_eq!(std::fs::read_to_string(&path).expect("read"), text(here));
        }
        assert_eq!(std::fs::read_dir(folder.path()).expect("listed").count(), 1);
    }

    #[test]
    fn a_chart_changed_in_both_places_is_kept_beside_it() {
        let folder = tempfile::tempdir().expect("a folder");
        let text = |chart_text: &str| session_text::to_text(&song(&[chart(chart_text)]));
        for (name, read, there, here) in [
            ("a.kf", "one".to_owned(), "theirs".to_owned(), "mine".to_owned()),
            ("b.session", text("one"), text("theirs"), text("mine")),
            ("c.session", text("one"), "half a so".to_owned(), text("mine")),
        ] {
            let path = folder.path().join(name);
            std::fs::write(&path, &there).expect("written");
            let saver = Saver::new();
            assert!(saver.write(saver.ticket(), &path, || Some(read), || here.clone()).expect("written"));
            assert_eq!(std::fs::read_to_string(&path).expect("read"), here);
            let copy = path.with_file_name(format!("{name}.changed-elsewhere-1"));
            assert_eq!(std::fs::read_to_string(copy).expect("kept"), there);
        }
    }

    /// A song playing a light show of its own file: the song stays its, and
    /// the lighting read with it isn't written into the song.
    #[test]
    fn a_song_with_a_light_show_goes_on_naming_it() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("a.session");
        let named = |song: &project::ProjectState| session_text::light_show::choosing(&session_text::to_text(song), "Club");
        let read = song(&[track(1, "Bass"), chart("one")]);
        let here = song(&[track(1, "Bass"), chart("two")]);
        std::fs::write(&path, named(&read)).expect("written");
        let saver = Saver::new();
        let base = session_text::to_text(&read);
        assert!(
            saver
                .write(saver.ticket(), &path, || Some(base), || session_text::to_text(&here))
                .expect("written")
        );
        assert_eq!(std::fs::read_to_string(&path).expect("read"), named(&here));
    }
}
