//! What was done stays done: a text somebody else wrote, a save cut short,
//! a file already there. None of them take back a step made here.

use std::{fs, path::Path};

use mixer::MixerAction;
use project::{ProjectAction, ProjectState};
use project_file::{ProjectFileAction, ProjectFileError, ProjectFiles as _, When};
use track::{Track, TrackAction, TrackId};

use crate::{HISTORY, Opened, SessionHistory};

fn add(id: u64, name: &str) -> ProjectAction {
    TrackAction::AddTrack {
        track: Track::new(TrackId(id), name),
    }
    .into()
}

fn volume(track: u64, gain: f64) -> ProjectAction {
    MixerAction::SetVolume {
        id: TrackId(track).into(),
        gain,
    }
    .into()
}

fn names(state: &ProjectState) -> Vec<String> {
    state.tracks.all().iter().map(|track| track.name.clone()).collect()
}

/// A saved song of two tracks, open.
fn saved(folder: &Path) -> SessionHistory {
    let session = SessionHistory::new(1);
    session.create(folder).unwrap();
    session.execute_all(&[add(1, "Drums"), add(2, "Bass")]).unwrap();
    session.save().unwrap();
    session
}

fn rename_outside(folder: &Path, from: &str, to: &str) {
    let file = folder.join("Song.session");
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.contains(from));
    fs::write(&file, text.replace(from, to)).unwrap();
}

#[test]
fn a_text_changed_outside_keeps_the_steps_made_here_since_the_save() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = saved(&folder);
    // Not saved: only the history has them. The app ends.
    session.execute_all(&[volume(2, 0.25), add(3, "Keys")]).unwrap();
    drop(session);
    rename_outside(&folder, "Drums", "Kit");

    let again = SessionHistory::new(2);
    assert!(matches!(again.open(&folder).unwrap(), Opened::HistoryAndText { .. }));
    assert_eq!(names(&again.state()), ["Kit", "Bass", "Keys"], "the rename came in, the new track stayed");
    assert_eq!(again.state().mixer.strip(TrackId(2)).gain, 0.25);
    // A second change outside, still nothing saved here.
    drop(again);
    rename_outside(&folder, "Bass", "Low");
    let third = SessionHistory::new(3);
    third.open(&folder).unwrap();
    assert_eq!(names(&third.state()), ["Kit", "Low", "Keys"]);
    assert_eq!(third.state().mixer.strip(TrackId(2)).gain, 0.25);
    drop(third);
    assert_eq!(SessionHistory::new(4).open(&folder).unwrap(), Opened::History, "taken in once");
}

#[test]
fn a_save_takes_in_what_was_written_outside_while_the_song_was_open() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = saved(&folder);
    session.execute_all(&[add(3, "Keys")]).unwrap();
    rename_outside(&folder, "Drums", "Percussion");
    session.save().unwrap();
    assert_eq!(names(&session.state()), ["Percussion", "Bass", "Keys"]);
    let text = fs::read_to_string(folder.join("Song.session")).unwrap();
    assert!(text.contains("Percussion") && text.contains("Keys"), "{text}");
}

#[test]
fn a_text_that_doesnt_read_is_kept_beside_the_song_a_save_writes() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = saved(&folder);
    let file = folder.join("Song.session");
    fs::write(&file, "version 1\ntracks (\n    {id 1, nmae Drums}\n)\n").unwrap();
    session.save().unwrap();
    assert_eq!(names(&session.state()), ["Drums", "Bass"]);
    assert!(fs::read_to_string(&file).unwrap().contains("Bass"));
    let aside = fs::read_to_string(folder.join("Song.session.changed-outside")).unwrap();
    assert!(aside.contains("nmae"));
}

/// The show's file is written and the song's text isn't: what's on disk is
/// the show of this save beside the song of the one before.
#[test]
fn a_save_cut_short_between_the_show_and_the_song_takes_nothing_back() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = saved(&folder);
    session.choose_light_show("Main").unwrap();
    let show = folder.join("Ignition").join("Main.ignition");
    let before = fs::read_to_string(&show).unwrap();
    session
        .execute_all(&[
            add(3, "Keys"),
            show::ShowAction::RenameShow { name: "Warm".into() }.into(),
        ])
        .unwrap();
    // The song's text can't be written: a folder is where it's put together.
    let blocked = folder.join(".Song.session.partial");
    fs::create_dir(&blocked).unwrap();
    session.save().unwrap_err();
    assert_ne!(fs::read_to_string(&show).unwrap(), before, "the show's file is the new one");
    let state = session.state();
    drop(session);
    fs::remove_dir(&blocked).unwrap();

    let again = SessionHistory::new(2);
    assert_eq!(again.open(&folder).unwrap(), Opened::History);
    assert_eq!(again.state(), state);
    assert_eq!(names(&again.state()), ["Drums", "Bass", "Keys"]);
}

#[test]
fn an_emptied_text_opens_as_the_history_has_it() {
    for left in ["", "\0\0\0\0"] {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Song");
        drop(saved(&folder));
        fs::write(folder.join("Song.session"), left).unwrap();
        let again = SessionHistory::new(2);
        assert_eq!(again.open(&folder).unwrap(), Opened::History);
        assert_eq!(names(&again.state()), ["Drums", "Bass"]);
        again.save().unwrap();
        assert!(fs::read_to_string(folder.join("Song.session")).unwrap().contains("Bass"));
    }
}

#[test]
fn a_song_saved_by_name_and_changed_outside_since_opens_with_the_change() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    drop(saved(&folder));
    let session = SessionHistory::new(2);
    let song = session.song(&folder).unwrap().unwrap();
    song.execute_all(&[add(3, "Keys")]).unwrap();
    song.save().unwrap();
    drop(song);
    rename_outside(&folder, "Drums", "Percussion");
    session.open(&folder).unwrap();
    assert_eq!(names(&session.state()), ["Percussion", "Bass", "Keys"]);
}

#[test]
fn a_save_elsewhere_never_goes_over_another_song() {
    let dir = tempfile::tempdir().unwrap();
    let theirs = dir.path().join("Theirs");
    fs::create_dir(&theirs).unwrap();
    let file = theirs.join("Theirs.session");
    fs::write(&file, "version 1\n").unwrap();
    let save_to = |to: &Path| ProjectFileAction::SaveSession {
        to: Some(to.display().to_string()),
    };
    let refused = |session: &SessionHistory, to: &Path| {
        assert!(matches!(session.run(save_to(to), When(1)), Err(ProjectFileError::AlreadyThere { .. })));
        assert_eq!(fs::read_to_string(&file).unwrap(), "version 1\n");
    };
    refused(&saved(&dir.path().join("Song")), &file);
    // An untitled song's first save, into a folder with only a text.
    let untitled = SessionHistory::new(2);
    untitled.execute_all(&[add(1, "Drums")]).unwrap();
    untitled
        .run(ProjectFileAction::NewSession(project_file::NewSong::default()), When(1))
        .unwrap();
    refused(&untitled, &theirs);
    assert!(!theirs.join(HISTORY).exists());
}
