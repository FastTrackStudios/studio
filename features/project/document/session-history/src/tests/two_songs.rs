//! Which song an edit from another copy goes in, as songs are opened and
//! left: always the one it was made in, never the one open by then, and
//! none is lost for having been on its way.

use std::path::Path;

use crate::SessionHistory;
use project::{Project, ProjectAction};
use sync::{SharedDocument, Update, Version};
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

/// A song in `folder` with one track, open in the session given back.
fn song(folder: &Path, track: &str) -> SessionHistory {
    let session = SessionHistory::new(1);
    session.create(folder).unwrap();
    add_track(&session, 1, track);
    session
}

/// A window on `session`'s song adds track `id` there: its document, and
/// the update on its way.
fn edit_elsewhere(session: &SessionHistory, id: u64, name: &str) -> (u64, Vec<Update>) {
    let window = SessionHistory::new(9);
    let whole = session.updates_since(Version::NOTHING).unwrap().expect("the song");
    window.receive(vec![whole]).unwrap();
    let before = window.version();
    add_track(&window, id, name);
    let update = window.updates_since(before).unwrap().expect("the track");
    (session.document(), vec![update])
}

#[test]
fn an_edit_on_its_way_as_the_song_is_switched_goes_in_the_song_it_was_made_in() {
    let root = tempfile::tempdir().unwrap();
    let (a, b) = (root.path().join("A"), root.path().join("B"));
    song(&b, "B1").save().unwrap();
    let session = song(&a, "A1");
    let (first, late) = edit_elsewhere(&session, 5, "late");
    session.prepare(&b).unwrap();
    session.open(&b).unwrap();

    assert_eq!(session.receive_of(first, late), Ok(true));
    assert_eq!(names(&session), ["B1"], "the song open has none of it");
    assert_eq!(names(&session.song(&a).unwrap().expect("kept ready")), ["A1", "late"]);
    session.open(&a).unwrap();
    assert_eq!(names(&session), ["A1", "late"]);
}

/// A song that wasn't made ready is closed as another opens: its edit goes
/// in its history on disk.
#[test]
fn an_edit_on_its_way_to_a_song_since_closed_is_in_it_when_its_opened_again() {
    let root = tempfile::tempdir().unwrap();
    let (a, b) = (root.path().join("A"), root.path().join("B"));
    song(&b, "B1").save().unwrap();
    let session = song(&a, "A1");
    let (first, late) = edit_elsewhere(&session, 5, "late");
    session.open(&b).unwrap();
    assert!(session.prepared_folders().is_empty());

    assert_eq!(session.receive_of(first, late), Ok(true));
    assert_eq!(names(&session), ["B1"]);
    session.open(&a).unwrap();
    assert_eq!(names(&session), ["A1", "late"]);
}

/// The same folder read again is another document of the same song: an edit
/// tagged with the one before goes in the one open.
#[test]
fn an_edit_on_its_way_as_the_same_folder_is_read_again_goes_in_it() {
    let root = tempfile::tempdir().unwrap();
    let a = root.path().join("A");
    let session = song(&a, "A1");
    let (first, late) = edit_elsewhere(&session, 5, "late");
    let replaced = session.which().0;
    session.open(&a).unwrap();
    assert_ne!(session.document(), first);
    assert_eq!(session.which().0, replaced + 1, "the windows have to follow");

    assert_eq!(session.receive_of(first, late), Ok(true));
    assert_eq!(names(&session), ["A1", "late"]);
}

/// A folder deleted since isn't made again, and a song never seen here or
/// never saved takes nothing.
#[test]
fn an_edit_for_a_song_that_isnt_here_changes_nothing() {
    let root = tempfile::tempdir().unwrap();
    let (a, b) = (root.path().join("A"), root.path().join("B"));
    let session = SessionHistory::new(1);
    add_track(&session, 1, "unsaved");
    let (unsaved, late) = edit_elsewhere(&session, 5, "late");
    session.create(&a).unwrap();
    assert_eq!(session.receive_of(unsaved, late.clone()), Ok(false));
    let gone = session.document();
    session.create(&b).unwrap();
    std::fs::remove_dir_all(&a).unwrap();
    assert_eq!(session.receive_of(gone, late.clone()), Ok(false));
    assert!(!a.exists());
    assert_eq!(
        session.receive_of(12_345, late),
        Ok(false),
        "empty, but a song of its own: nobody else's goes in it"
    );
    assert!(names(&session).is_empty());
}

