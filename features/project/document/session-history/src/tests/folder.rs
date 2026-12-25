//! A session folder: every step kept as it happens, the text written on
//! save, and the four ways a folder opens.

use std::{fs, path::Path};

use crate::{HISTORY, Opened, SNAPSHOT_EVERY, SessionError, SessionHistory, hash_of};
use item::{Item, ItemId, KindValue};
use mixer::MixerAction;
use project::{HistoryAction, ProjectAction, ProjectState};
use track::{Track, TrackId};

fn song() -> ProjectState {
    let mut kick = Item::new(ItemId(10), TrackId(1), "audio", 1.0, 2.0);
    kick.data.insert("source".into(), KindValue::Text("kick.wav".into()));
    ProjectState::from_parts([Track::new(TrackId(1), "Drums"), Track::new(TrackId(2), "Bass")], [kick])
}

fn volume(track: u64, gain: f64) -> ProjectAction {
    MixerAction::SetVolume {
        id: TrackId(track).into(),
        gain,
    }
    .into()
}

fn undo() -> ProjectAction {
    ProjectAction::History(HistoryAction::Undo)
}

/// A session made in `folder`, with the song in it.
fn made(folder: &Path) -> SessionHistory {
    let session = SessionHistory::new(1);
    assert_eq!(session.create(folder).unwrap(), Opened::New);
    session.execute_all(&song().building_actions()).unwrap();
    session
}

#[test]
fn every_step_is_kept_as_it_happens() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = made(&folder);
    assert!(folder.join(HISTORY).exists());
    let before = session.update_count().unwrap();
    session.execute_all(&[volume(1, 0.5)]).unwrap();
    session.execute_all(&[undo()]).unwrap();
    session.execute_all(&[volume(2, 0.25)]).unwrap();
    assert_eq!(
        session.update_count().unwrap(),
        before + 3,
        "an edit, an undo and an edit, each appended"
    );
    // Never saved: the history alone has it.
    let reopened = SessionHistory::new(1);
    assert_eq!(reopened.open(&folder).unwrap(), Opened::History);
    assert_eq!(reopened.state(), session.state());
    assert_eq!(reopened.state().mixer.strip(TrackId(2)).gain, 0.25);
    assert_eq!(reopened.state().mixer.strip(TrackId(1)).gain, 1.0);
}

#[test]
fn saving_writes_the_text_and_a_save_point() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = made(&folder);
    let file = session.save().unwrap();
    assert_eq!(file, folder.join("Song.session"));
    let text = fs::read_to_string(&file).unwrap();
    assert_eq!(text, session_text::to_text(&song()));
    let save = session.last_save().unwrap().unwrap();
    assert_eq!(save.hash, hash_of(&text));
    assert_eq!(save.upto, session.update_count().unwrap());
    // Opened again: the text is the last save's, so the history is all.
    let reopened = SessionHistory::new(1);
    assert_eq!(reopened.open(&folder).unwrap(), Opened::History);
    assert_eq!(reopened.state(), song());
}

#[test]
fn a_text_edited_since_the_save_is_imported_on_top_as_one_undo_step() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = made(&folder);
    let file = session.save().unwrap();
    let text = fs::read_to_string(&file).unwrap();
    fs::write(&file, text.replace("{id 2, name Bass}", "{id 2, name Bass, gain -6dB}")).unwrap();
    drop(session);

    let reopened = SessionHistory::new(1);
    assert_eq!(reopened.open(&folder).unwrap(), Opened::HistoryAndText { actions: 1 });
    assert_eq!(reopened.state().mixer.strip(TrackId(2)).gain, 10f64.powf(-6.0 / 20.0));
    // The import is a save point: opened again, nothing more is imported.
    assert_eq!(SessionHistory::new(1).open(&folder).unwrap(), Opened::History);
    reopened.execute_all(&[undo()]).unwrap();
    assert_eq!(reopened.state(), song(), "undo takes the whole import back");
}

