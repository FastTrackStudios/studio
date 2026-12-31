//! A song closed with changes that weren't saved says so when it's opened,
//! and one whose file was changed outside meanwhile asks which is wanted.
//! Neither is ever lost.

use std::{fs, path::Path};

use crate::{Opened, SessionHistory};
use history::{By, HistoryAction, HistoryStore as _, RestoreTo, Revision};
use mixer::MixerAction;
use project::{ProjectAction, ProjectState};
use project_file::{CameBack, ProjectFileAction, ProjectFileAnswer, ProjectFileQuery, ProjectFiles as _, When};
use track::{Track, TrackId};

fn gain(track: u64, gain: f64) -> ProjectAction {
    MixerAction::SetVolume {
        id: TrackId(track).into(),
        gain,
    }
    .into()
}

/// A song of two tracks, saved, with its folder.
fn saved(folder: &Path) -> SessionHistory {
    let song = ProjectState::from_parts([Track::new(TrackId(1), "Drums"), Track::new(TrackId(2), "Bass")], []);
    let session = SessionHistory::new(1);
    session.create(folder).unwrap();
    session.execute_all(&song.building_actions()).unwrap();
    session.save().unwrap();
    session
}

fn opened(folder: &Path) -> SessionHistory {
    let session = SessionHistory::new(1);
    session.open(folder).unwrap();
    session.look_back();
    session
}

fn gains(session: &SessionHistory) -> (f64, f64) {
    let state = session.state();
    let gain = |track| (state.mixer.strip(TrackId(track)).gain * 100.).round() / 100.;
    (gain(1), gain(2))
}

fn write_outside(folder: &Path, from: &str, to: &str) {
    let file = folder.join("Song.session");
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.contains(from), "{text}");
    fs::write(&file, text.replacen(from, to, 1)).unwrap();
}

fn go_back(session: &SessionHistory, to: RestoreTo) {
    session
        .apply(HistoryAction::RestoreHistory { to }, By::default(), history::When(7))
        .unwrap();
}

fn undo(session: &SessionHistory) {
    session
        .execute_all(&[ProjectAction::History(project::HistoryAction::Undo)])
        .unwrap();
}

fn says_unsaved(session: &SessionHistory) -> Option<bool> {
    let ProjectFileAnswer::Versions { unsaved, .. } = session.read(ProjectFileQuery::ListVersions) else {
        panic!("versions")
    };
    unsaved
}

#[test]
fn a_song_with_changes_not_saved_says_so_while_open_and_opened_again() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = saved(&folder);
    assert_eq!(says_unsaved(&session), Some(false));
    session.execute_all(&[gain(1, 0.5)]).unwrap();
    assert_eq!(says_unsaved(&session), Some(true));
    drop(session);
    let again = SessionHistory::new(1);
    again.open(&folder).unwrap();
    assert_eq!(says_unsaved(&again), Some(true), "opened again, it still isn't saved");
    again.save().unwrap();
    assert_eq!(says_unsaved(&again), Some(false));
}

#[test]
fn changes_not_saved_come_back_said_with_the_saved_file_one_undoable_step_away() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = saved(&folder);
    session.execute_all(&[gain(1, 0.5)]).unwrap();
    drop(session);

    let session = opened(&folder);
    assert_eq!(gains(&session), (0.5, 1.), "the changes were kept");
    let back = session.came_back().expect("said");
    assert!(back.unsaved.is_some_and(|when| when.0 > 0), "{back:?}");
    assert!(!back.is_a_question());
    let ProjectFileAnswer::SongFile(Some(song)) = session.read(ProjectFileQuery::GetSongFile) else {
        panic!("a song")
    };
    assert_eq!(song.came_back, Some(back));

    go_back(&session, RestoreTo::SavedFile);
    assert_eq!(gains(&session), (1., 1.));
    assert_eq!((session.came_back(), session.is_saved()), (None, Some(true)));
    undo(&session);
    assert_eq!(gains(&session), (0.5, 1.), "gone back from with one undo");
    assert_eq!(session.is_saved(), Some(false));
    drop(session);
    assert!(opened(&folder).came_back().is_some(), "still not saved: said again");
}

