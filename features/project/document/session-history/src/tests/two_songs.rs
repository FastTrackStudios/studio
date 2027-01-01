//! Which song an edit from another copy goes in, as songs are opened and
//! left: always the one it was made in, never the one open by then, and
//! none is lost for having been on its way.

use std::path::Path;
use std::task::Poll;

use crate::{Much, SessionHistory, SortError, sort_out};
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

/// All of `session`'s song, as a copy with nothing is sent it.
fn whole(session: &SessionHistory) -> Vec<Update> {
    vec![session.updates_since(Version::NOTHING).unwrap().expect("a song")]
}

/// A copy of theirs that's still empty as the others are seen again (the
/// computer it's on started again, the line came back) stays that song's: the
/// next one they open takes its place, and none of it reaches that one.
#[test]
fn a_copy_seen_empty_as_the_others_come_back_is_never_taken_into_their_next_song() {
    let root = tempfile::tempdir().unwrap();
    let home = song(&root.path().join("A"), "A1");
    let first = home.document();
    let away = SessionHistory::new(2);
    away.joins(true);
    assert!(away.follow(first));
    away.joins(true);
    assert_eq!(away.receive_of(first, whole(&home)), Ok(true));
    assert_eq!(names(&away), ["A1"]);
    assert_eq!(away.which().1, Some(first), "what it sends says which song it's of");

    home.create(&root.path().join("B")).unwrap();
    add_track(&home, 1, "B1");
    let second = home.document();
    assert!(away.follow(second));
    if let Some(sent) = away.updates_since(home.version()).unwrap() {
        assert_eq!(home.receive_of(second, vec![sent]), Ok(true));
    }
    assert_eq!(names(&home), ["B1"], "home's song is its own");
    assert!(names(&away).is_empty(), "to be filled with the next");
}

/// Where no songs are kept, a copy of theirs stays one whatever has come into
/// it as the others are seen: it goes for the next one they open. A song made
/// there before is its own, and stays.
#[test]
fn a_copy_where_no_songs_are_kept_is_theirs_however_soon_they_are_seen() {
    let root = tempfile::tempdir().unwrap();
    let home = song(&root.path().join("A"), "A1");
    let first = home.document();
    // They're seen once the song is there, and before they've said its name.
    for says_first in [true, false] {
        let away = SessionHistory::new(2);
        away.joins(false);
        if says_first {
            assert!(away.follow(first));
            assert_eq!(away.receive_of(first, whole(&home)), Ok(true));
        } else {
            away.receive(whole(&home)).unwrap();
        }
        away.joins(false);
        assert!(away.is_a_copy(), "says first: {says_first}");
        assert!(away.follow(first));
        assert_eq!(names(&away), ["A1"]);
        assert!(away.follow(first + 1), "says first: {says_first}");
        assert!(names(&away).is_empty());
    }
    let own = SessionHistory::new(3);
    add_track(&own, 1, "only here");
    own.joins(false);
    own.joins(false);
    assert!(!own.is_a_copy() && !own.follow(first));
}

/// `session`'s song as it's opened from its folder on another day.
fn reopened(session: &SessionHistory) -> SessionHistory {
    let folder = session.folder().expect("in a folder");
    session.finish();
    let again = SessionHistory::new(3);
    again.open(&folder).unwrap();
    again
}

/// The Sessions already out there do that: home takes nothing of another song
/// even when it's said to be of this one, and goes on taking what is.
#[test]
fn another_song_sent_as_this_one_is_refused_and_this_ones_edits_are_taken() {
    let root = tempfile::tempdir().unwrap();
    let (home, other) = (song(&root.path().join("B"), "B1"), song(&root.path().join("A"), "A1"));
    let home = reopened(&home);
    let (document, edit) = edit_elsewhere(&home, 5, "B2");
    let before = home.version();
    let refused = Err(sync::SyncError::NotAnUpdate { index: 0 });
    assert_eq!(home.receive_of(document, whole(&other)).map(drop), refused);
    assert_eq!(home.receive(whole(&other)), refused);
    // With this song's own beside it, only that one is.
    let both = vec![whole(&other).remove(0), edit[0].clone()];
    assert_eq!(home.receive_of(document, both).map(drop), refused);
    assert_eq!(names(&home), ["B1", "B2"]);
    assert_ne!(home.version(), before);
    // Nor is it in the history: opened again, it's this song alone.
    assert_eq!(names(&reopened(&home)), ["B1", "B2"]);
}

