//! What was done stays done: a text somebody else wrote, a save cut short,
//! a file already there. None of them take back a step made here.

use std::{fs, path::Path};

use item::{Item, ItemAction, ItemId};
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

fn prune() -> ProjectFileAction {
    ProjectFileAction::PruneCheckpoints {
        keep: Some(5),
        older_than_days: None,
        dry_run: false,
    }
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
    assert_eq!(
        names(&again.state()),
        ["Kit", "Bass", "Keys"],
        "the rename came in, the new track stayed"
    );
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

/// The chart is one text: read a second time against the save before the
/// first change, that change came in twice.
#[test]
fn a_second_change_outside_brings_in_only_itself() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = SessionHistory::new(1);
    session.create(&folder).unwrap();
    session
        .execute_all(&[
            add(1, "Drums"),
            song_chart::SongChartAction::SetChart { text: "VS one\n".into() }.into(),
        ])
        .unwrap();
    session.save().unwrap();
    session.execute_all(&[add(2, "Not saved")]).unwrap();
    drop(session);
    for (from, to) in [("VS one", "VS one two"), ("VS one two", "VS one two three")] {
        rename_outside(&folder, from, to);
        let again = SessionHistory::new(2);
        again.open(&folder).unwrap();
        assert_eq!(names(&again.state()), ["Drums", "Not saved"]);
        assert_eq!(again.state().chart.text.as_deref().map(str::trim_end), Some(to));
    }
}

/// The app ends as a change made outside is being taken in: before it's in
/// the history it's taken in on opening, after it it's not taken in again.
#[test]
fn a_change_outside_is_taken_in_once_wherever_the_app_ends() {
    let chart = |text: &str| -> ProjectAction { song_chart::SongChartAction::SetChart { text: text.into() }.into() };
    let shows = |session: &SessionHistory| session.state().chart.text.as_deref().map(str::trim_end).map(str::to_owned);
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = SessionHistory::new(1);
    session.create(&folder).unwrap();
    session.execute_all(&[add(1, "Drums"), chart("VS one\n")]).unwrap();
    session.save().unwrap();
    let saved = {
        let inner = session.inner();
        let store = inner.folder.as_ref().unwrap().store.store();
        store.writes().unwrap().pop().unwrap().1
    };
    session.execute_all(&[add(2, "Not saved")]).unwrap();
    session.flush();
    rename_outside(&folder, "VS one", "VS one two");
    // Noted, and the app ends: the history hasn't got it.
    let text = fs::read_to_string(folder.join("Song.session")).unwrap();
    let noted = {
        let inner = session.inner();
        let store = inner.folder.as_ref().unwrap().store.store();
        let noted = crate::store::Written {
            song: crate::hash_of(&text),
            text,
            show: None,
            after: Some(store.last_update().unwrap()),
        };
        store.put_write(&noted).unwrap();
        noted
    };
    drop(session);
    let again = SessionHistory::new(2);
    again.open(&folder).unwrap();
    assert_eq!(shows(&again).as_deref(), Some("VS one two"));
    // In the history, and the app ends before the save before it is let go of.
    {
        let inner = again.inner();
        let store = inner.folder.as_ref().unwrap().store.store();
        store.keep_write(-1).unwrap();
        store.put_write(&saved).unwrap();
        store.put_write(&noted).unwrap();
    }
    drop(again);
    rename_outside(&folder, "VS one two", "VS one two three");
    let third = SessionHistory::new(3);
    third.open(&folder).unwrap();
    assert_eq!(shows(&third).as_deref(), Some("VS one two three"));
    assert_eq!(names(&third.state()), ["Drums", "Not saved"]);
}

/// A history let go of can't be gone back in: what the text was made from
/// is kept beside it.
#[test]
fn a_change_outside_after_a_prune_keeps_the_steps_made_here_since_the_save() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = saved(&folder);
    session.execute_all(&[add(3, "Keys")]).unwrap();
    session.run(prune(), When(1)).unwrap();
    drop(session);
    rename_outside(&folder, "Drums", "Kit");
    let again = SessionHistory::new(2);
    again.open(&folder).unwrap();
    assert_eq!(names(&again.state()), ["Kit", "Bass", "Keys"]);
}

