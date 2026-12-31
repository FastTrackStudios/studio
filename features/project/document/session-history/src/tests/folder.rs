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
fn a_song_whose_drive_has_gone_isnt_opened_as_a_new_one() {
    let dir = tempfile::tempdir().unwrap();
    let songs = dir.path().join("Songs");
    let session = SessionHistory::new(1);
    assert!(session.open(&songs.join("River")).is_err());
    assert!(!songs.exists(), "nothing is made in its place");
    fs::create_dir(&songs).unwrap();
    assert_eq!(session.open(&songs.join("River")).unwrap(), Opened::New);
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

/// A song from a newer Session, or written by hand: the document doesn't
/// know an effect's settings, so it keeps one nobody here plays, through an
/// edit of the same effect, an undo and saves.
#[test]
fn an_effects_setting_nobody_here_knows_is_saved_as_the_file_had_it() {
    use effect_chains::{EffectsAction, Owner};
    use signal::{Block, ChainAction, MAIN};
    let on_drums = |action| -> ProjectAction {
        let owner = Owner::Track(TrackId(1));
        EffectsAction { owner, action }.into()
    };
    let mut limiter = Block::signal("10", "limiter");
    limiter.params = [("ceiling".into(), -3.0), ("from_the_future".into(), 0.123_456_789)].into();
    let add = ChainAction::AddBlock {
        layer: MAIN.into(),
        block: limiter,
        at: None,
    };
    let theirs = song().apply(&on_drums(add)).expect("their song has the effect");
    let written = session_text::to_text(&theirs);
    let setting = "from_the_future 0.123456789";
    assert!(written.contains(setting), "{written}");

    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    fs::create_dir_all(&folder).unwrap();
    let file = folder.join("Song.session");
    fs::write(&file, &written).unwrap();
    let session = SessionHistory::new(1);
    assert_eq!(session.open(&folder).unwrap(), Opened::Text);
    session.save().unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), written, "saved as it came");

    let ceiling = |value| {
        let changes = [("ceiling".into(), value)].into();
        on_drums(ChainAction::EditBlock {
            layer: MAIN.into(),
            block: "10".into(),
            changes,
            editor: None,
        })
    };
    session.execute_all(&[ceiling(-6.0)]).unwrap();
    session.save().unwrap();
    let edited = fs::read_to_string(&file).unwrap();
    assert!(edited.contains("ceiling -6") && edited.contains(setting), "{edited}");
    session.execute_all(&[undo()]).unwrap();
    session.save().unwrap();
    drop(session);

    // From the history, and from the file alone.
    let reopened = SessionHistory::new(2);
    assert_eq!(reopened.open(&folder).unwrap(), Opened::History);
    assert_eq!(reopened.state().effects, theirs.effects);
    let sent = session_text::from_text(&fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(sent.effects, theirs.effects);
}

#[test]
fn a_folder_renamed_and_sent_without_its_history_is_still_its_song() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song (1)");
    fs::create_dir_all(&folder).unwrap();
    let sent = folder.join("Song.session");
    fs::write(&sent, session_text::to_text(&song())).unwrap();
    assert!(matches!(
        SessionHistory::new(1).create(&folder),
        Err(SessionError::AlreadyASession { .. })
    ));
    let session = SessionHistory::new(1);
    assert_eq!(session.open(&folder).unwrap(), Opened::Text);
    assert_eq!(session.state(), song());
    session.execute_all(&[volume(1, 0.5)]).unwrap();
    let after = session.state();
    let saved = session.save().unwrap();
    assert_eq!(saved, sent, "in its own file");
    assert_eq!(fs::read_to_string(&sent).unwrap(), session_text::to_text(&after));
    let again = SessionHistory::new(2);
    assert_eq!(again.open(&folder).unwrap(), Opened::History);
    assert_eq!(again.state(), after);
    // Two of them, and none the folder's own: neither is guessed at.
    let other = dir.path().join("Other");
    fs::create_dir_all(&other).unwrap();
    for name in ["A.session", "B.session"] {
        fs::copy(&sent, other.join(name)).unwrap();
    }
    assert_eq!(SessionHistory::new(1).open(&other).unwrap(), Opened::New);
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