/// Left for another song meanwhile, the one it says takes nothing of it either.
#[test]
fn another_song_sent_to_one_that_was_left_is_refused_there() {
    let root = tempfile::tempdir().unwrap();
    let (home, other) = (song(&root.path().join("B"), "B1"), song(&root.path().join("A"), "A1"));
    let home = reopened(&home);
    let document = home.document();
    home.create(&root.path().join("C")).unwrap();
    assert!(home.receive_of(document, whole(&other)).is_err());
    home.open(&root.path().join("B")).unwrap();
    assert_eq!(names(&home), ["B1"]);
}

/// A window on `session`'s song, with all of it.
fn window(session: &SessionHistory, peer: u64) -> SessionHistory {
    let window = SessionHistory::new(peer);
    window.receive(whole(session)).unwrap();
    window
}

fn bring(from: &SessionHistory, to: &SessionHistory) -> Result<(), sync::SyncError> {
    to.receive(from.updates_since(to.version()).unwrap().into_iter().collect())
}

/// Everything honest a copy does while it's away gets in, whatever became of
/// the song at home meanwhile: edits, undo and redo, things pasted from
/// another song, on two devices that never heard of each other.
#[test]
fn what_was_done_away_is_never_taken_for_another_song() {
    let root = tempfile::tempdir().unwrap();
    let made = song(&root.path().join("B"), "B1");
    let (one, two) = (window(&made, 21), window(&made, 22));
    let home = reopened(&made);
    add_track(&home, 2, "at home");
    add_track(&one, 3, "away");
    add_track(&one, 4, "taken back");
    Project::execute(&one, ProjectAction::History(project::HistoryAction::Undo)).unwrap();
    // Pasted: a track of another song, added to this one.
    let other = song(&root.path().join("A"), "from another");
    let mut pasted = other.state().tracks.all()[0].clone();
    pasted.id = TrackId(9);
    two.execute_all(&[TrackAction::AddTrack { track: pasted }.into()]).unwrap();
    Project::execute(&two, ProjectAction::History(project::HistoryAction::Undo)).unwrap();
    Project::execute(&two, ProjectAction::History(project::HistoryAction::Redo)).unwrap();
    // One device's by way of the other's, all in one.
    bring(&two, &one).unwrap();
    bring(&one, &home).unwrap();
    let mut all = names(&home);
    all.sort();
    assert_eq!(all, ["B1", "at home", "away", "from another"]);
    assert_eq!(names(&reopened(&home)).len(), 4);
}

/// Home has an older copy of the song back in its folder, or one whose
/// history was folded: a device's edits since are of the same song.
#[test]
fn a_device_ahead_of_a_song_put_back_as_it_was_is_still_of_it() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("B");
    let made = song(&folder, "B1");
    made.finish();
    let kept = root.path().join("kept");
    std::fs::create_dir_all(&kept).unwrap();
    for file in std::fs::read_dir(&folder)
        .unwrap()
        .map(|file| file.unwrap())
        .filter(|file| file.path().is_file())
    {
        std::fs::copy(file.path(), kept.join(file.file_name())).unwrap();
    }
    add_track(&made, 2, "since");
    let away = window(&made, 21);
    add_track(&away, 3, "away");
    let home = SessionHistory::new(4);
    home.open(&kept).unwrap();
    assert_eq!(names(&home), ["B1"]);
    bring(&away, &home).unwrap();
    assert_eq!(names(&home), ["B1", "since", "away"]);

    // A copy made of it goes its own way, and its own edits get in there.
    let copied = song(&root.path().join("C"), "C1");
    let copied = reopened(&copied);
    let device = window(&copied, 23);
    add_track(&device, 4, "in the copy");
    bring(&device, &copied).unwrap();
    assert_eq!(names(&copied), ["C1", "in the copy"]);
}