/// A blank session is anyone's until something is in it: then it's named,
/// and saving it for the first time leaves it the same document.
#[test]
fn a_session_is_named_once_something_is_in_it_and_stays_itself_when_first_saved() {
    let session = SessionHistory::new(1);
    assert_eq!(session.which(), (0, None));
    add_track(&session, 1, "one");
    let id = session.document();
    assert_eq!(session.which(), (0, Some(id)));
    let root = tempfile::tempdir().unwrap();
    project_file::ProjectFiles::run(
        &session,
        project_file::ProjectFileAction::SaveSession {
            to: Some(root.path().join("Song").display().to_string()),
        },
        project_file::When(0),
    )
    .unwrap();
    assert!(session.folder().is_some());
    assert_eq!(session.which(), (0, Some(id)), "nothing took its place");

    let other = SessionHistory::new(2);
    let (id, updates) = edit_elsewhere(&session, 5, "two");
    let whole = session.updates_since(Version::NOTHING).unwrap().unwrap();
    assert_eq!(other.receive_of(id, vec![whole]), Ok(true));
    assert_eq!(other.receive_of(id, updates), Ok(true));
    assert_eq!(other.which(), (0, Some(id)), "a blank one becomes theirs");
    assert_eq!(names(&other), ["one", "two"]);
}

/// Joined to somebody else's session, which moves to another song: our
/// copy of the last is let go, a song of ours stays in its folder, and one
/// never saved isn't thrown away.
#[test]
fn following_another_song_lets_go_of_what_is_kept_elsewhere_only() {
    let root = tempfile::tempdir().unwrap();
    let a = root.path().join("A");
    let session = song(&a, "ours");
    assert!(session.follow(70));
    assert_eq!(session.which(), (2, Some(70)), "named before anything of it is here");
    assert!(names(&session).is_empty());
    add_track(&session, 1, "theirs");
    assert!(session.follow(71), "their song is theirs to keep");
    assert!(names(&session).is_empty());
    assert_eq!(session.which(), (3, Some(71)));
    session.open(&a).unwrap();
    assert_eq!(names(&session), ["ours"]);

    let unsaved = SessionHistory::new(3);
    add_track(&unsaved, 1, "only here");
    assert!(!unsaved.follow(70));
    assert_eq!(names(&unsaved), ["only here"]);
    let blank = SessionHistory::new(4);
    assert!(blank.follow(70));
    assert_eq!(blank.which(), (0, Some(70)));
}

/// Shared with nothing in it yet, and joined by one with nothing in it:
/// what both do before they've heard of each other is in the one session.
#[test]
fn a_session_shared_blank_and_joined_blank_loses_neithers_first_edit() {
    let (sharing, joining) = (SessionHistory::new(1), SessionHistory::new(2));
    sharing.is_shared();
    let (_, Some(shared)) = sharing.which() else {
        panic!("it has its name")
    };
    joining.joins(true);
    add_track(&sharing, 1, "Ours");
    add_track(&joining, 2, "Theirs");
    assert_eq!(joining.which().1, None, "of no document of its own");
    let early = joining.updates_since(Version::NOTHING).unwrap().expect("the track");
    sharing.receive(vec![early]).unwrap();
    assert!(joining.follow(shared));
    assert_eq!(names(&joining), ["Theirs"], "nothing is let go of");
    let whole = sharing.updates_since(joining.version()).unwrap().expect("ours");
    assert_eq!(joining.receive_of(shared, vec![whole]), Ok(true));
    assert_eq!(names(&joining), names(&sharing));
    assert_eq!(names(&joining).len(), 2);
    // From then on a copy of theirs: another song of theirs takes its place.
    assert!(joining.follow(shared + 1));
    assert!(names(&joining).is_empty());
    // Shared, it's no copy of whatever somebody else has.
    let blank = SessionHistory::new(3);
    blank.is_shared();
    assert_eq!(blank.receive_of(99, Vec::new()), Ok(false));
}

#[test]
fn an_edit_read_from_an_instance_only_applies_to_its_document() {
    let session = SessionHistory::new(1);
    let first = session.document();
    let step = [ProjectAction::Track(TrackAction::AddTrack {
        track: Track::new(TrackId(1), "Keys"),
    })];
    session.execute_in(first, &step).unwrap();
    assert_eq!(names(&session), ["Keys"]);
    session.start_over();
    session.execute_in(first, &step).unwrap();
    assert!(names(&session).is_empty());
}