#[test]
fn a_text_with_no_history_builds_one() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("Song.session"), session_text::to_text(&song())).unwrap();
    let session = SessionHistory::new(1);
    assert_eq!(session.open(&folder).unwrap(), Opened::Text);
    assert_eq!(session.state(), song());
    assert!(folder.join(HISTORY).exists());
    assert_eq!(SessionHistory::new(1).open(&folder).unwrap(), Opened::History);
    session.execute_all(&[undo()]).unwrap();
    assert_eq!(session.state(), ProjectState::default(), "the build is one step");
}

#[test]
fn neither_is_a_new_empty_session_and_making_one_over_a_session_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Empty");
    let session = SessionHistory::new(1);
    assert_eq!(session.open(&folder).unwrap(), Opened::New);
    assert_eq!(session.state(), ProjectState::default());
    assert!(matches!(
        SessionHistory::new(1).create(&folder),
        Err(SessionError::AlreadyASession { .. })
    ));
}

#[test]
fn importing_a_file_is_one_step_and_the_saved_file_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = made(&folder);
    let file = session.save().unwrap();
    assert_eq!(session.import(&file).unwrap(), 0);
    let edited = dir.path().join("edited.session");
    let text = fs::read_to_string(&file).unwrap();
    fs::write(&edited, text.replace("{id 1, name Drums}", "{id 1, name Kit, mute true}")).unwrap();
    assert_eq!(session.import(&edited).unwrap(), 2, "a rename and a mute");
    assert_eq!(session.state().tracks.get(TrackId(1)).unwrap().name, "Kit");
    session.execute_all(&[undo()]).unwrap();
    assert_eq!(session.state(), song());
}

#[test]
fn bad_text_on_open_is_refused_with_where() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("Song.session"), "version 1\ntracks (\n    {id 1, nmae Drums}\n)\n").unwrap();
    match SessionHistory::new(1).open(&folder) {
        Err(SessionError::Text { error, .. }) => assert_eq!((error.line, error.column), (3, 12), "{error}"),
        other => panic!("refused, with where: {other:?}"),
    }
}

#[test]
fn a_long_history_opens_from_its_snapshot_and_what_came_after() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = made(&folder);
    for n in 0..(SNAPSHOT_EVERY + 10) {
        session.execute_all(&[volume(1, (n % 4) as f64 / 4.0)]).unwrap();
    }
    // Written on the history's own thread: all of it on disk once flushed.
    session.flush();
    let reopened = SessionHistory::new(1);
    assert_eq!(reopened.open(&folder).unwrap(), Opened::History);
    assert_eq!(reopened.state(), session.state());
    // And edits go on after it, kept too.
    reopened.execute_all(&[volume(2, 0.5)]).unwrap();
    reopened.flush();
    let again = SessionHistory::new(1);
    again.open(&folder).unwrap();
    assert_eq!(again.state(), reopened.state());
}

#[test]
fn saving_with_no_folder_is_refused() {
    assert!(matches!(SessionHistory::new(1).save(), Err(SessionError::NoFolder)));
}

/// Every file in `folder`, with its bytes.
fn files_in(folder: &Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let mut files: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .map(|path| {
            let bytes = fs::read(&path).unwrap_or_default();
            (path, bytes)
        })
        .collect();
    files.sort();
    files
}

#[test]
fn a_song_old_studio_saved_is_never_opened_over() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("Store");
    fs::create_dir(&store).unwrap();
    fs::write(store.join("Store.session"), b"SQLite format 3\0 and the rest of its pages").unwrap();
    let pair = dir.path().join("Pair");
    fs::create_dir(&pair).unwrap();
    fs::write(pair.join("Pair.fts-session"), b"ARCHDOC\0").unwrap();
    for folder in [&store, &pair] {
        let before = files_in(folder);
        let session = SessionHistory::new(1);
        assert!(
            matches!(session.open(folder), Err(SessionError::OldStudio { .. })),
            "{}",
            folder.display()
        );
        assert!(matches!(
            session.create(folder),
            Err(SessionError::OldStudio { .. } | SessionError::AlreadyASession { .. })
        ));
        assert_eq!(files_in(folder), before, "nothing written in {}", folder.display());
        assert!(!folder.join(HISTORY).exists());
    }
}