/// What a change outside was taken in as is still known after a prune.
#[test]
fn two_changes_outside_with_a_prune_between_keep_the_steps_made_here() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    drop(saved(&folder));
    rename_outside(&folder, "Drums", "Kit");
    let session = SessionHistory::new(2);
    session.open(&folder).unwrap();
    session.execute_all(&[add(3, "Keys")]).unwrap();
    session.run(prune(), When(1)).unwrap();
    drop(session);
    rename_outside(&folder, "Bass", "Low");
    let again = SessionHistory::new(3);
    again.open(&folder).unwrap();
    assert_eq!(names(&again.state()), ["Kit", "Low", "Keys"]);
}

/// A track written by hand has no number: read again after another change,
/// it's the one it was, with what was done on it here.
#[test]
fn a_track_written_by_hand_keeps_what_was_done_on_it() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    drop(saved(&folder));
    rename_outside(&folder, "tracks (\n", "tracks (\n    {name Vox}\n");
    let session = SessionHistory::new(2);
    session.open(&folder).unwrap();
    let vox = |session: &SessionHistory| {
        let state = session.state();
        let named: Vec<TrackId> = state
            .tracks
            .all()
            .iter()
            .filter(|track| track.name == "Vox")
            .map(|track| track.id)
            .collect();
        assert_eq!(named.len(), 1, "one of them");
        named[0]
    };
    session.execute_all(&[volume(vox(&session).0, 0.25)]).unwrap();
    drop(session);
    rename_outside(&folder, "Bass", "Low");
    let again = SessionHistory::new(3);
    again.open(&folder).unwrap();
    assert_eq!(again.state().mixer.strip(vox(&again)).gain, 0.25);
    assert!(names(&again.state()).contains(&"Low".to_owned()));
}

/// The song's history as `noted` and `saves` would have left it, the notes
/// of its files in place of those there are.
fn noted_as(session: &SessionHistory, noted: &[&crate::store::Written], saved: Option<(i64, &str)>) {
    session.flush();
    let inner = session.inner();
    let store = inner.folder.as_ref().unwrap().store.store();
    store.keep_write(-1).unwrap();
    for written in noted {
        store.put_write(written).unwrap();
    }
    if let Some((upto, text)) = saved {
        store.save_point(upto, &crate::hash_of(text), "Song.session").unwrap();
    }
}

/// The last text files noted.
fn last_noted(session: &SessionHistory) -> crate::store::Written {
    let inner = session.inner();
    let store = inner.folder.as_ref().unwrap().store.store();
    store.writes().unwrap().pop().unwrap().1
}

/// The chart is one text: read against the wrong save, what's in both comes
/// in twice.
#[test]
fn a_change_outside_is_read_against_the_save_its_file_is_of() {
    let chart = |text: &str| -> ProjectAction { song_chart::SongChartAction::SetChart { text: text.into() }.into() };
    let song = |folder: &Path| {
        let session = SessionHistory::new(1);
        session.create(folder).unwrap();
        session.execute_all(&[add(1, "Drums"), chart("VS one\n")]).unwrap();
        session.save().unwrap();
        session
    };
    let dir = tempfile::tempdir().unwrap();
    type Made = fn(&SessionHistory, &crate::store::Written);
    let ways: [(&str, Made); 3] = [
        // The app ended with the files there, and that not noted.
        ("Cut", |session, first| {
            let second = last_noted(session);
            noted_as(session, &[first, &second], Some((1, &first.text)));
        }),
        // Saved by a build that doesn't note its files, after one that did.
        ("Older", |session, first| noted_as(session, &[first], None)),
        // Saved by one just after a prune: as of nothing, it said.
        ("Pruned", |session, _| {
            let second = last_noted(session);
            session.run(prune(), When(1)).unwrap();
            noted_as(session, &[], Some((0, &second.text)));
        }),
    ];
    for (name, way) in ways {
        let folder = dir.path().join(name).join("Song");
        fs::create_dir(folder.parent().unwrap()).unwrap();
        let session = song(&folder);
        let first = last_noted(&session);
        session.execute_all(&[chart("VS one two\n")]).unwrap();
        session.save().unwrap();
        way(&session, &first);
        session.execute_all(&[add(2, "Not saved")]).unwrap();
        drop(session);
        rename_outside(&folder, "VS one two", "VS one two three");
        let again = SessionHistory::new(2);
        again.open(&folder).unwrap();
        assert_eq!(names(&again.state()), ["Drums", "Not saved"], "{name}");
        assert_eq!(
            again.state().chart.text.as_deref().map(str::trim_end),
            Some("VS one two three"),
            "{name}"
        );
    }
}

