//! A song's folder gone from under it, as when its drive is pulled, and back.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    task::Poll,
};

use project::{Project as _, ProjectAction, ProjectState};
use track::{Track, TrackAction, TrackId};

use crate::{HISTORY, SessionHistory, hash_of};

/// A drive with a song on it. Back, its files have other numbers, as those of
/// a drive that comes back under another one do.
struct Drive(tempfile::TempDir);

impl Drive {
    fn with_a_song() -> (Drive, SessionHistory) {
        let drive = Drive(tempfile::tempdir().unwrap());
        let session = SessionHistory::new(1);
        session.create(&drive.song()).unwrap();
        add(&session, 1, "Drums");
        session.save().unwrap();
        (drive, session)
    }

    fn song(&self) -> PathBuf {
        self.0.path().join("River")
    }

    /// What's on it while it's gone.
    fn unplugged(&self) -> PathBuf {
        self.0.path().join("Elsewhere")
    }

    fn goes(&self) {
        copy(&self.song(), &self.unplugged());
        fs::remove_dir_all(self.song()).unwrap();
    }

    fn comes_back(&self) {
        copy(&self.unplugged(), &self.song());
    }
}

fn copy(from: &Path, to: &Path) {
    fs::create_dir(to).unwrap();
    for file in fs::read_dir(from).unwrap() {
        let file = file.unwrap();
        fs::copy(file.path(), to.join(file.file_name())).unwrap();
    }
}

fn add(session: &SessionHistory, id: u64, name: &str) {
    session
        .execute(ProjectAction::Track(TrackAction::AddTrack {
            track: Track::new(TrackId(id), name),
        }))
        .unwrap();
}

fn names(state: &ProjectState) -> Vec<String> {
    state.tracks.all().iter().map(|track| track.name.clone()).collect()
}

/// The song in `folder`, as another start of the app reads it.
fn read(folder: &Path) -> Vec<String> {
    let session = SessionHistory::new(9);
    session.open(folder).unwrap();
    names(&session.state())
}

/// What's said of it once it's been asked for a while, as the window does.
fn asked(session: &SessionHistory) -> Option<String> {
    let mut said = None;
    for _ in 0..5 {
        let Poll::Ready(trouble) = session.trouble() else {
            panic!("nobody else has it")
        };
        said = trouble;
        session.flush();
        // trouble() asks the writers of songs left behind too. Wait for
        // their replies before advancing to the next simulated tick.
        for prepared in session.prepared().values() {
            prepared.doc.flush();
        }
    }
    said
}

#[test]
fn edits_made_while_its_drive_is_gone_are_written_once_its_back() {
    let (drive, session) = Drive::with_a_song();
    drive.goes();
    add(&session, 2, "Bass");
    let written = Arc::new(AtomicBool::new(false));
    session.once_written({
        let written = written.clone();
        move || written.store(true, Ordering::Release)
    });
    add(&session, 3, "Keys");
    assert!(asked(&session).is_some());
    assert!(!session.safe_to_close() && !written.load(Ordering::Acquire));
    assert!(session.save().is_err());
    assert!(!drive.song().exists(), "nothing is made in its place");

    drive.comes_back();
    assert_eq!(asked(&session), None);
    assert!(session.safe_to_close() && written.load(Ordering::Acquire));
    assert_eq!(read(&drive.song()), ["Drums", "Bass", "Keys"]);
    // The song goes on in it.
    add(&session, 4, "Voice");
    session.save().unwrap();
    assert_eq!(asked(&session), None);
    drop(session);
    assert_eq!(read(&drive.song()), ["Drums", "Bass", "Keys", "Voice"]);
}