/// Imported again at home from its text, it's another document though the
/// same song: what a device still has isn't put in twice, and it's told.
#[test]
fn a_song_imported_again_takes_nothing_of_the_one_before() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("B");
    let made = song(&folder, "B1");
    let text = made.save().unwrap();
    let away = window(&made, 21);
    add_track(&away, 3, "away");
    drop(made);
    let anew = root.path().join("anew");
    std::fs::create_dir_all(&anew).unwrap();
    std::fs::copy(&text, anew.join("anew.session")).unwrap();
    let home = SessionHistory::new(4);
    home.open(&anew).unwrap();
    assert_eq!(names(&home), ["B1"]);
    assert!(bring(&away, &home).is_err(), "said, not passed over");
    assert_eq!(names(&home), ["B1"]);
}

/// A copy of theirs begun again is empty, of the same song, and theirs still.
#[test]
fn a_copy_begun_again_is_filled_with_the_same_song() {
    let root = tempfile::tempdir().unwrap();
    let home = song(&root.path().join("B"), "B1");
    let document = home.document();
    let away = SessionHistory::new(2);
    away.joins(true);
    assert!(away.follow(document));
    away.receive_of(document, whole(&home)).unwrap();
    let windows = away.which().0;
    assert!(!away.begin_again(&Version::NOTHING), "it has more than that by now");
    assert!(away.begin_again(&away.version()));
    assert_eq!((names(&away).len(), away.which()), (0, (windows + 1, Some(document))));
    away.receive_of(document, whole(&home)).unwrap();
    assert_eq!(names(&away), ["B1"]);
    assert!(away.follow(document + 1));
    assert!(names(&away).is_empty());
    assert!(!home.begin_again(&home.version()), "one in its folder stays");
}

/// While it's shared, a new empty song has its name at once: nobody else's
/// fills it, and whoever follows goes to it.
#[test]
fn a_new_song_in_a_shared_session_is_nobody_elses() {
    let root = tempfile::tempdir().unwrap();
    let (home, other) = (song(&root.path().join("B"), "B1"), song(&root.path().join("A"), "A1"));
    home.is_shared();
    home.blank();
    let (_, Some(document)) = home.which() else {
        panic!("it has its name")
    };
    assert_eq!(document, home.document());
    assert_eq!(home.receive_of(other.document(), whole(&other)), Ok(false));
    assert!(names(&home).is_empty());
}

/// `other`'s song in `song`'s, as it was before it was refused.
fn mix(song: &SessionHistory, other: &SessionHistory) {
    let all = whole(other);
    let begins = song.begins_in(song.document(), &all[0]).expect("the one open");
    song.lets_in(song.document(), &begins.authors);
    song.receive(all).unwrap();
}

/// A song made or imported in this run has begun as well: it takes others'
/// first steps, not a whole song.
#[test]
fn a_song_made_today_takes_no_whole_other_song() {
    let root = tempfile::tempdir().unwrap();
    let home = song(&root.path().join("B"), "B1");
    let other = song(&root.path().join("A"), "A1");
    (100..160).for_each(|id| add_track(&other, id, "track"));
    assert!(home.receive_of(home.document(), whole(&other)).is_err());
    assert!(home.receive(whole(&other)).is_err());
    assert_eq!(names(&home), ["B1"]);
    // Nor one begun with a few steps, and most of it made by somebody else.
    let other = song(&root.path().join("C"), "C1");
    let person = SessionHistory::new(77);
    person.receive(whole(&other)).unwrap();
    (100..160).for_each(|id| add_track(&person, id, "track"));
    assert!(home.receive_of(home.document(), whole(&person)).is_err());
    let person = SessionHistory::new(8);
    add_track(&person, 2, "B2");
    home.receive_of(home.document(), whole(&person)).unwrap();
    assert_eq!(names(&home).len(), 2);
    // Opened on another day, not even those, unless they were looked at.
    let home = reopened(&home);
    let person = SessionHistory::new(9);
    add_track(&person, 3, "B3");
    assert!(home.receive_of(home.document(), whole(&person)).is_err());
    home.lets_in(home.document(), &[9]);
    home.receive_of(home.document(), whole(&person)).unwrap();
    assert_eq!(names(&home).len(), 3);
}