#[test]
fn a_saved_song_and_one_changed_back_come_back_with_nothing_to_say() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    drop(saved(&folder));
    let session = opened(&folder);
    assert_eq!((session.came_back(), session.is_saved()), (None, Some(true)));
    // Changed and changed back: the file says all of it.
    session.execute_all(&[gain(1, 0.5)]).unwrap();
    session.execute_all(&[gain(1, 1.)]).unwrap();
    drop(session);
    let session = opened(&folder);
    assert_eq!((session.came_back(), session.is_saved()), (None, Some(true)));
    // Saved, nothing is said the next time either.
    session.execute_all(&[gain(1, 0.25)]).unwrap();
    session.save().unwrap();
    assert_eq!((session.came_back(), session.is_saved()), (None, Some(true)));
    drop(session);
    assert_eq!(opened(&folder).came_back(), None);
}

/// What the app does by itself as a song opens (its venue paired, its media
/// found) is nobody's change.
fn redo(session: &SessionHistory) {
    session
        .execute_all(&[ProjectAction::History(project::HistoryAction::Redo)])
        .unwrap();
}

#[test]
fn a_song_with_everything_undone_is_saved_again() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = saved(&folder);
    let two = [
        gain(1, 0.5),
        track::TrackAction::RenameTrack {
            id: TrackId(2),
            name: "Low".into(),
        }
        .into(),
    ];
    for step in two {
        session.execute_all(&[step]).unwrap();
        assert_eq!(session.is_saved(), Some(false));
    }
    undo(&session);
    assert_eq!(session.is_saved(), Some(false), "one of the two is still there");
    undo(&session);
    assert_eq!((says_unsaved(&session), session.is_saved()), (Some(false), Some(true)));
    assert_eq!(session.stands(), Some((Some(true), None)));
    redo(&session);
    assert_eq!(session.is_saved(), Some(false), "done again, the file lacks it again");

    // Saved like this, going back to before is a change.
    session.save().unwrap();
    assert_eq!(session.is_saved(), Some(true));
    undo(&session);
    assert_eq!(session.is_saved(), Some(false));
    redo(&session);
    assert_eq!(session.is_saved(), Some(true));
    drop(session);
    let session = opened(&folder);
    assert_eq!((session.came_back(), session.is_saved()), (None, Some(true)));
}

#[test]
fn a_song_a_window_changed_and_undid_is_saved_again() {
    use sync::SharedDocument as _;
    let dir = tempfile::tempdir().unwrap();
    let session = saved(&dir.path().join("Song"));
    let window = window_of(&session);
    let send = || {
        let update = window.updates_since(session.version()).unwrap().unwrap();
        session.receive(vec![update]).unwrap();
    };
    window.execute_all(&[gain(1, 0.5)]).unwrap();
    send();
    assert_eq!(session.is_saved(), Some(false));
    undo(&window);
    send();
    assert_eq!((gains(&session), session.is_saved()), ((1., 1.), Some(true)));
}

/// The file gets the change, so the song without it isn't saved: not while
/// the drive is at it, not after, and not opened again.
#[test]
fn a_change_undone_while_it_is_being_saved_isnt_saved() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = saved(&folder);
    let (release, wait) = std::sync::mpsc::channel::<()>();
    session.inner().folder.as_ref().unwrap().store.after(move || {
        let _ = wait.recv();
    });
    session.execute_all(&[gain(1, 0.5)]).unwrap();
    std::thread::scope(|threads| {
        let saving = threads.spawn(|| session.save());
        // On its way once the change waits for the drive with it.
        while session.inner().folder.as_ref().unwrap().waiting.age().is_some() {
            std::thread::yield_now();
        }
        undo(&session);
        assert_eq!(session.is_saved(), Some(false));
        release.send(()).unwrap();
        saving.join().unwrap().unwrap();
    });
    assert_eq!(session.is_saved(), Some(false));
    drop(session);
    let session = opened(&folder);
    assert_eq!((gains(&session), session.is_saved()), ((1., 1.), Some(false)));
    assert!(session.came_back().is_some());
}