/// A change that couldn't be written, one written after it, and a third:
/// the file has all three, and what waited for the first is done only then.
#[test]
fn a_change_the_disk_refused_is_written_with_the_next_whatever_was_queued_between() {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    };
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = made(&folder);
    session.flush();
    // The writer held, so what follows is queued before any of it is done.
    let (go, wait) = mpsc::channel::<()>();
    {
        let mut inner = session.inner();
        let crate::Inner { doc, folder, .. } = &mut *inner;
        let folder = folder.as_mut().unwrap();
        folder.store.after(move || wait.recv().unwrap());
        // The first, as `Folder::keep` queues it, refused.
        doc.execute_all(&[volume(1, 0.5)]).unwrap();
        folder.last_append += 1;
        folder.kept = crate::Upto {
            append: folder.last_append,
            version: doc.version(),
        };
        let failed = folder.append_failed.clone();
        folder.store.write("a change", move |_| {
            failed.store(true, Ordering::Release);
            Err(crate::StoreError::Unwritten("the disk is full".into()))
        });
    }
    session.execute_all(&[volume(2, 0.25)]).unwrap();
    let done = Arc::new(AtomicBool::new(false));
    let told = done.clone();
    session.once_written(move || told.store(true, Ordering::Release));
    go.send(()).unwrap();
    session.flush();
    assert!(!done.load(Ordering::Acquire), "the first isn't on disk");
    // Saving writes what the file lacks first.
    session.save().unwrap();
    assert!(done.load(Ordering::Acquire));
    session.execute_all(&[volume(2, 0.75)]).unwrap();
    drop(session);
    let reopened = SessionHistory::new(1);
    reopened.open(&folder).unwrap();
    let mixer = reopened.state().mixer;
    assert_eq!((mixer.strip(TrackId(1)).gain, mixer.strip(TrackId(2)).gain), (0.5, 0.75));
}

#[test]
fn a_missing_drive_never_confirms_an_edit_and_saving_retries_when_it_returns() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let away = dir.path().join("Away");
    let session = made(&folder);
    session.save().unwrap();
    fs::rename(&folder, &away).unwrap();
    fs::create_dir(&folder).unwrap();
    session.execute_all(&[volume(1, 0.375)]).unwrap();
    let (written, wait) = std::sync::mpsc::channel();
    session.once_written(move || written.send(()).unwrap());
    session.flush();
    assert!(matches!(wait.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)));
    assert!(session.save().is_err());
    assert!(matches!(session.trouble(), std::task::Poll::Ready(Some(_))));
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
    fs::remove_dir(&folder).unwrap();
    session.flush();
    fs::rename(&away, &folder).unwrap();
    let _ = session.trouble();
    session.flush();
    wait.try_recv().unwrap();
    assert_eq!(session.trouble(), std::task::Poll::Ready(None));
    session.save().unwrap();
    let again = SessionHistory::new(2);
    again.open(&folder).unwrap();
    assert_eq!(again.state(), session.state());
}

#[test]
fn a_copied_song_plays_its_own_audio_even_when_the_original_is_online() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let copy = dir.path().join("Copy");
    fs::create_dir_all(folder.join("Media")).unwrap();
    let source = folder.join("Media/kick.wav");
    fs::write(&source, b"original").unwrap();
    let session = SessionHistory::new(1);
    session.create(&folder).unwrap();
    let mut kick = Item::new(ItemId(10), TrackId(1), "audio", 1.0, 2.0);
    kick.data.insert("source".into(), KindValue::Text(source.display().to_string()));
    let state = ProjectState::from_parts([Track::new(TrackId(1), "Drums")], [kick]);
    session.execute_all(&state.building_actions()).unwrap();
    session.save().unwrap();
    drop(session);
    fs::create_dir_all(copy.join("Media")).unwrap();
    for name in [HISTORY, "Song.session"] {
        fs::copy(folder.join(name), copy.join(name)).unwrap();
    }
    fs::write(copy.join("Media/kick.wav"), b"copy").unwrap();
    let again = SessionHistory::new(2);
    again.open(&copy).unwrap();
    let state = again.state();
    let source = audio_item::sources(state.items.all()).next().unwrap();
    assert_eq!(fs::read(copy.join(source)).unwrap(), b"copy");
    let saved = again.save().unwrap();
    assert!(!fs::read_to_string(saved).unwrap().contains(&folder.display().to_string()));
}