/// One made today and left for another takes no other song either, however
/// small: what was begun in it is let in first.
#[test]
fn a_song_made_today_and_left_takes_no_small_song() {
    let root = tempfile::tempdir().unwrap();
    let home = song(&root.path().join("B"), "B1");
    let left = home.document();
    song(&root.path().join("A"), "A1");
    home.open(&root.path().join("A")).unwrap();
    assert_ne!(home.document(), left);
    let begun = |author: u64, name: &str| {
        let other = SessionHistory::new(author);
        add_track(&other, author, name);
        whole(&other)
    };
    for name in ["small", "again"] {
        assert!(home.receive_of(left, begun(8, name)).is_err());
    }
    let early = begun(9, "early");
    assert_eq!(home.begins_in(left, &early[0]).unwrap().authors, [9]);
    home.lets_in(left, &[9]);
    assert_eq!(home.receive_of(left, early), Ok(true));
    home.open(&root.path().join("B")).unwrap();
    let mut both = names(&home);
    both.sort();
    assert_eq!(both, ["B1", "early"]);
    // One left with nothing in it isn't anybody's to fill.
    home.create(&root.path().join("C")).unwrap();
    let left = home.document();
    home.open(&root.path().join("B")).unwrap();
    assert!(home.receive_of(left, begun(8, "small")).is_err());
    home.lets_in(left, &[9]);
    assert_eq!(home.receive_of(left, begun(9, "early")), Ok(true));
    home.open(&root.path().join("C")).unwrap();
    assert_eq!(names(&home), ["early"]);
}

/// What a person does in a window before the song they joined has come is
/// kept as its name does.
#[test]
fn a_windows_edit_before_the_song_came_is_not_let_go_of() {
    let joining = SessionHistory::new(2);
    joining.joins(true);
    let window = SessionHistory::new(9);
    add_track(&window, 2, "mine");
    joining.receive(whole(&window)).unwrap();
    assert!(joining.follow(70));
    assert_eq!(names(&joining), ["mine"]);
}

/// A song that has another mixed into it says so as it's opened, and nothing
/// is changed; one two people began together doesn't.
#[test]
fn a_song_with_another_mixed_into_it_says_so_as_its_opened() {
    let root = tempfile::tempdir().unwrap();
    let tracks = |session: &SessionHistory, from: u64| (from..from + 60).for_each(|id| add_track(session, id, "track"));
    let mixed = song(&root.path().join("B"), "B1");
    tracks(&mixed, 100);
    let other = song(&root.path().join("A"), "A1");
    tracks(&other, 200);
    mix(&mixed, &other);
    let before = mixed.state();
    let again = reopened(&mixed);
    assert!(
        again
            .take_recovery()
            .is_some_and(|said| said.contains("Another song is mixed into B"))
    );
    assert_eq!(again.state(), before);

    let together = song(&root.path().join("C"), "C1");
    let away = SessionHistory::new(8);
    add_track(&away, 2, "C2");
    together.receive(whole(&away)).unwrap();
    tracks(&together, 300);
    assert_eq!(reopened(&together).take_recovery(), None);
}