/// A save that failed may have written some of it: what the files said
/// before is no measure any more.
#[cfg(unix)]
#[test]
fn after_a_save_that_failed_only_another_save_saves() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = saved(&folder);
    session.execute_all(&[gain(1, 0.5)]).unwrap();
    let allow = |mode| fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).unwrap();
    allow(0o555);
    assert!(session.save().is_err());
    allow(0o755);
    undo(&session);
    assert_eq!(session.is_saved(), Some(false));
    session.save().unwrap();
    assert_eq!(session.is_saved(), Some(true));
}

#[test]
fn what_opening_does_by_itself_isnt_said_to_be_a_change() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    drop(saved(&folder));
    let session = opened(&folder);
    session.settling(|| session.execute_all(&[gain(2, 0.75)]).unwrap());
    session.mend(|_| vec![gain(2, 0.7)]).unwrap();
    assert_eq!(session.is_saved(), Some(true));
    drop(session);
    let session = opened(&folder);
    assert_eq!((session.came_back(), gains(&session)), (None, (1., 0.7)));
    // A person's change after it is.
    session.execute_all(&[gain(1, 0.5)]).unwrap();
    session.settling(|| session.execute_all(&[gain(2, 0.75)]).unwrap());
    drop(session);
    assert!(opened(&folder).came_back().is_some());
}

/// Changes not saved and a file changed outside: both are kept, and it asks.
#[test]
fn a_file_changed_outside_under_changes_not_saved_is_a_question_with_neither_lost() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = saved(&folder);
    session.execute_all(&[gain(1, 0.5)]).unwrap();
    drop(session);
    write_outside(&folder, "{id 2, name Bass}", "{id 2, name Bass, gain -6dB}");

    let session = SessionHistory::new(1);
    assert_eq!(session.open(&folder).unwrap(), Opened::HistoryAndText { actions: 1 });
    let back = session.came_back().expect("asked");
    assert!(back.is_a_question(), "{back:?}");
    assert_eq!(
        (gains(&session), session.is_saved()),
        ((0.5, 0.5), Some(false)),
        "both, put together"
    );
    // Not answered: it's asked again.
    drop(session);
    let session = opened(&folder);
    assert_eq!(session.came_back().as_ref(), Some(&back));

    // The file as it was found.
    go_back(
        &session,
        RestoreTo::Version {
            name: back.file_kept_as.clone().unwrap(),
        },
    );
    assert_eq!(gains(&session), (1., 0.5));
    assert_eq!((session.came_back(), session.is_saved()), (None, Some(true)));
    // The song as it was here, and what both make.
    undo(&session);
    assert_eq!(gains(&session), (0.5, 0.5));
    let mine = RestoreTo::Step {
        revision: Revision(back.before.unwrap()),
    };
    go_back(&session, mine.clone());
    assert_eq!(gains(&session), (0.5, 1.));
    // Saved over, the other is still there, also opened again.
    session.save().unwrap();
    drop(session);
    let session = opened(&folder);
    assert_eq!((gains(&session), session.came_back()), ((0.5, 1.), None));
    go_back(
        &session,
        RestoreTo::Version {
            name: back.file_kept_as.unwrap(),
        },
    );
    assert_eq!(
        (gains(&session), session.is_saved()),
        ((1., 0.5), Some(false)),
        "the saved file says otherwise now"
    );
    go_back(&session, mine);
    assert_eq!(gains(&session), (0.5, 1.));
}

#[test]
fn keeping_both_answers_and_isnt_called_saved() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = saved(&folder);
    session.execute_all(&[gain(1, 0.5)]).unwrap();
    drop(session);
    write_outside(&folder, "{id 2, name Bass}", "{id 2, name Bass, gain -6dB}");
    let session = opened(&folder);
    session.keep_came_back();
    assert_eq!((session.came_back(), session.is_saved()), (None, Some(false)));
    drop(session);
    let session = opened(&folder);
    let back = session.came_back().expect("still not in the file");
    assert!(!back.is_a_question(), "{back:?}");
    session.save().unwrap();
    drop(session);
    assert_eq!(opened(&folder).came_back(), None);
}