/// An agent saving after every edit (the pilot saved after each
/// placement): the history keeps each edit's update and one snapshot, not
/// a whole document per save; what's on disk grows with the edits; and the
/// session reopens from it as it was, its text the same.
#[test]
fn saving_after_every_edit_keeps_the_history_the_size_of_the_edits() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = made(&folder);
    // A song of some size: 300 tracks.
    let tracks: Vec<ProjectAction> = (100..400)
        .map(|n| {
            track::TrackAction::AddTrack {
                track: Track::new(TrackId(n), format!("Track {n}")),
            }
            .into()
        })
        .collect();
    session.execute_all(&tracks).unwrap();
    session.save().unwrap();
    let (updates_before, _) = session.history_bytes().unwrap();
    let edits = 3 * SNAPSHOT_EVERY;
    for n in 0..edits {
        session.execute_all(&[volume(1, (n % 7) as f64 / 7.0)]).unwrap();
        session.save().unwrap();
    }
    let (updates, snapshots) = session.history_bytes().unwrap();
    let per_edit = (updates - updates_before) / edits as u64;
    assert!(per_edit < 2_000, "an edit's update is the size of the edit: {per_edit} bytes");
    assert!(
        snapshots > 0 && snapshots < 2 * updates,
        "one snapshot, the size of the document, not one a save: {snapshots} bytes of snapshots against {updates} of updates"
    );
    let on_disk: u64 = fs::read_dir(&folder)
        .unwrap()
        .map(|e| e.unwrap())
        .filter(|e| e.file_name().to_string_lossy().starts_with(HISTORY))
        .map(|e| e.metadata().unwrap().len())
        .sum();
    assert!(
        on_disk < 3 * (updates + snapshots) + 512 * 1024,
        "the file holds what's kept: {on_disk} bytes on disk for {} kept",
        updates + snapshots
    );
    // Reopened, as it was: from the history (the text unchanged), and its
    // text the same written again.
    let text = fs::read_to_string(folder.join("Song.session")).unwrap();
    let reopened = SessionHistory::new(1);
    assert_eq!(reopened.open(&folder).unwrap(), Opened::History);
    assert_eq!(reopened.state(), session.state());
    reopened.save().unwrap();
    assert_eq!(fs::read_to_string(folder.join("Song.session")).unwrap(), text);
}

/// While a group (a named step, a batch) is open, whoever follows the
/// project is told once, when it closes, not once a change: twenty edits
/// in a batch are one rebuild for the engine. Outside a group each change
/// is told as before.
#[test]
fn a_group_tells_its_followers_once_when_it_closes() {
    use project::Project as _;
    let dir = tempfile::tempdir().unwrap();
    let session = made(&dir.path().join("Song"));
    let told = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let last = std::sync::Arc::new(std::sync::Mutex::new(None::<ProjectState>));
    let (counting, keeping) = (told.clone(), last.clone());
    session.on_change(move |project| {
        counting.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        *keeping.lock().unwrap() = Some(project.clone());
    });
    let count = || told.load(std::sync::atomic::Ordering::SeqCst);
    session.execute_all(&[volume(1, 0.5)]).unwrap();
    assert_eq!(count(), 1);
    session.begin_group();
    for n in 0..20 {
        session.execute_all(&[volume(1, f64::from(n) / 20.0)]).unwrap();
    }
    assert_eq!(count(), 1, "held while the group is open");
    session.end_group();
    assert_eq!(count(), 2, "told once when it closes");
    assert_eq!(
        last.lock().unwrap().as_ref(),
        Some(&session.state()),
        "what's told is the project after the last edit"
    );
    // An empty group tells nothing.
    session.begin_group();
    session.end_group();
    assert_eq!(count(), 2);
}