/// A mixed song is sorted out into a new folder: what was its own is there,
/// also what was done after the other came, and the mixed one is untouched.
#[test]
fn a_mixed_song_is_sorted_out_beside_it() {
    let root = tempfile::tempdir().unwrap();
    let mixed = song(&root.path().join("B"), "B1");
    add_track(&mixed, 2, "B2");
    mixed.save().unwrap();
    let older = root.path().join("older.session");
    let text = std::fs::read_dir(root.path().join("B"))
        .unwrap()
        .map(|file| file.unwrap().path())
        .find(|path| path.extension().is_some_and(|ends| ends == "session"))
        .expect("its text");
    std::fs::copy(text, &older).unwrap();
    // Done on a device that hadn't the other song yet.
    let (_, later) = edit_elsewhere(&mixed, 3, "B3");
    let other = song(&root.path().join("A"), "A1");
    mix(&mixed, &other);
    mixed.receive(later).unwrap();
    // Done to what the other brought: gone with it.
    let (_, rests) = edit_elsewhere(&mixed, 4, "after");
    mixed.receive(rests).unwrap();
    let folder = mixed.folder().unwrap();
    mixed.finish();
    let files = || {
        let mut all: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|file| file.unwrap().path())
            .filter(|path| path.is_file())
            .map(|path| (path.clone(), std::fs::read(path).unwrap()))
            .collect();
        all.sort();
        all
    };
    let before = files();

    let to = root.path().join("sorted");
    let said = sort_out(&folder, &to, Some(&older)).unwrap();
    assert_eq!((said.mixed, said.sorted.tracks), (Much { tracks: 4, items: 0 }, 3));
    assert_eq!((said.others.len(), said.resting), (1, 1));
    assert_eq!(said.differs, Some(1), "the track made since the older text");
    assert!(files() == before, "the mixed song is only read");
    let sorted = SessionHistory::new(6);
    sorted.open(&to).unwrap();
    assert_eq!(names(&sorted), ["B1", "B2", "B3"]);
    assert_eq!(sorted.take_recovery(), None);

    assert!(matches!(sort_out(&folder, &to, None), Err(SortError::NotNew(_))));
    assert!(matches!(sort_out(&folder, &folder.join("in"), None), Err(SortError::Inside(_))));
    let nothing = root.path().join("nothing");
    std::fs::create_dir(&nothing).unwrap();
    assert!(matches!(
        sort_out(&nothing, &root.path().join("none"), None),
        Err(SortError::File { .. })
    ));
    assert!(!root.path().join("none").exists());
    assert!(files() == before);
}

/// A set played at home, its songs made ready, there and back: a device that
/// follows, and one a song behind, keep what they do in the song it's in.
#[test]
fn a_set_followed_there_and_back_keeps_its_songs_apart() {
    let root = tempfile::tempdir().unwrap();
    let folders = ["A", "B", "C"].map(|name| {
        let folder = root.path().join(name);
        song(&folder, name).finish();
        folder
    });
    let home = SessionHistory::new(4);
    home.open(&folders[0]).unwrap();
    home.is_shared();
    folders[1..].iter().for_each(|folder| home.prepare(folder).unwrap());
    let away = SessionHistory::new(5);
    away.joins(true);
    let mut last: Option<(u64, Vec<Update>)> = None;
    for (n, song) in [0, 1, 2, 1, 0, 2].into_iter().enumerate() {
        if n > 0 {
            home.open_in_a_set(&folders[song]).unwrap();
        }
        let open = home.document();
        // Said to have been the last song's: an edit still on its way.
        if let Some((document, late)) = last.take() {
            assert_eq!(home.receive_of(document, late), Ok(true));
        }
        assert!(away.follow(open));
        assert!(names(&away).is_empty());
        assert_eq!(away.receive_of(open, whole(&home)), Ok(true));
        let before = away.version();
        add_track(&away, 10 + n as u64, &format!("step {n}"));
        let edit = away.updates_since(before.clone()).unwrap().unwrap();
        assert_eq!(home.receive_of(open, vec![edit]), Ok(true));
        let before = away.version();
        add_track(&away, 30 + n as u64, &format!("late {n}"));
        last = Some((open, vec![away.updates_since(before).unwrap().unwrap()]));
        // One left behind sends all it has of this one as the next.
        let next = [1, 2, 0][song];
        let next = home.song(&folders[next]).unwrap().expect("made ready");
        assert!(next.receive_of(next.document(), whole(&away)).is_err());
    }
    let read = |n: usize| {
        let song = SessionHistory::new(9);
        home.finish();
        song.open(&folders[n]).unwrap();
        names(&song)
    };
    assert_eq!(read(0), ["A", "step 0", "late 0", "step 4", "late 4"]);
    assert_eq!(read(1), ["B", "step 1", "late 1", "step 3", "late 3"]);
    assert_eq!(read(2), ["C", "step 2", "late 2", "step 5"]);
}