#[test]
fn reopening_checks_for_damage_and_outside_edits_with_one_saved_text_read() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = made(&folder);
    session.save().unwrap();
    session.execute_all(&[volume(1, 0.625)]).unwrap();
    let wanted = session.state();
    drop(session);

    let again = SessionHistory::new(2);
    crate::disk::SAVED_TEXT_READS.set(0);
    assert_eq!(again.open(&folder).unwrap(), Opened::History);
    assert_eq!(crate::disk::SAVED_TEXT_READS.get(), 1);
    assert_eq!(again.state(), wanted);
}

#[test]
fn torn_song_text_stays_in_place_until_a_person_chooses_what_to_open() {
    for left in [b"version 1\ntracks (".as_slice(), b"version 1\n", &[0xff, 0xfe], b""] {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Song");
        let session = made(&folder);
        let file = session.save().unwrap();
        session.execute_all(&[volume(1, 0.625)]).unwrap();
        let wanted = session.state();
        drop(session);
        let original = fs::read(&file).unwrap();
        fs::write(&file, left).unwrap();
        let again = SessionHistory::new(2);
        let error = again.open(&folder).unwrap_err();
        assert_eq!(error.read_failure(), Some(crate::ReadFailure::Damaged), "{error}");
        assert!(SessionHistory::has_readable_history(&file));
        assert_eq!(fs::read(&file).unwrap(), left);
        assert!(!folder.join("Song.session.changed-outside").exists());
        fs::write(&file, original).unwrap();
        again.open(&folder).unwrap();
        assert_eq!(again.state(), wanted);
    }
}

#[test]
fn torn_history_recovers_from_the_song_without_destroying_the_history() {
    for size in [100, 0, 4096] {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Song");
        let session = made(&folder);
        session.save().unwrap();
        let wanted = session.state();
        drop(session);
        let history = folder.join(HISTORY);
        let left = fs::read(&history).unwrap()[..size].to_owned();
        fs::write(&history, &left).unwrap();
        let again = SessionHistory::new(2);
        again.open(&folder).unwrap();
        assert_eq!(again.state(), wanted);
        assert!(again.take_recovery().unwrap().contains("Recovered"));
        assert!(again.take_recovery().is_none());
        assert_eq!(fs::read(folder.join(".session-history.changed-outside")).unwrap(), left);
        again.save().unwrap();
    }
}

#[test]
fn a_failed_commit_after_rename_keeps_both_versions_and_retry_works() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("Song.session");
    fs::write(&file, "first").unwrap();
    fs::write(file.with_extension("session.previous"), "older").unwrap();
    let seen = crate::disk::stamp(&file);
    let failed = crate::disk::publish(&file, "second", seen, || {
        Err(SessionError::File {
            path: "history".into(),
            why: std::io::ErrorKind::StorageFull.into(),
        })
    });
    let why = failed.unwrap_err().to_string();
    assert!(why.contains("previous-2"), "{why}");
    assert_eq!(fs::read_to_string(&file).unwrap(), "second");
    assert_eq!(fs::read_to_string(file.with_extension("session.previous")).unwrap(), "older");
    assert_eq!(fs::read_to_string(file.with_extension("session.previous-2")).unwrap(), "first");
    crate::disk::publish(&file, "third", crate::disk::stamp(&file), || Ok(()))
        .unwrap()
        .unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), "third");
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 3);
}
#[test]
fn a_damaged_last_history_update_keeps_unsaved_steps_before_it() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("Song");
    let song = made(&folder);
    song.save().unwrap();
    song.execute_all(&[volume(1, 0.375)]).unwrap();
    let wanted = song.state();
    drop(song);
    let store = crate::Store::open(&folder.join(HISTORY)).unwrap();
    store.append(b"incomplete update").unwrap();
    drop(store);
    let again = SessionHistory::new(2);
    again.open(&folder).unwrap();
    assert_eq!(again.state(), wanted);
    assert!(again.take_recovery().is_some());
    again.execute_all(&[volume(2, 0.625)]).unwrap();
    let latest = again.state();
    drop(again);
    let after = SessionHistory::new(3);
    after.open(&folder).unwrap();
    assert_eq!(after.state(), latest);
    assert!(after.take_recovery().is_none());
}