/// Edits not saved, the text changed by something else meanwhile (lighting
/// copied into it, a sync): both are there when it's opened again.
#[test]
fn a_text_changed_elsewhere_takes_nothing_edited_here_away() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = made(&folder);
    let file = session.save().unwrap();
    let text = fs::read_to_string(&file).unwrap();
    session.execute_all(&[volume(1, 0.25)]).unwrap();
    drop(session);
    fs::write(&file, text.replace("{id 2, name Bass}", "{id 2, name Bass, gain -6dB}")).unwrap();
    let reopened = SessionHistory::new(1);
    assert_eq!(reopened.open(&folder).unwrap(), Opened::HistoryAndText { actions: 1 });
    let mixer = reopened.state().mixer;
    assert_eq!(mixer.strip(TrackId(1)).gain, 0.25, "the edit not saved");
    assert_eq!(mixer.strip(TrackId(2)).gain, 10f64.powf(-6.0 / 20.0), "the text's change");
    drop(reopened);
    // Changed there again before it is saved here.
    fs::write(&file, text.replace("{id 2, name Bass}", "{id 2, name Bass, gain -12dB}")).unwrap();
    let again = SessionHistory::new(1);
    again.open(&folder).unwrap();
    let mixer = again.state().mixer;
    assert_eq!(mixer.strip(TrackId(1)).gain, 0.25, "still there");
    assert_eq!(mixer.strip(TrackId(2)).gain, 10f64.powf(-12.0 / 20.0));
}

#[test]
fn saving_never_writes_over_what_something_else_changed_in_the_text() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = made(&folder);
    let file = session.save().unwrap();
    let text = fs::read_to_string(&file).unwrap();
    session.execute_all(&[volume(1, 0.25)]).unwrap();
    fs::write(&file, text.replace("{id 2, name Bass}", "{id 2, name Bass, gain -6dB}")).unwrap();
    session.save().unwrap();
    let saved = session_text::from_text(&fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(saved, session.state());
    assert_eq!(saved.mixer.strip(TrackId(1)).gain, 0.25);
    assert_eq!(saved.mixer.strip(TrackId(2)).gain, 10f64.powf(-6.0 / 20.0));
    // Something that isn't a song's text is kept beside it.
    fs::write(&file, "half a so").unwrap();
    session.save().unwrap();
    assert_eq!(
        session_text::from_text(&fs::read_to_string(&file).unwrap()).unwrap(),
        session.state()
    );
    let aside = files_in(&folder).into_iter().any(|(_, bytes)| bytes == b"half a so");
    assert!(aside, "what was there is still there");
}

/// The same new track's number given to two tracks: the text's is there, and
/// the song as it was edited here is a version to go back to.
#[test]
fn changes_that_cant_both_stand_leave_a_version_of_the_edits() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = made(&folder);
    let file = session.save().unwrap();
    let text = fs::read_to_string(&file).unwrap();
    let add = |name: &str| -> ProjectAction {
        track::TrackAction::AddTrack {
            track: Track::new(TrackId(9), name),
        }
        .into()
    };
    session.execute_all(&[add("Mine")]).unwrap();
    drop(session);
    let theirs = session_text::from_text(&text).unwrap().apply_all(&[add("Theirs")]).unwrap();
    fs::write(&file, session_text::to_text(&theirs)).unwrap();
    let reopened = SessionHistory::new(1);
    reopened.open(&folder).unwrap();
    assert_eq!(reopened.state(), theirs);
    drop(reopened);
    let store = crate::store::Store::open(&folder.join(HISTORY)).unwrap();
    let kept = store.checkpoints().unwrap();
    assert!(kept.iter().any(|version| version.text.contains("Mine")), "{kept:?}");
}

/// The same fader moved in both places.
#[test]
fn one_thing_changed_in_both_leaves_a_version_of_the_edits() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = made(&folder);
    let file = session.save().unwrap();
    let text = fs::read_to_string(&file).unwrap();
    session.execute_all(&[volume(2, 0.25)]).unwrap();
    let mine = session.state();
    drop(session);
    fs::write(&file, text.replace("{id 2, name Bass}", "{id 2, name Bass, gain -6dB}")).unwrap();
    let reopened = SessionHistory::new(1);
    reopened.open(&folder).unwrap();
    assert_eq!(reopened.state().mixer.strip(TrackId(2)).gain, 10f64.powf(-6.0 / 20.0));
    drop(reopened);
    let store = crate::store::Store::open(&folder.join(HISTORY)).unwrap();
    let kept = store.checkpoints().unwrap();
    assert!(kept.iter().any(|version| version.text == session_text::to_text(&mine)), "{kept:?}");
}