/// Saved by a build that noted only the joined text's hash.
#[test]
fn a_history_from_before_the_notes_keeps_its_unsaved_steps_too() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = saved(&folder);
    session.execute_all(&[add(3, "Keys")]).unwrap();
    session.flush();
    session.inner().folder.as_ref().unwrap().store.store().keep_write(-1).unwrap();
    drop(session);
    rename_outside(&folder, "Drums", "Kit");
    let again = SessionHistory::new(2);
    again.open(&folder).unwrap();
    assert_eq!(names(&again.state()), ["Kit", "Bass", "Keys"]);
}

/// Taken in once, a change is one step here: undo takes it back whole.
#[test]
fn a_change_merged_in_is_one_undo_step() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = saved(&folder);
    session.execute_all(&[add(3, "Keys")]).unwrap();
    let file = folder.join("Song.session");
    let text = fs::read_to_string(&file).unwrap();
    fs::write(&file, text.replace("Drums", "Kit").replace("Bass", "Low")).unwrap();
    session.save().unwrap();
    assert_eq!(names(&session.state()), ["Kit", "Low", "Keys"]);
    session
        .execute_all(&[ProjectAction::History(project::HistoryAction::Undo)])
        .unwrap();
    assert_eq!(names(&session.state()), ["Drums", "Bass", "Keys"]);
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
fn a_save_refuses_unreadable_text_in_place() {
    for bytes in [
        b"version 1\ntracks (\n    {id 1, nmae Drums}\n)\n".as_slice(),
        &[0xff, 0xfe, 0, 0xd8],
        b"",
        b"version 1\n",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Song");
        let session = saved(&folder);
        let file = folder.join("Song.session");
        fs::write(&file, bytes).unwrap();
        for _ in 0..2 {
            assert!(session.save().is_err());
            assert_eq!(names(&session.state()), ["Drums", "Bass"]);
            assert_eq!(fs::read(&file).unwrap(), bytes);
            assert!(!folder.join("Song.session.changed-outside").exists());
        }
    }
}