/// Another song beside `drive`'s, opened as soon as the drive with the one
/// open is back: it's found again only as that one is left.
#[test]
fn edits_made_while_its_drive_was_gone_are_written_as_the_song_is_left() {
    let (drive, session) = Drive::with_a_song();
    let shore = drive.0.path().join("Shore");
    drive.goes();
    add(&session, 2, "Bass");
    assert!(asked(&session).is_some());
    drive.comes_back();
    let (release, busy) = std::sync::mpsc::channel::<()>();
    session.inner().folder.as_ref().unwrap().store.after(move || {
        // Told, or the test is over: either way it goes on.
        let _ = busy.recv();
    });
    assert!(matches!(session.trouble(), Poll::Ready(Some(_))), "looked for from here on");
    let opening = {
        let (session, shore) = (session.clone(), shore.clone());
        std::thread::spawn(move || session.create(&shore).map(drop))
    };
    while session.folder().as_deref() != Some(&shore) {
        std::thread::yield_now();
    }
    release.send(()).unwrap();
    opening.join().unwrap().unwrap();
    assert_eq!(read(&drive.song()), ["Drums", "Bass"]);
    assert_eq!(asked(&session), None);
}

#[test]
fn a_song_left_while_its_drive_is_gone_is_kept_until_its_back() {
    let (drive, session) = Drive::with_a_song();
    let shore = drive.0.path().join("Shore");
    drive.goes();
    add(&session, 2, "Bass");
    session.create(&shore).unwrap();
    assert!(asked(&session).is_some_and(|why| why.starts_with("River: ")));
    assert!(!session.safe_to_close());

    drive.comes_back();
    assert_eq!(asked(&session), None);
    assert!(session.safe_to_close());
    assert_eq!(read(&drive.song()), ["Drums", "Bass"]);
    session.open(&drive.song()).unwrap();
    assert_eq!(names(&session.state()), ["Drums", "Bass"]);
}

/// Its folder renamed, the song is whole by its new name: nothing is waited
/// for once that's open.
#[test]
fn a_song_left_after_its_folder_was_renamed_is_let_go_once_its_open_by_that_name() {
    let (drive, session) = Drive::with_a_song();
    fs::rename(drive.song(), drive.unplugged()).unwrap();
    add(&session, 2, "Bass");
    session.create(&drive.0.path().join("Shore")).unwrap();
    assert!(asked(&session).is_some(), "it isn't where it was");
    session.open(&drive.unplugged()).unwrap();
    assert_eq!(names(&session.state()), ["Drums", "Bass"]);
    assert_eq!(asked(&session), None);
}

/// The file has the number it had, and what was open of it is dead all the
/// same.
#[test]
fn a_drive_back_under_its_old_number_is_written_to_too() {
    let (drive, session) = Drive::with_a_song();
    fs::rename(drive.song(), drive.unplugged()).unwrap();
    session.inner().folder.as_ref().unwrap().store.store().close();
    add(&session, 2, "Bass");
    assert!(asked(&session).is_some());
    fs::rename(drive.unplugged(), drive.song()).unwrap();
    assert_eq!(asked(&session), None);
    drop(session);
    assert_eq!(read(&drive.song()), ["Drums", "Bass"]);
}

#[test]
fn a_song_changed_elsewhere_meanwhile_isnt_written_over() {
    let (drive, session) = Drive::with_a_song();
    drive.goes();
    add(&session, 2, "Bass");
    let elsewhere = SessionHistory::new(2);
    elsewhere.open(&drive.unplugged()).unwrap();
    add(&elsewhere, 2, "Strings");
    elsewhere.save().unwrap();
    drop(elsewhere);

    drive.comes_back();
    assert!(asked(&session).is_some_and(|why| why.contains("save a copy")));
    assert!(session.save().is_err() && !session.safe_to_close());
    assert_eq!(names(&session.state()), ["Drums", "Bass"], "all of it is still here");
    assert_eq!(read(&drive.song()), ["Drums", "Strings"]);
}

#[test]
fn another_song_in_its_place_is_left_as_it_is() {
    let (drive, session) = Drive::with_a_song();
    drive.goes();
    add(&session, 2, "Bass");
    let shore = SessionHistory::new(2);
    shore.create(&drive.song()).unwrap();
    add(&shore, 1, "Piano");
    shore.save().unwrap();
    drop(shore);
    let text = || hash_of(&fs::read_to_string(drive.song().join("River.session")).unwrap());
    let (before, history) = (text(), fs::read(drive.song().join(HISTORY)).unwrap());

    assert!(asked(&session).is_some_and(|why| why.contains("save a copy")));
    assert!(session.save().is_err());
    assert!(text() == before && fs::read(drive.song().join(HISTORY)).unwrap() == history);
    assert_eq!(read(&drive.song()), ["Piano"]);
}