/// A computer that lost its power leaves a file just written empty.
#[test]
fn an_empty_text_beside_a_history_is_no_song_without_anything() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = made(&folder);
    let file = session.save().unwrap();
    drop(session);
    fs::write(&file, "").unwrap();
    let reopened = SessionHistory::new(1);
    assert_eq!(reopened.open(&folder).unwrap(), Opened::History);
    assert_eq!(reopened.state(), song());
    reopened.save().unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), session_text::to_text(&song()));
}

/// Pruning stopped between its steps (a full disk): the text is the song.
#[test]
fn a_history_left_with_nothing_in_it_is_made_again_from_the_text() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = made(&folder);
    session.save().unwrap();
    let saved = session.last_save().unwrap().unwrap();
    drop(session);
    fs::remove_file(folder.join(HISTORY)).unwrap();
    let store = crate::store::Store::open(&folder.join(HISTORY)).unwrap();
    store.save_point(0, &saved.hash, &saved.file, "").unwrap();
    drop(store);
    let reopened = SessionHistory::new(1);
    reopened.open(&folder).unwrap();
    assert_eq!(reopened.state(), song());
}

/// Another show picked: the one played till then keeps its lighting, with
/// what was changed in it, and the song names the new one.
#[test]
fn picking_another_light_show_leaves_the_one_before_as_it_was() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = made(&folder);
    session.choose_light_show("First").unwrap();
    let first = fs::read_to_string(folder.join("Ignition/First.ignition")).unwrap();
    let other = "not a show yet";
    session.choose_light_show("Second").unwrap();
    assert_eq!(
        session.light_shows().unwrap(),
        (Some("Second".into()), vec!["First".into(), "Second".into()])
    );
    assert_eq!(fs::read_to_string(folder.join("Ignition/First.ignition")).unwrap(), first);
    session.choose_light_show("First").unwrap();
    session.save().unwrap();
    assert_eq!(session.light_shows().unwrap().0.as_deref(), Some("First"));
    // Its file changed to something that doesn't read: still there after a save.
    fs::write(folder.join("Ignition/First.ignition"), other).unwrap();
    session.save().unwrap();
    let mut kept = files_in(&folder.join("Ignition")).into_iter();
    assert!(kept.any(|(_, bytes)| bytes == other.as_bytes()));
}

/// A newer app's song, with something this one doesn't know: said, and left
/// as it is.
#[test]
fn a_newer_apps_song_is_never_saved_without_what_it_has_more() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = made(&folder);
    let file = session.save().unwrap();
    let text = fs::read_to_string(&file).unwrap();
    let newer = text.replace("{id 2, name Bass}", "{id 2, name Bass, sparkle 3}");
    assert_ne!(newer, text);
    drop(session);
    fs::write(&file, &newer).unwrap();
    let store = crate::store::Store::open(&folder.join(HISTORY)).unwrap();
    store
        .save_point(store.last_update().unwrap(), &crate::hash_of(&newer), "Song.session", &newer)
        .unwrap();
    store.set_read_by("99.1.0").unwrap();
    drop(store);
    assert!(matches!(SessionHistory::new(1).open(&folder), Err(SessionError::Text { .. })));
    assert_eq!(fs::read_to_string(&file).unwrap(), newer);
}

/// The song and its show both changed elsewhere, and the show doesn't read:
/// both are still there after a save here.
#[test]
fn a_song_changed_with_a_show_that_doesnt_read_is_kept_too() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = made(&folder);
    session.choose_light_show("Club").unwrap();
    let file = session.save().unwrap();
    let theirs = fs::read_to_string(&file).unwrap().replace("name Bass", "name Tuba");
    fs::write(&file, &theirs).unwrap();
    fs::write(folder.join("Ignition/Club.ignition"), "half a sh").unwrap();
    session.save().unwrap();
    let kept = |folder: &std::path::Path, what: &str| files_in(folder).into_iter().any(|(_, bytes)| bytes == what.as_bytes());
    assert!(kept(&folder, &theirs) && kept(&folder.join("Ignition"), "half a sh"));
}