/// With nothing unsaved there's nothing to ask: what the file says is the
/// song, said, and gone back from.
#[test]
fn a_file_changed_outside_under_a_saved_song_is_said_and_the_song_before_it_kept() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    drop(saved(&folder));
    write_outside(&folder, "{id 2, name Bass}", "{id 2, name Bass, gain -6dB}");
    let session = opened(&folder);
    let back = session.came_back().expect("said");
    assert_eq!((back.unsaved, back.is_a_question(), &back.file_kept_as), (None, false, &None));
    assert!(back.outside.is_some_and(|when| when.0 > 0));
    assert_eq!((gains(&session), session.is_saved()), ((1., 0.5), Some(true)));
    go_back(
        &session,
        RestoreTo::Step {
            revision: Revision(back.before.unwrap()),
        },
    );
    assert_eq!((gains(&session), session.came_back()), ((1., 1.), None));
    drop(session);
    // A text alone is just the song.
    let copy = dir.path().join("Copy");
    fs::create_dir_all(&copy).unwrap();
    fs::copy(folder.join("Song.session"), copy.join("Copy.session")).unwrap();
    let session = opened(&copy);
    assert_eq!((session.came_back(), session.is_saved()), (None, Some(true)));
}

/// A song left for another and gone back to in the same run says it too.
#[test]
fn a_song_left_unsaved_for_another_says_so_when_its_gone_back_to() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let other = dir.path().join("Other");
    let session = saved(&folder);
    session.execute_all(&[gain(1, 0.5)]).unwrap();
    session.open(&other).unwrap();
    assert_eq!(session.came_back(), None);
    session
        .run(
            ProjectFileAction::OpenSession {
                name: None,
                path: Some(folder.display().to_string()),
            },
            When(9),
        )
        .unwrap();
    session.look_back();
    assert!(matches!(session.came_back(), Some(CameBack { unsaved: Some(_), .. })));
}

#[test]
fn a_song_with_no_file_has_none_to_go_back_to() {
    let session = SessionHistory::new(1);
    let refused = session.apply(
        HistoryAction::RestoreHistory { to: RestoreTo::SavedFile },
        By::default(),
        history::When(1),
    );
    assert!(refused.unwrap_err().to_string().contains("never been saved"));
    let refused = session.apply(
        HistoryAction::RestoreHistory {
            to: RestoreTo::Version { name: "Mix".into() },
        },
        By::default(),
        history::When(1),
    );
    assert!(refused.is_err());
}

/// As the engine looks, every moment or so.
fn look(session: &SessionHistory) {
    session.look_outside(|mine, theirs| {
        let bass = |state: &ProjectState| state.mixer.strip(TrackId(2)).gain;
        vec![format!("Bass {} {}", bass(mine), bass(theirs))]
    });
}

/// A song open with an unsaved change, its file written over by another
/// program: said as it happens, and nothing in the song until it's chosen.
fn written_over(folder: &Path) -> SessionHistory {
    let session = saved(folder);
    session.execute_all(&[gain(1, 0.5)]).unwrap();
    look(&session);
    assert_eq!(session.came_back(), None, "nothing else wrote it");
    write_outside(folder, "name Bass", "name Bass, gain -6.0dB");
    look(&session);
    session
}

#[test]
fn a_file_written_over_while_its_song_is_open_is_said_and_nothing_comes_in_by_itself() {
    let dir = tempfile::tempdir().unwrap();
    let session = written_over(&dir.path().join("Song"));
    let said = session.came_back().expect("said as it happens");
    assert!(said.waiting && said.is_a_question() && said.outside.is_some() && said.unsaved.is_some());
    assert_eq!(said.differences.len(), 1, "{:?}", said.differences);
    assert_eq!(gains(&session), (0.5, 1.0), "the song is as it was");
    // Looked at again, it's the same question, and the file is kept once.
    look(&session);
    assert_eq!(session.came_back(), Some(said.clone()));

    // The file.
    go_back(
        &session,
        RestoreTo::Version {
            name: said.file_kept_as.clone().unwrap(),
        },
    );
    assert_eq!(gains(&session), (1.0, 0.5));
    assert_eq!(
        (session.came_back(), says_unsaved(&session)),
        (None, Some(false)),
        "as its file has it"
    );
    undo(&session);
    assert_eq!(gains(&session), (0.5, 1.0), "one undo back to mine");
    assert_eq!(says_unsaved(&session), Some(true));
}

