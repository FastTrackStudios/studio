//! Songs made ready ahead (a setlist's): opening one swaps it in, the one
//! it replaces is kept ready as it is, edits and all, and what's done in
//! either is in its own history on disk.

use std::sync::{Arc, Mutex};

use crate::{Opened, SessionHistory};
use project::{Project, ProjectAction};
use track::{Track, TrackAction, TrackId};

fn add_track(session: &SessionHistory, id: u64, name: &str) {
    Project::execute(
        session,
        ProjectAction::Track(TrackAction::AddTrack {
            track: Track::new(TrackId(id), name),
        }),
    )
    .unwrap();
}

fn names(session: &SessionHistory) -> Vec<String> {
    session.state().tracks.all().iter().map(|track| track.name.clone()).collect()
}

/// Two songs, "A" with track A1 and "B" with track B1, saved.
fn two_songs(root: &std::path::Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let maker = SessionHistory::new(1);
    let (a, b) = (root.join("A"), root.join("B"));
    for (folder, track) in [(&a, "A1"), (&b, "B1")] {
        maker.create(folder).unwrap();
        add_track(&maker, 1, track);
        maker.save().unwrap();
    }
    (a, b)
}

#[test]
fn a_prepared_song_is_swapped_in_and_the_one_it_replaces_kept_ready() {
    let root = tempfile::tempdir().unwrap();
    let (a, b) = two_songs(root.path());
    let session = SessionHistory::new(2);
    let told = Arc::new(Mutex::new(Vec::<Vec<String>>::new()));
    let keep = told.clone();
    session.on_change(move |project| {
        keep.lock()
            .unwrap()
            .push(project.tracks.all().iter().map(|t| t.name.clone()).collect())
    });
    session.open(&a).unwrap();
    session.prepare(&b).unwrap();
    assert_eq!(session.prepared_folders().len(), 1);
    assert_eq!(names(&session), ["A1"], "preparing B leaves A open");

    assert_eq!(session.open(&b).unwrap(), Opened::History);
    assert_eq!(names(&session), ["B1"]);
    assert_eq!(told.lock().unwrap().last().unwrap(), &["B1"], "the followers are told B's project");
    assert!(session.folder().unwrap().ends_with("B"));
    add_track(&session, 2, "B2");

    // Back to A: swapped in too (A was kept ready when B came in).
    assert_eq!(session.prepared_folders().len(), 1, "A waits ready");
    session.open(&a).unwrap();
    assert_eq!(names(&session), ["A1"]);
    session.open(&b).unwrap();
    assert_eq!(names(&session), ["B1", "B2"], "B as it was left, its edit kept");

    // On disk: B's history has its edit, once its queued writes are done.
    session.flush();
    let fresh = SessionHistory::new(3);
    fresh.open(&b).unwrap();
    assert_eq!(names(&fresh), ["B1", "B2"]);
    session.forget_prepared();
    assert!(session.prepared_folders().is_empty());
}

/// A prepared song whose text is written after (another tool, or the set's
/// lighting copied into it) opens by the rules: its text imported, not the
/// copy made ready before.
#[test]
fn a_prepared_song_whose_text_changed_opens_with_the_change() {
    let root = tempfile::tempdir().unwrap();
    let (a, b) = two_songs(root.path());
    let session = SessionHistory::new(2);
    session.open(&a).unwrap();
    session.prepare(&b).unwrap();
    let file = b.join("B.session");
    let text = std::fs::read_to_string(&file).unwrap().replace("B1", "B9");
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(&file, text).unwrap();
    assert!(matches!(session.open(&b).unwrap(), Opened::HistoryAndText { .. }));
    assert_eq!(names(&session), ["B9"]);
}

/// A song's text written while it's being made ready (a set's lighting
/// copied into it as the set's songs are read ahead): the copy made ready
/// is of the text before, so it's stale, and opening reads the change. Its
/// text stamped after the reading instead, the write went unseen.
#[test]
fn a_song_written_while_it_was_read_ahead_opens_with_the_change() {
    let root = tempfile::tempdir().unwrap();
    let (a, b) = two_songs(root.path());
    let session = SessionHistory::new(2);
    session.open(&a).unwrap();
    let file = b.join("B.session");
    // Written after it was read, before it was ready.
    let (inner, _) = SessionHistory::read(&b, None, &session.inner().kept.files.clone()).unwrap();
    let state = inner.doc.state();
    // Another length: the stamp tells it from the text before by length alone.
    let text = std::fs::read_to_string(&file).unwrap().replace("B1", "B99");
    std::fs::write(&file, text).unwrap();
    session
        .prepared()
        .insert(SessionHistory::key(&b), crate::Prepared::new(inner, state));
    assert!(
        matches!(session.open(&b).unwrap(), Opened::HistoryAndText { .. }),
        "read again, the copy is stale"
    );
    assert_eq!(names(&session), ["B99"]);
}

