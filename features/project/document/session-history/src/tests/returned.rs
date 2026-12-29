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