#[test]
fn mine_kept_is_what_the_next_save_writes_and_the_other_stays_a_version() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = written_over(&folder);
    let kept = session.came_back().unwrap().file_kept_as.unwrap();
    session.keep_mine().unwrap();
    look(&session);
    assert_eq!((session.came_back(), says_unsaved(&session)), (None, Some(true)));
    session.save().unwrap();
    assert_eq!(gains(&session), (0.5, 1.0), "nothing of the other came in");
    assert_eq!(says_unsaved(&session), Some(false));
    drop(session);
    let again = opened(&folder);
    assert_eq!((gains(&again), again.came_back()), ((0.5, 1.0), None));
    go_back(&again, RestoreTo::Version { name: kept });
    assert_eq!(gains(&again), (1.0, 0.5), "the other is still there");
}

#[test]
fn both_come_together_when_asked_and_a_save_that_met_them_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let session = written_over(&dir.path().join("Song"));
    session.take_both().unwrap();
    assert_eq!((gains(&session), session.came_back()), ((0.5, 0.5), None));
    assert_eq!(says_unsaved(&session), Some(true));

    // Saved by a script before anybody chose: neither lost, and still said.
    let session = written_over(&dir.path().join("Other").join("Song"));
    let waiting = session.came_back().unwrap();
    session.save().unwrap();
    assert_eq!(gains(&session), (0.5, 0.5));
    let said = session.came_back().expect("two versions met");
    assert!(said.is_a_question() && !said.waiting);
    assert_eq!(said.file_kept_as, waiting.file_kept_as, "kept once");
    go_back(
        &session,
        RestoreTo::Step {
            revision: Revision(said.before.unwrap()),
        },
    );
    assert_eq!(gains(&session), (0.5, 1.0));
}

#[test]
fn a_file_only_touched_or_half_written_asks_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = saved(&folder);
    let file = folder.join("Song.session");
    let text = fs::read_to_string(&file).unwrap();
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
    // Copied over itself, with and without a change here.
    for change in [None, Some(gain(1, 0.5))] {
        session.execute_all(change.as_slice()).unwrap();
        fs::write(&file, &text).unwrap();
        fs::File::options().write(true).open(&file).unwrap().set_modified(later).unwrap();
        look(&session);
        assert_eq!((session.came_back(), says_unsaved(&session)), (None, Some(change.is_some())));
    }
    fs::write(&file, &text[..text.len() / 2]).unwrap();
    look(&session);
    assert_eq!(gains(&session), (0.5, 1.0), "nothing of it came in");
    fs::remove_file(&file).unwrap();
    look(&session);
    assert_eq!(gains(&session), (0.5, 1.0));
}

/// Another copy of `session`'s song, as a window has it.
fn window_of(session: &SessionHistory) -> SessionHistory {
    use sync::SharedDocument as _;
    let window = SessionHistory::new(crate::fresh_peer());
    let update = session.updates_since(window.version()).unwrap().unwrap();
    window.receive(vec![update]).unwrap();
    window
}

#[test]
fn a_window_goes_back_to_the_saved_file_and_to_what_was_here_as_the_song_does() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = saved(&folder);
    session.execute_all(&[gain(1, 0.5)]).unwrap();
    drop(session);
    let session = opened(&folder);
    let window = window_of(&session);
    let go = |session: &SessionHistory, window: &SessionHistory, to| {
        session.restore_window(to, By::default(), history::When(7), window, window).unwrap();
    };
    go(&session, &window, RestoreTo::SavedFile);
    assert_eq!(gains(&session), (1., 1.));
    assert_eq!(session.stands(), Some((Some(true), None)));

    session.execute_all(&[gain(1, 0.5)]).unwrap();
    drop(session);
    write_outside(&folder, "name Bass", "name Low");
    let session = opened(&folder);
    let back = session.came_back().expect("asked");
    assert!(back.is_a_question());
    let mine = RestoreTo::Step {
        revision: Revision(back.before.unwrap()),
    };
    go(&session, &window_of(&session), mine);
    assert_eq!(session.stands(), Some((Some(false), None)));
}