/// Written by somebody else just as a save was about to: it isn't gone over.
#[test]
fn a_text_written_since_it_was_seen_isnt_written_over() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Song.session");
    let ours = crate::disk::write_over(&file, "ours", None).unwrap().expect("not there before");
    assert_eq!(ours, crate::disk::stamp(&file), "stamped as it's written");
    fs::write(&file, "somebody else's").unwrap();
    assert_eq!(crate::disk::write_over(&file, "ours again", ours).unwrap(), None);
    assert_eq!(fs::read_to_string(&file).unwrap(), "somebody else's");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1, "nothing left beside it");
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
        .execute_all(&[add(3, "Keys"), show::ShowAction::RenameShow { name: "Warm".into() }.into()])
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
fn an_unknown_part_never_falls_back_to_a_previous_mix() {
    let chain = r#"signal-chains ({owner {track 1}, name "Vocal", lanes ({name "Main", blocks ({id "7", kind {signal "delay"}, phase "later"})})})"#;
    for part in [
        r#"envelopes ({id 1, target @address{holder {track 1}, parameter "future.on"}, points ((0 1))})"#.to_owned(),
        "master {future 1}".to_owned(),
        chain.to_owned(),
        chain.replace(r#"signal "delay""#, r#"future "delay""#).replace("later", "tone"),
        "effects ({id 7, chain @track(1), effect future:id})".to_owned(),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("River");
        fs::create_dir(&folder).unwrap();
        let file = folder.join("River.session");
        let future = format!("version 1\ntracks ({{id 1, name Vocal}})\n{part}\n");
        let check = |error: crate::SessionError| {
            let said = error.to_string();
            assert_eq!(error.read_failure(), Some(crate::ReadFailure::Newer), "{said}");
            assert!(
                said.contains("River.session") && said.contains("made with a newer Session"),
                "{said}"
            );
            assert_eq!(fs::read_to_string(&file).unwrap(), future);
            assert!(!folder.join("River.session.changed-outside").exists());
        };
        fs::write(&file, &future).unwrap();
        let reader = SessionHistory::new(2);
        check(reader.open(&file).unwrap_err());
        let request = ProjectFileAction::OpenSession {
            name: None,
            path: Some(file.display().to_string()),
        };
        let message = reader.run(request, When(1)).unwrap_err().to_string();
        assert!(
            message.contains("River.session") && message.contains("made with a newer Session"),
            "{message}"
        );
        assert!(!folder.join(crate::HISTORY).exists());
        fs::remove_file(&file).unwrap();
        let session = saved(&folder);
        let original = fs::read(&file).unwrap();
        fs::write(&file, &future).unwrap();
        check(session.save().unwrap_err());
        drop(session);
        check(reader.open(&folder).unwrap_err());
        assert!(SessionHistory::has_readable_history(&folder));
        fs::write(&file, original).unwrap();
        reader.open(&folder).unwrap();
        assert_eq!(names(&reader.state()), ["Drums", "Bass"]);
    }
}

#[test]
fn a_matching_save_from_the_same_release_still_needs_a_reader_that_knows_it() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = saved(&folder);
    let file = folder.join("Song.session");
    let text = fs::read_to_string(&file).unwrap().replace("name Bass", "name Bass, future 3");
    let written = crate::store::Written {
        song: crate::hash_of(&text),
        text: text.clone(),
        show: None,
        after: None,
    };
    noted_as(&session, &[&written], Some((1, &text)));
    drop(session);
    fs::write(&file, &text).unwrap();
    let error = SessionHistory::new(2).open(&folder).unwrap_err();
    assert_eq!(error.read_failure(), Some(crate::ReadFailure::Newer), "{error}");
    assert!(error.to_string().contains("future"));
    assert_eq!(fs::read_to_string(file).unwrap(), text);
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

/// Edited here while it isn't the song open, and written outside too: both
/// are in it, whichever way it's reached.
#[test]
fn a_song_kept_ready_and_edited_takes_in_a_change_outside() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    drop(saved(&folder));
    let session = SessionHistory::new(2);
    let song = session.song(&folder).unwrap().unwrap();
    song.execute_all(&[add(3, "Keys")]).unwrap();
    rename_outside(&folder, "Drums", "Percussion");
    let again = session.song(&folder).unwrap().unwrap();
    assert_eq!(names(&again.state()), ["Percussion", "Bass", "Keys"]);
    assert_eq!(names(&song.state()), names(&again.state()), "the same copy");
    rename_outside(&folder, "Bass", "Low");
    assert!(matches!(session.open(&folder).unwrap(), Opened::HistoryAndText { .. }));
    assert_eq!(names(&session.state()), ["Percussion", "Low", "Keys"]);
}