/// A song that isn't open, edited and saved while another plays: its own
/// copy, one copy (the one a later open swaps in), its own undo; the open
/// song and its followers never hear of it.
#[test]
fn a_song_not_open_is_edited_and_saved_in_its_own_copy() {
    let root = tempfile::tempdir().unwrap();
    let (a, b) = two_songs(root.path());
    let session = SessionHistory::new(2);
    let told = Arc::new(Mutex::new(0usize));
    let count = told.clone();
    session.on_change(move |_| *count.lock().unwrap() += 1);
    session.open(&a).unwrap();
    let heard = *told.lock().unwrap();

    assert!(session.song(&a).unwrap().is_none(), "the open song is edited as the open one");
    let song = session.song(&b).unwrap().expect("B, not open");
    add_track(&song, 2, "B2");
    assert_eq!(names(&song), ["B1", "B2"]);
    assert_eq!(names(&session), ["A1"], "A is untouched");
    assert_eq!(*told.lock().unwrap(), heard, "the open song's followers hear nothing of B");
    assert_eq!(
        session.prepared_state(&b).unwrap().tracks.all().len(),
        2,
        "what's ready is the copy as edited"
    );

    // The same copy whichever way it's reached; made ready again, kept.
    add_track(&session.song(&b).unwrap().unwrap(), 3, "B3");
    session.prepare(&b).unwrap();
    session.forget_prepared();
    assert_eq!(
        session.songs_edited().len(),
        1,
        "an edited song outlives the setlist's being forgotten"
    );

    // Undo is B's own.
    Project::execute(&song, ProjectAction::History(project::HistoryAction::Undo)).unwrap();
    assert_eq!(names(&song), ["B1", "B2"]);
    assert_eq!(names(&session), ["A1"]);

    let saved = song.save().unwrap();
    assert!(std::fs::read_to_string(&saved).unwrap().contains("B2"));
    let fresh = SessionHistory::new(3);
    fresh.open(&b).unwrap();
    assert_eq!(names(&fresh), ["B1", "B2"], "on disk");

    // Opened here later: that copy swapped in, not read again.
    assert_eq!(session.open(&b).unwrap(), Opened::History);
    assert_eq!(names(&session), ["B1", "B2"]);
}

/// Everything in the folder `from` copied to `to`.
fn copy_folder(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        std::fs::copy(entry.path(), to.join(entry.file_name())).unwrap();
    }
}

/// An older copy put back where a song is open, or made ready, is what
/// opens there next: the edits it was put back to be rid of stay out of it.
#[test]
fn an_older_copy_put_back_opens_as_it_was() {
    let root = tempfile::tempdir().unwrap();
    let (a, b) = two_songs(root.path());
    let kept = root.path().join("A kept");
    copy_folder(&a, &kept);
    for is_open in [true, false] {
        let session = SessionHistory::new(2);
        session.open(&a).unwrap();
        add_track(&session, 2, "A mistake");
        session.save().unwrap();
        if !is_open {
            session.prepare(&b).unwrap();
            session.open(&b).unwrap();
            assert_eq!(session.prepared_folders().len(), 1, "A is kept ready");
        }
        std::fs::rename(&a, root.path().join(format!("A put away {is_open}"))).unwrap();
        copy_folder(&kept, &a);
        session.open(&a).unwrap();
        assert_eq!(names(&session), ["A1"], "open: {is_open}");
        let kept_text = std::fs::read_to_string(a.join("A.session.replaced")).unwrap();
        assert!(kept_text.contains("A mistake"), "and what it had is beside it");
        add_track(&session, 2, "A2");
        session.finish();
        drop(session);
        let again = SessionHistory::new(3);
        again.open(&a).unwrap();
        assert_eq!(names(&again), ["A1", "A2"], "open: {is_open}");
        drop(again);
        std::fs::remove_dir_all(&a).unwrap();
        copy_folder(&kept, &a);
    }
}

/// A song's folder renamed while it's open, or ready, leaves its name free:
/// the next song made by it starts empty.
#[test]
fn a_new_song_by_the_name_of_one_renamed_while_open_starts_empty() {
    for is_open in [true, false] {
        let root = tempfile::tempdir().unwrap();
        let (_, other) = two_songs(root.path());
        let (untitled, mine) = (root.path().join("Untitled"), root.path().join("My Song"));
        let session = SessionHistory::new(1);
        session.create(&untitled).unwrap();
        add_track(&session, 1, "Mine");
        if !is_open {
            session.prepare(&other).unwrap();
            session.open(&other).unwrap();
        }
        std::fs::rename(&untitled, &mine).unwrap();
        assert_eq!(session.create(&untitled).unwrap(), Opened::New, "open: {is_open}");
        assert!(names(&session).is_empty(), "open: {is_open}");
        assert!(!untitled.join("Untitled.session.replaced").exists(), "nothing of it here");
        session.finish();
        drop(session);
        let again = SessionHistory::new(2);
        again.open(&mine).unwrap();
        assert_eq!(names(&again), ["Mine"], "and the one renamed is whole");
    }
}