#[test]
fn a_refused_song_file_names_the_line_and_the_value_and_stays_in_place() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("Song");
    let song = made(&folder);
    song.save().unwrap();
    drop(song);
    let file = folder.join("Song.session");
    let text = fs::read_to_string(&file).unwrap();
    let line = text.lines().position(|line| line.trim_start().starts_with("{id 1, name ")).unwrap();
    let written = text.replacen("{id 1, name ", "{id 1, trim 30, name ", 1);
    assert_ne!(written, text);
    fs::write(&file, &written).unwrap();
    let again = SessionHistory::new(2);
    let said = again.open(&folder).unwrap_err().to_string();
    for part in ["Song.session", &format!("line {}", line + 1), "trim is 30 dB", "24 dB"] {
        assert!(said.contains(part), "{part}: {said}");
    }
    assert_eq!(fs::read_to_string(file).unwrap(), written);
}

#[test]
fn an_unreadable_snapshot_does_not_hide_the_newer_manual_save() {
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("Song");
    let song = made(&folder);
    song.execute_all(&[volume(2, 0.5)]).unwrap();
    song.save().unwrap();
    song.execute_all(&[volume(1, 0.25)]).unwrap();
    let expected = song.state();
    drop(song);
    let store = crate::Store::open(&folder.join(HISTORY)).unwrap();
    store
        .snapshot(store.last_save().unwrap().unwrap().upto, b"damaged snapshot")
        .unwrap();
    drop(store);
    let again = SessionHistory::new(2);
    again.open(&folder).unwrap();
    assert_eq!(again.state(), expected);
    assert!(again.take_recovery().is_some());
    assert!(folder.join(".session-history.changed-outside").is_file());
}

#[test]
fn an_initial_snapshot_leaves_a_newer_edit_after_it_and_replaces_no_other() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(HISTORY);
    let store = crate::store::Store::open(&path).unwrap();
    let mut source = loro_project::LoroProject::new(1);
    let initial = source.version();
    source.execute_all(&song().building_actions()).unwrap();
    store.append(&source.missing_from(&initial)).unwrap();
    let first = source.version();
    let stale = source.replay_snapshot().unwrap();
    source.execute_all(&[volume(1, 0.5)]).unwrap();
    store.append(&source.missing_from(&first)).unwrap();
    assert!(!store.cache_initial(3, stale.clone()).unwrap(), "more than there is");
    // Made of the first while the second was on its way.
    assert!(store.cache_initial(1, stale.clone()).unwrap());
    assert!(!store.cache_initial(2, source.replay_snapshot().unwrap()).unwrap());
    let saved = store.load().unwrap();
    assert_eq!(saved.updates.len(), 1, "the edit since is read after it");
    let restored = loro_project::LoroProject::restore(2, &saved.all()).unwrap();
    assert_eq!(restored.state(), source.state());
    store.snapshot(2, &source.replay_snapshot().unwrap()).unwrap();
    assert!(!store.cache_initial(2, stale).unwrap());
    let second = source.version();
    source.execute_all(&[volume(2, 0.25)]).unwrap();
    store.append(&source.missing_from(&second)).unwrap();
    let saved = store.load().unwrap();
    assert!(saved.snapshot.is_some());
    assert_eq!(saved.updates.len(), 1);
    let restored = loro_project::LoroProject::restore(2, &saved.all()).unwrap();
    assert_eq!(restored.state(), source.state());
    assert_eq!(restored.state_at(&first), source.state_at(&first));
    assert_eq!(store.update_count().unwrap(), 3);
}

/// A large song's first opening writes it a snapshot, which on a busy disk
/// took seconds: the song is there before that, and an edit made meanwhile
/// is kept.
#[test]
fn a_large_songs_first_snapshot_is_taken_once_the_song_is_open() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let made = made(&folder);
    let mut long = Item::new(ItemId(11), TrackId(1), "audio", 4.0, 2.0);
    // Not a run of one letter, which the document would pack small.
    long.notes = (0..300_000_u64)
        .map(|n| format!("{:x} ", n.wrapping_mul(0x9E37_79B9_7F4A_7C15)))
        .collect();
    made.execute_all(&[item::ItemAction::AddItem { item: long }.into()]).unwrap();
    drop(made);

    let session = SessionHistory::new(1);
    let told = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    session.on_change({
        let (shared, told) = (std::sync::Arc::downgrade(&session.shared), told.clone());
        move |_| {
            let shared = shared.upgrade().unwrap();
            told.lock().unwrap().push(SessionHistory { shared }.snapshot_in_file());
        }
    });
    session.open(&folder).unwrap();
    assert_eq!(told.lock().unwrap()[0], 0, "told of the song before its snapshot is written");
    session.execute_all(&[volume(1, 0.5)]).unwrap();
    let expected = session.state();
    let taken = session.first_snapshot_taken();
    assert!(taken > 0, "and it's written behind");
    assert!(taken < session.update_count().unwrap() as i64, "the edit since isn't in it");
    drop(session);

    let again = SessionHistory::new(1);
    again.open(&folder).unwrap();
    assert_eq!(again.state(), expected);
    assert_eq!(again.first_snapshot_taken(), taken, "one is enough");
}