/// One whose text doesn't read isn't opened, and what was done in it stays.
#[test]
fn a_song_kept_ready_whose_text_doesnt_read_stays_ready() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    drop(saved(&folder));
    let session = SessionHistory::new(2);
    let song = session.song(&folder).unwrap().unwrap();
    song.execute_all(&[add(3, "Keys")]).unwrap();
    let file = folder.join("Song.session");
    fs::write(&file, "version 1\ntracks (\n    {id 1, nmae Drums}\n)\n").unwrap();
    assert!(session.open(&folder).is_err());
    assert_eq!(names(&session.prepared_state(&folder).unwrap()), ["Drums", "Bass", "Keys"]);
    assert!(session.open_in_a_set(&folder).is_err());
    assert_eq!(names(&session.prepared_state(&folder).unwrap()), ["Drums", "Bass", "Keys"]);
    assert!(fs::read_to_string(&file).unwrap().contains("nmae"), "left as it is");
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
        assert!(matches!(
            session.run(save_to(to), When(1)),
            Err(ProjectFileError::AlreadyThere { .. })
        ));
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
    // A copy, where a song that was never saved would write its text.
    let unsaved = dir.path().join("Unsaved");
    drop({
        let session = SessionHistory::new(3);
        session.create(&unsaved).unwrap();
        session
    });
    let copy = unsaved.join("Unsaved.session");
    assert!(matches!(
        saved(&dir.path().join("Other")).run(save_to(&copy), When(1)),
        Err(ProjectFileError::AlreadyThere { .. })
    ));
    assert!(!copy.exists());
}

/// Another show picked with changes to the lighting not saved: the one
/// played till then has them, and is as it was when it's picked again.
#[test]
fn another_show_picked_leaves_the_one_before_with_what_was_changed_in_it() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = saved(&folder);
    let named = |name: &str| -> [ProjectAction; 1] { [show::ShowAction::RenameShow { name: name.into() }.into()] };
    session.choose_light_show("Club").unwrap();
    session.choose_light_show("Theatre").unwrap();
    session.execute_all(&named("Dark")).unwrap();
    session.choose_light_show("Club").unwrap();
    session.execute_all(&named("Warm")).unwrap();
    session.choose_light_show("Theatre").unwrap();
    assert_eq!(session.state().show.name, "Dark");
    let club = fs::read_to_string(folder.join("Ignition/Club.ignition")).unwrap();
    assert!(club.contains("Warm"), "{club}");
    session.choose_light_show("Club").unwrap();
    assert_eq!(session.state().show.name, "Warm");
}

/// Saved by a newer app with something this one doesn't know: said, and left
/// as it is. This version's own songs open as ever.
#[test]
fn a_newer_apps_song_is_never_saved_without_what_it_has_more() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = saved(&folder);
    let file = folder.join("Song.session");
    let text = fs::read_to_string(&file).unwrap();
    let newer = text.replace("name Bass", "sparkle 3, name Bass");
    assert_ne!(newer, text);
    let written = crate::store::Written {
        song: crate::hash_of(&newer),
        text: newer.clone(),
        show: None,
        after: None,
    };
    noted_as(&session, &[&written], Some((1, &newer)));
    session
        .inner()
        .folder
        .as_ref()
        .unwrap()
        .store
        .store()
        .set_saved_by("99.1.0")
        .unwrap();
    drop(session);
    fs::write(&file, &newer).unwrap();
    assert!(matches!(
        SessionHistory::new(1).open(&folder),
        Err(crate::SessionError::Text { .. })
    ));
    assert_eq!(fs::read_to_string(&file).unwrap(), newer);

    let other = dir.path().join("Other");
    let session = saved(&other);
    session
        .inner()
        .folder
        .as_ref()
        .unwrap()
        .store
        .store()
        .set_saved_by("99.1.0")
        .unwrap();
    drop(session);
    assert_eq!(SessionHistory::new(1).open(&other).unwrap(), Opened::History);
}

#[test]
fn a_later_version_is_newer() {
    assert!(crate::newer("26.12.10", "26.12.9") && crate::newer("27.1.0", "26.12.9"));
    assert!(!crate::newer("26.12.9", "26.12.9") && !crate::newer("26.11.5", "26.12.0"));
}