/// This older writer recorded the save point, without recording the exact texts.
#[test]
fn keep_mine_on_an_older_builds_song_survives_reopening_before_save() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = saved(&folder);
    session.flush();
    session.inner().folder.as_ref().unwrap().store.store().keep_write(-1).unwrap();
    session.execute_all(&[gain(1, 0.5)]).unwrap();
    write_outside(&folder, "name Bass", "name Bass, gain -6.0dB");
    look(&session);
    let other = session.came_back().unwrap().file_kept_as.unwrap();
    session.keep_mine().unwrap();
    drop(session);
    let again = opened(&folder);
    assert_eq!(gains(&again), (0.5, 1.0));
    assert_eq!(says_unsaved(&again), Some(true));
    assert!(!again.came_back().is_some_and(|said| said.is_a_question()));
    go_back(&again, RestoreTo::Version { name: other });
    assert_eq!(gains(&again), (1.0, 0.5));
}

#[test]
fn a_kill_while_an_outside_file_waits_keeps_both_edits() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    kill_at_choice(&folder, |path| {
        let session = written_over(path);
        assert!(session.came_back().unwrap().waiting);
        session.flush();
        session
    });
    let again = opened(&folder);
    assert_eq!(gains(&again), (0.5, 0.5));
    assert!(again.came_back().unwrap().is_a_question());
    assert!(fs::read_to_string(folder.join("Song.session")).unwrap().contains("gain -6.0dB"));
}

#[test]
fn a_second_outside_write_is_not_answered_by_the_first_choice() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = written_over(&folder);
    write_outside(&folder, "gain -6.0dB", "gain -12.0dB");
    assert!(session.keep_mine().is_err());
    assert!(session.take_both().is_err());
    assert_eq!(gains(&session), (0.5, 1.0));
    look(&session);
    session.take_both().unwrap();
    assert_eq!(gains(&session), (0.5, 0.25));
}

#[test]
fn a_kill_while_offering_an_older_history_leaves_the_newer_file_and_the_mix() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = saved(&folder);
    session.flush();
    session.inner().folder.as_ref().unwrap().store.store().keep_write(-1).unwrap();
    session.execute_all(&[gain(1, 0.5)]).unwrap();
    session.flush();
    drop(session);
    write_outside(&folder, "name Bass", "sparkle 3, name Bass");
    let file = folder.join("Song.session");
    let newer = fs::read(&file).unwrap();
    kill_at_choice(&folder, |path| {
        assert!(SessionHistory::new(2).open(path).is_err());
        let state = SessionHistory::readable_history(path).unwrap();
        assert_eq!(state.mixer.strip(TrackId(1)).gain, 0.5);
        state
    });
    assert_eq!(fs::read(file).unwrap(), newer);
    assert!(SessionHistory::new(3).open(&folder).is_err());
    let state = SessionHistory::readable_history(&folder).unwrap();
    assert_eq!(state.mixer.strip(TrackId(1)).gain, 0.5);
}

fn kill_at_choice<T>(folder: &Path, prepare: impl FnOnce(&Path) -> T) {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};
    const CHILD: &str = "SESSION_TEST_OUTSIDE_FOLDER";
    if let Some(path) = std::env::var_os(CHILD) {
        let _held = prepare(Path::new(&path));
        wait_for_kill();
    }
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", std::thread::current().name().unwrap(), "--nocapture"])
        .env(CHILD, folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let ready = BufReader::new(child.stdout.take().unwrap())
        .lines()
        .any(|line| line.unwrap().contains("waiting for the choice"));
    if ready {
        child.kill().unwrap();
    }
    let status = child.wait().unwrap();
    assert!(ready && !status.success(), "{status}");
}