#[test]
#[ignore = "set OPEN_COPY to a disposable session directory"]
fn time_opening_a_copy() {
    let path = std::env::var_os("OPEN_COPY").unwrap();
    let path = Path::new(&path);
    let session = SessionHistory::new(1);
    let start = std::time::Instant::now();
    let opened = session.open(path).unwrap();
    let state = session.state();
    eprintln!("open {opened:?} {:?}, {} items", start.elapsed(), state.items.all().len());
    session.flush();
    let store = crate::store::Store::open(&path.join(HISTORY)).unwrap();
    let mut reference = loro_project::LoroProject::new(2);
    let all = store.without_snapshot(store.last_update().unwrap()).unwrap().unwrap();
    reference.import_all(&all.updates).unwrap();
    assert!(state == reference.state());
    eprintln!(
        "verified against {} updates, snapshot at {}",
        all.updates.len(),
        store.last_snapshot().unwrap()
    );
}

#[test]
fn pending_choice_survives_a_folder_move_and_is_replayed_once() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let moved = dir.path().join("Copy");
    let session = made(&folder);
    let base = session.inner().doc.version();
    let target = session.state().apply_all(&[volume(1, 0.75)]).unwrap();
    crate::Pending::write(&folder, &base, &target).unwrap();
    drop(session);
    fs::rename(&folder, &moved).unwrap();
    let reopened = SessionHistory::new(2);
    reopened.open(&moved).unwrap();
    assert_eq!(reopened.state(), target);
    assert!(!moved.join(".session-pending").exists());
    let updates = reopened.update_count().unwrap();
    drop(reopened);
    let again = SessionHistory::new(3);
    again.open(&moved).unwrap();
    assert_eq!(again.state(), target);
    assert_eq!(again.update_count().unwrap(), updates);
}

#[test]
fn pending_choice_never_replaces_a_newer_edit_or_a_newer_choice() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = made(&folder);
    let base = session.inner().doc.version();
    let first = crate::Pending::write(&folder, &base, &session.state()).unwrap();
    let target = session.state().apply_all(&[volume(1, 0.75)]).unwrap();
    crate::Pending::write(&folder, &base, &target).unwrap();
    first.retire().unwrap();
    assert!(folder.join(".session-pending").exists());
    session.execute_all(&[volume(2, 0.4)]).unwrap();
    let edited = session.state();
    drop(session);
    let reopened = SessionHistory::new(2);
    reopened.open(&folder).unwrap();
    assert_eq!(reopened.state(), edited);
    assert!(reopened.take_recovery().unwrap().contains("changed"));
}

#[test]
fn pending_choice_with_a_short_write_is_absent() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = made(&folder);
    let base = session.inner().doc.version();
    let target = session.state().apply_all(&[volume(1, 0.75)]).unwrap();
    crate::Pending::write(&folder, &base, &target).unwrap();
    let path = folder.join(".session-pending");
    let bytes = fs::read(&path).unwrap();
    fs::write(path, &bytes[..bytes.len() - 1]).unwrap();
    let original = session.state();
    drop(session);
    let reopened = SessionHistory::new(2);
    reopened.open(&folder).unwrap();
    assert_eq!(reopened.state(), original);
    assert!(reopened.take_recovery().is_none());
}

