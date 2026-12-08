//! Songs made ready ahead (a setlist's): opening one swaps it in, the one
//! it replaces is kept ready as it is, edits and all, and what's done in
//! either is in its own history on disk.

use std::sync::{Arc, Mutex};

use project::{Project, ProjectAction};
use session_history::{Opened, SessionHistory};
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

    // On disk: B's history has its edit.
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