#[test]
fn while_the_saved_file_is_read_the_old_mix_can_be_drawn_and_an_edit_wins() {
    let dir = tempfile::tempdir().unwrap();
    let session = saved(&dir.path().join("Song"));
    session.execute_all(&[gain(1, 0.5)]).unwrap();
    let window = window_of(&session);
    let live = session.clone();
    crate::disk::READING_SONG.set(Some(Box::new(move || {
        assert!(live.stands().is_some(), "the frame would have to wait for the song lock");
        assert_eq!(gains(&live), (0.5, 1.0));
        live.execute_all(&[gain(2, 0.25)]).unwrap();
    })));
    let result = session.restore_window(RestoreTo::SavedFile, By::default(), history::When(7), &window, &window);
    assert!(matches!(result, Err(history::HistoryError::NotRestorable { .. })));
    assert_eq!(gains(&session), (0.5, 0.25));
    assert_eq!(gains(&window), (0.5, 1.0));
}

fn wait_for_kill() -> ! {
    use std::io::Write as _;
    println!("waiting for the choice");
    std::io::stdout().flush().unwrap();
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).unwrap();
    panic!("the parent should kill this child");
}

#[test]
fn a_kill_reading_an_older_builds_saved_file_leaves_the_unsaved_mix() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = saved(&folder);
    session.flush();
    session.inner().folder.as_ref().unwrap().store.store().keep_write(-1).unwrap();
    session.execute_all(&[gain(1, 0.5)]).unwrap();
    session.flush();
    drop(session);
    let file = folder.join("Song.session");
    let original = fs::read(&file).unwrap();
    kill_at_choice(&folder, |path| {
        let session = opened(path);
        let window = window_of(&session);
        crate::disk::READING_SONG.set(Some(Box::new(|| wait_for_kill())));
        let result = session.restore_window(RestoreTo::SavedFile, By::default(), history::When(7), &window, &window);
        panic!("the read should have stopped: {result:?}");
    });
    assert_eq!(fs::read(file).unwrap(), original);
    let session = opened(&folder);
    assert_eq!(gains(&session), (0.5, 1.0));
    let window = window_of(&session);
    session
        .restore_window(RestoreTo::SavedFile, By::default(), history::When(7), &window, &window)
        .unwrap();
    assert_eq!(gains(&window), (1.0, 1.0));
    undo(&window);
    assert_eq!(gains(&window), (0.5, 1.0));
}

#[test]
fn a_second_write_during_the_read_is_not_marked_as_saved() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = saved(&folder);
    session.execute_all(&[gain(1, 0.5)]).unwrap();
    let window = window_of(&session);
    crate::disk::READING_SONG.set(Some(Box::new(move || {
        write_outside(&folder, "name Bass", "name Bass, gain -6.0dB")
    })));
    let result = session.restore_window(RestoreTo::SavedFile, By::default(), history::When(7), &window, &window);
    assert!(matches!(result, Err(history::HistoryError::NotRestorable { .. })));
    assert_eq!(gains(&session), (0.5, 1.0));
    assert_eq!(gains(&window), (0.5, 1.0));
    assert_eq!(session.is_saved(), Some(false));
}

#[test]
fn a_kill_right_after_a_revert_keeps_it_and_the_step_can_be_brought_back() {
    use project::Project as _;
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    kill_at_choice(&folder, |path| {
        let session = saved(path);
        session.execute_all(&[gain(1, 0.5)]).unwrap();
        let step = session.steps(0, 1).steps[0].step;
        session.execute_all(&[gain(2, 0.25)]).unwrap();
        let revert = project::RevertAction::RevertStep { step, keep_later: false };
        session.execute_all(&[revert.into()]).unwrap();
        session.flush();
        session
    });
    let again = opened(&folder);
    assert_eq!(gains(&again), (1.0, 0.25));
    // The revert is a step like any other, so it's reverted like any other.
    let step = again.steps(0, 1).steps[0].step;
    let back = project::RevertAction::RevertStep { step, keep_later: false };
    again.execute_all(&[back.into()]).unwrap();
    assert_eq!(gains(&again), (0.5, 0.25));
}