#[test]
fn pending_choice_from_a_future_release_is_kept_aside() {
    use sha2::{Digest, Sha256};
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = made(&folder);
    let original = session.state();
    let path = folder.join(".session-pending");
    let payload = b"\x02future";
    let mut record = Sha256::digest(payload).to_vec();
    record.extend_from_slice(payload);
    fs::write(&path, &record).unwrap();
    drop(session);
    let reopened = SessionHistory::new(2);
    reopened.open(&folder).unwrap();
    assert_eq!(reopened.state(), original);
    assert!(reopened.take_recovery().unwrap().contains("cannot read"));
    assert!(!path.exists());
    let aside = fs::read_dir(&folder)
        .unwrap()
        .flatten()
        .find(|entry| entry.file_name().to_string_lossy().starts_with(".session-pending.aside."))
        .unwrap();
    assert_eq!(fs::read(aside.path()).unwrap(), record);
}

#[test]
fn pending_choice_can_name_a_written_side_without_rewriting_the_song() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = made(&folder);
    let target = session.state();
    let old = sync::Version(session.inner().doc.version());
    session.execute_all(&[volume(2, 0.3)]).unwrap();
    let base = sync::Version(session.inner().doc.version());
    // A simultaneous import owns the document for the whole write.
    let importing = session.inner();
    let _record = session.remember_pending(&base, &target, Some(&old)).unwrap().unwrap();
    drop(importing);
    assert!(fs::metadata(folder.join(".session-pending")).unwrap().len() < 1024);
    drop(session);
    let reopened = SessionHistory::new(2);
    reopened.open(&folder).unwrap();
    assert_eq!(reopened.state(), target);
    assert!(!folder.join(".session-pending").exists());
}

#[test]
fn pending_choice_cannot_overwrite_a_peers_update() {
    use sync::SharedDocument as _;
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = made(&folder);
    let mut peer = session.inner().doc.for_window(27).unwrap();
    let base = peer.version();
    let proposed = session.state().apply_all(&[volume(1, 0.75)]).unwrap();
    let update = peer.execute_all(&[volume(2, 0.4)]).unwrap();
    session.receive(vec![sync::Update(update)]).unwrap();
    // The worker got its turn after the peer's edit reached the song.
    crate::Pending::write(&folder, &base, &proposed).unwrap();
    drop(session);
    let reopened = SessionHistory::new(2);
    reopened.open(&folder).unwrap();
    assert_eq!(reopened.state(), peer.state());
    assert!(reopened.take_recovery().unwrap().contains("changed"));
    assert!(!folder.join(".session-pending").exists());
}

#[test]
fn stalled_history_accepts_a_burst_and_reopens_the_snapshot_and_tail() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = made(&folder);
    let before = session.update_count().unwrap();
    let (release, wait) = std::sync::mpsc::channel();
    session.inner().folder.as_ref().unwrap().store.after(move || {
        let _ = wait.recv();
    });
    for i in 0..80 {
        session.execute_all(&[volume(1, 0.1 + f64::from(i) / 100.0)]).unwrap();
    }
    assert!(session.saving_for().is_some());
    let (sent, received) = std::sync::mpsc::channel();
    session.once_written(move || sent.send(()).unwrap());
    assert!(received.try_recv().is_err());
    release.send(()).unwrap();
    session.flush();
    received.try_recv().unwrap();
    assert!(session.saving_for().is_none());
    assert_eq!(session.update_count().unwrap(), before + 80);
    let reopened = SessionHistory::new(1);
    reopened.open(&folder).unwrap();
    assert_eq!(reopened.state(), session.state());
}

#[test]
fn a_save_point_does_not_claim_an_edit_queued_during_the_save() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = made(&folder);
    let before = session.update_count().unwrap();
    let (release, wait) = std::sync::mpsc::channel();
    session.inner().folder.as_ref().unwrap().store.after(move || {
        let _ = wait.recv();
    });
    session.execute_all(&[volume(1, 0.25)]).unwrap();
    let text = session_text::to_text(&session.state());
    let state = session.state();
    let result = session.inner().folder.as_mut().unwrap().queue_save(Some(state));
    session.execute_all(&[volume(2, 0.5)]).unwrap();
    assert!(result.try_recv().is_err());
    release.send(()).unwrap();
    assert!(result.recv().unwrap().unwrap().is_some());
    session.flush();
    assert_eq!(session.last_save().unwrap().unwrap().upto, before + 1);
    assert_eq!(fs::read_to_string(folder.join("Song.session")).unwrap(), text);
    let reopened = SessionHistory::new(1);
    reopened.open(&folder).unwrap();
    assert_eq!(reopened.state(), session.state());
}