/// A song's text from somebody else names its light show as a file of
/// another song: it isn't read, and never written.
#[test]
fn a_song_never_plays_or_writes_another_songs_light_show() {
    let dir = tempfile::tempdir().unwrap();
    let theirs = dir.path().join("Other/Ignition/Main.ignition");
    fs::create_dir_all(theirs.parent().unwrap()).unwrap();
    let show = session_text::to_text(&ProjectState::default());
    fs::write(&theirs, &show).unwrap();
    let folder = dir.path().join("Song");
    drop(saved(&folder));
    let file = folder.join("Song.session");
    let text = fs::read_to_string(&file).unwrap();
    fs::write(&file, session_text::light_show::choosing(&text, "../../Other/Ignition/Main")).unwrap();
    let session = SessionHistory::new(2);
    assert!(session.open(&folder).is_err());
    let _ = session.save(); // Nothing is open: whatever it says, nothing is written.
    assert_eq!(fs::read_to_string(&theirs).unwrap(), show);
    assert!(session_text::light_show::read_whole(&file).is_err());
}

#[test]
fn a_repeat_save_keeps_the_file_until_the_song_or_its_text_changes() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = saved(&folder);
    let file = folder.join("Song.session");
    // A hard link keeps the previous file alive across an atomic replace.
    let previous = dir.path().join("first");
    fs::hard_link(&file, &previous).unwrap();
    session.save().unwrap();
    rename_outside(&folder, "Bass", "Keys");
    assert_eq!(fs::read(&previous).unwrap(), fs::read(&file).unwrap());
    session.save().unwrap();
    assert_eq!(names(&session.state()), ["Drums", "Keys"]);
    session.execute_all(&[add(3, "Voice")]).unwrap();
    session.save().unwrap();
    assert!(fs::read_to_string(file).unwrap().contains("Voice"));
}

/// Two computers with the song in a folder something else keeps the same on
/// both: its text goes over after a save, each keeps its own history. What
/// either did to the mix or the arrangement is at the other at its next save
/// or opening, and what isn't saved yet stays.
#[test]
fn two_computers_on_a_synced_folder_have_each_others_work_after_a_save() {
    let dir = tempfile::tempdir().unwrap();
    let [desk, laptop] = ["desk", "laptop"].map(|name| dir.path().join(name).join("Song"));
    let goes_over = |from: &Path, to: &Path| {
        fs::create_dir_all(to).unwrap();
        fs::copy(from.join("Song.session"), to.join("Song.session")).unwrap();
    };
    let item = |id: u64, position: f64| -> ProjectAction {
        let item = Item::new(ItemId(id), TrackId(1), "midi", position, 4.0);
        ItemAction::AddItem { item }.into()
    };

    let at_desk = saved(&desk);
    goes_over(&desk, &laptop);
    let at_laptop = SessionHistory::new(2);
    at_laptop.open(&laptop).unwrap();
    assert_eq!(names(&at_laptop.state()), ["Drums", "Bass"]);

    at_desk.execute_all(&[volume(1, 0.5), item(10, 0.0)]).unwrap();
    at_desk.save().unwrap();
    goes_over(&desk, &laptop);
    at_laptop.execute_all(&[volume(2, 0.25), item(20, 8.0)]).unwrap();
    assert_eq!(at_laptop.state().mixer.strip(TrackId(1)).gain, 1.0, "not live: at its next save");
    at_laptop.save().unwrap();
    goes_over(&laptop, &desk);
    at_desk.execute_all(&[add(3, "Keys")]).unwrap();
    at_desk.save().unwrap();
    goes_over(&desk, &laptop);
    drop(at_laptop);
    let at_laptop = SessionHistory::new(3);
    at_laptop.open(&laptop).unwrap();

    for state in [at_desk.state(), at_laptop.state()] {
        assert_eq!(names(&state), ["Drums", "Bass", "Keys"]);
        assert_eq!([1, 2].map(|id| state.mixer.strip(TrackId(id)).gain), [0.5, 0.25]);
        assert_eq!(state.items.all().len(), 2);
    }
}