fn archived(folder: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for file in std::fs::read_dir(folder)
        .unwrap()
        .map(Result::unwrap)
        .filter(|file| file.path().is_file())
    {
        std::fs::copy(file.path(), to.join(file.file_name())).unwrap();
    }
}

/// A copy put away long ago, from before the song was changed on and its
/// history let go of. It opens as it was. What was done in it since can't be
/// brought over as changes: that's said, neither song is touched, and its
/// text put in the song's folder brings it, as one step.
#[test]
fn a_copy_from_before_the_history_was_let_go_of_loses_and_breaks_nothing() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("B");
    let home = song(&folder, "B1");
    home.save().unwrap();
    let put_away = root.path().join("archive");
    archived(&folder, &put_away);
    add_track(&home, 2, "since");
    home.save().unwrap();
    let prune = project_file::ProjectFileAction::PruneCheckpoints {
        keep: Some(1),
        older_than_days: None,
        dry_run: false,
    };
    project_file::ProjectFiles::run(&home, prune, project_file::When(6_000)).expect("a prune");
    let home = reopened(&home);
    add_track(&home, 3, "after");
    home.save().unwrap();

    let old = SessionHistory::new(31);
    old.open(&put_away).unwrap();
    assert_eq!(names(&old), ["B1"]);
    add_track(&old, 4, "in the old copy");
    assert!(bring(&old, &home).is_err(), "said, not passed over");
    assert_eq!(names(&home), ["B1", "since", "after"]);
    let kept = names(&old);
    let _said = bring(&home, &old);
    assert!(kept.iter().all(|name| names(&old).contains(name)), "{:?}", names(&old));
    assert_eq!(names(&reopened(&home)), ["B1", "since", "after"]);
}

/// Two copies with the same in them write their versions in the order each
/// came by it: the bytes differ, and it is the same version. A song opened
/// again got its look back only when the bytes happened to be the same.
#[test]
fn a_copy_with_the_same_in_it_is_at_the_same_version_however_it_came_by_it() {
    let session = SessionHistory::new(1);
    add_track(&session, 1, "theirs");
    let whole = || session.updates_since(Version::NOTHING).unwrap().expect("the song");
    let edits: Vec<Update> = (2..42_u64)
        .map(|person| {
            // Anywhere, as a session's numbers are: evenly apart, no two
            // would want the same place, and the order would be one.
            let theirs = SessionHistory::new((person * person * person).wrapping_mul(0xBF58_476D_1CE4_E5B9) ^ (person << 7));
            theirs.receive(vec![whole()]).unwrap();
            let before = theirs.version();
            add_track(&theirs, person, "theirs");
            theirs.updates_since(before).unwrap().expect("the track")
        })
        .collect();
    let window = SessionHistory::new(9);
    window.receive(vec![whole()]).unwrap();
    for (one, other) in edits.iter().zip(edits.iter().rev()) {
        session.receive(vec![one.clone()]).unwrap();
        window.receive(vec![other.clone()]).unwrap();
    }
    assert_eq!(session.updates_since(window.version()), Ok(None), "nothing missing");
    assert_eq!(window.updates_since(session.version()), Ok(None), "nor the other way");
    assert_ne!(session.version(), window.version(), "written in different orders");
    assert_eq!(session.is_at(&window.version()), Poll::Ready(true));
    let before = window.version();
    add_track(&window, 50, "one more");
    assert_eq!(session.is_at(&window.version()), Poll::Ready(false), "it has more");
    add_track(&session, 51, "another");
    assert_eq!(session.is_at(&before), Poll::Ready(false), "it has less");
}