#[test]
fn folding_a_long_stall_preserves_every_change_and_the_undo_stack() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = made(&folder);
    session.flush();
    let (release, wait) = std::sync::mpsc::channel();
    session.inner().folder.as_ref().unwrap().store.after(move || {
        let _ = wait.recv();
    });
    for i in 0..260 {
        session.execute_all(&[volume(1, f64::from(i) / 300.0)]).unwrap();
    }
    session.execute_all(&[undo()]).unwrap();
    assert_eq!(session.state().mixer.strip(TrackId(1)).gain, 258.0 / 300.0);
    release.send(()).unwrap();
    session.flush();
    let reopened = SessionHistory::new(1);
    reopened.open(&folder).unwrap();
    assert_eq!(reopened.state(), session.state());
}

#[test]
fn shutdown_never_places_an_emergency_record_on_the_failing_volume() {
    let dir = tempfile::tempdir().unwrap();
    let session = made(&dir.path().join("Song"));
    session.flush();
    assert!(session.safe_to_close());
    assert!(session.emergency_record(dir.path(), None).is_err());
    assert!(!dir.path().join(".session-pending").exists());
}

#[cfg(unix)]
#[test]
fn shutdown_record_recovers_the_visible_choice_at_the_confirmed_base() {
    let dir = tempfile::tempdir().unwrap();
    let song = dir.path().join("Song");
    let session = made(&song);
    session.flush();
    let target = session.state().apply_all(&[volume(1, 0.625)]).unwrap();
    // Simulate a spare volume without requiring two drives in the test.
    session.inner().folder.as_mut().unwrap().file = Some((u64::MAX, 0));
    let base = session.inner().doc.version();
    session.emergency_record(dir.path(), Some((&base, &target))).unwrap();
    drop(session);
    fs::rename(dir.path().join(".session-pending"), song.join(".session-pending")).unwrap();
    let opened = SessionHistory::new(5);
    opened.open(&song).unwrap();
    assert_eq!(opened.state(), target);
    assert!(!song.join(".session-pending").exists());
}

/// The song as an app of another layout left it in `folder`: its history and
/// its text.
fn left_by_a_newer_app(folder: &std::path::Path, writes_from: i64, reads_from: i64) -> String {
    let session = SessionHistory::new(crate::fresh_peer());
    session.create(folder).unwrap();
    let track = track::Track::new(track::TrackId(1), "Kick");
    project::Project::execute(&session, track::TrackAction::AddTrack { track }.into()).unwrap();
    let file = session.save().unwrap();
    session.finish();
    drop(session);
    let store = crate::Store::open(&folder.join(HISTORY)).unwrap();
    let mut song = loro_project::LoroProject::restore(crate::fresh_peer(), &store.load().unwrap().all()).unwrap();
    let before = song.version();
    song.require(writes_from, reads_from);
    store.append(&song.missing_from(&before)).unwrap();
    std::fs::read_to_string(file).unwrap()
}

#[test]
fn a_song_a_newer_app_upgraded_opens_to_be_heard_and_is_never_written_over() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let next = loro_project::SCHEMA + 1;
    let text = left_by_a_newer_app(&folder, next, 1);
    let session = SessionHistory::new(crate::fresh_peer());
    session.open(&folder).expect("it opens");
    assert_eq!(session.state().tracks.all()[0].name, "Kick");
    let track = track::Track::new(track::TrackId(2), "Snare");
    let refused = project::Project::execute(&session, track::TrackAction::AddTrack { track }.into());
    assert_eq!(refused, Err(project::ProjectRefusal::SchemaTooNew { needs: next }.into()));
    let refused = session.save().expect_err("not written over");
    assert!(matches!(refused, crate::SessionError::TooNew { .. }), "{refused}");
    assert_eq!(std::fs::read_to_string(crate::song_file(&folder)).unwrap(), text);

    let folder = dir.path().join("Later");
    left_by_a_newer_app(&folder, next, next);
    let session = SessionHistory::new(crate::fresh_peer());
    let refused = session.open(&folder).expect_err("it can't be read");
    assert_eq!(refused.read_failure(), Some(crate::ReadFailure::Newer), "{refused}");
}
