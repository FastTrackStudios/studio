//! A song is saved in the file it was opened from, whatever its folder is
//! called, and one an earlier version saved beside it loses neither text.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::{Opened, SessionError, SessionHistory, copy_into, folder_for, is_locked, refuse_in_another_songs_folder, song_file};
use mixer::MixerAction;
use project::{ProjectAction, ProjectState};
use project_file::{ProjectFileAction, ProjectFileError, ProjectFiles as _, When};
use track::{Track, TrackId};

fn gain(gain: f64) -> ProjectAction {
    MixerAction::SetVolume {
        id: TrackId(1).into(),
        gain,
    }
    .into()
}

fn gain_of(state: &ProjectState) -> f64 {
    (state.mixer.strip(TrackId(1)).gain * 100.).round() / 100.
}

fn says(file: &Path) -> f64 {
    let text = fs::read_to_string(file).unwrap_or_else(|why| panic!("{}: {why}", file.display()));
    gain_of(&session_text::from_text(&text).unwrap())
}

/// A song's text at `file`, its fader at `at`, written an hour ago.
fn text_at(file: &Path, at: f64) -> PathBuf {
    let song = ProjectState::from_parts([Track::new(TrackId(1), "Drums")], []);
    let song = song.apply_all(&[gain(at)]).unwrap();
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, session_text::to_text(&song)).unwrap();
    let hour_ago = SystemTime::now() - Duration::from_secs(3600);
    fs::File::options().write(true).open(file).unwrap().set_modified(hour_ago).unwrap();
    file.to_path_buf()
}

/// The `.session` texts and copies of them in `folder`, and what each says.
fn texts(folder: &Path) -> Vec<(String, f64)> {
    let mut texts: Vec<(String, f64)> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| !path.file_name().unwrap().to_string_lossy().starts_with('.') && path.is_file())
        .map(|path| (path.file_name().unwrap().to_string_lossy().into_owned(), says(&path)))
        .collect();
    texts.sort_by(|one, other| one.0.cmp(&other.0));
    texts
}

fn opened(path: &Path) -> SessionHistory {
    let session = SessionHistory::new(1);
    session.open(path).unwrap();
    session.look_back();
    session
}

fn at(session: &SessionHistory) -> f64 {
    gain_of(&session.state())
}

/// Open `path`, turn the fader to `to`, save, and close. The file saved in.
fn worked(path: &Path, to: f64) -> PathBuf {
    let session = opened(path);
    session.execute_all(&[gain(to)]).unwrap();
    session.save().unwrap()
}

/// As the version before this did: the song opened from `file`, and saved in
/// a new text by its folder's name.
fn worked_by_an_older_version(file: &Path, to: f64) -> PathBuf {
    let folder = file.parent().unwrap();
    let session = opened(folder);
    {
        let mut inner = session.inner();
        let open = inner.folder.as_mut().unwrap();
        let own = crate::name_of(folder);
        open.text = format!("{own}.session").into();
        open.name = own;
        open.seen.song = None;
        open.store.store().set_meta("song_file", "").unwrap();
    }
    session.execute_all(&[gain(to)]).unwrap();
    session.save().unwrap()
}

#[test]
fn an_album_song_is_saved_in_its_own_file() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("River/Mix");
    let file = text_at(&folder.join("River.session"), 0.8);
    assert_eq!(song_file(&folder), file);
    // As the phone and File > Open do, by its name.
    let session = SessionHistory::new(1);
    let open = ProjectFileAction::OpenSession {
        name: None,
        path: Some(file.display().to_string()),
    };
    session.run(open, When(1)).unwrap();
    session.execute_all(&[gain(0.5)]).unwrap();
    assert_eq!(session.text_file(), Some(file.clone()));
    assert_eq!(session.save().unwrap(), file);
    drop(session);
    assert_eq!(texts(&folder), [("River.session".into(), 0.5)]);
    // And again, by its name and by its folder's.
    assert_eq!(worked(&file, 0.4), file);
    assert_eq!(worked(&folder, 0.3), file);
    assert_eq!(texts(&folder), [("River.session".into(), 0.3)]);
}

#[test]
fn every_shape_of_song_folder_keeps_its_one_file() {
    let dir = tempfile::tempdir().unwrap();
    for shape in ["Song/Song.session", "Song (1)/Song.session", "Album/Mix/Something else.session"] {
        let file = text_at(&dir.path().join(shape), 0.8);
        let folder = file.parent().unwrap();
        assert_eq!(worked(folder, 0.5), file, "{shape}");
        assert_eq!(worked(&file, 0.4), file, "{shape}");
        assert_eq!(
            texts(folder),
            [(file.file_name().unwrap().to_string_lossy().into_owned(), 0.4)],
            "{shape}"
        );
    }
    // Renamed with its history, before and after a copy is put in it.
    let folder = dir.path().join("Song");
    let renamed = dir.path().join("Better");
    fs::rename(&folder, &renamed).unwrap();
    fs::copy(renamed.join("Song.session"), renamed.join("Song copy.session")).unwrap();
    text_at(&renamed.join("Song copy.session"), 0.1);
    assert_eq!(worked(&renamed, 0.7), renamed.join("Song.session"));
    assert_eq!(texts(&renamed), [("Song copy.session".into(), 0.1), ("Song.session".into(), 0.7)]);
}

#[test]
fn of_several_texts_the_one_opened_by_its_name_is_the_song() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("shore");
    let first = text_at(&folder.join("Shore.session"), 0.8);
    let other = text_at(&folder.join("shore.trial.session"), 0.2);
    assert_eq!(at(&opened(&first)), 0.8);
    assert_eq!(worked(&first, 0.5), first);
    // By its folder it's the same song from then on.
    assert_eq!(worked(&folder, 0.4), first);
    assert_eq!(says(&other), 0.2);
    // The other is no part of it, and opening it never opens this one.
    let refused = SessionHistory::new(1).open(&other);
    assert!(matches!(refused, Err(SessionError::InAnotherSongsFolder { .. })), "{refused:?}");
    assert!(refuse_in_another_songs_folder(&other).is_err() && refuse_in_another_songs_folder(&first).is_ok());
}

#[test]
fn a_song_saved_beside_its_own_file_by_an_older_version_loses_neither() {
    for opens in ["River/Mix/River.session", "River/Mix", "River/Mix/Mix.session"] {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("River/Mix");
        let file = text_at(&folder.join("River.session"), 0.8);
        let beside = worked_by_an_older_version(&file, 0.5);
        assert_eq!(texts(&folder), [("Mix.session".into(), 0.5), ("River.session".into(), 0.8)]);
        // The work since is there, and it's said that the file hasn't it.
        let session = opened(&dir.path().join(opens));
        assert_eq!(at(&session), 0.5, "{opens}");
        let said = session.came_back().expect("said");
        assert!(said.unsaved.is_some() && said.outside.is_none(), "{opens}: {said:?}");
        assert_eq!(session.is_saved(), Some(false));
        assert_eq!(session.text_file(), Some(file.clone()));
        // Nothing's written until it's saved.
        assert_eq!(texts(&folder), [("Mix.session".into(), 0.5), ("River.session".into(), 0.8)]);
        assert_eq!(session.save().unwrap(), file);
        let kept = [
            ("Mix.session.older".into(), 0.5),
            ("River.session".into(), 0.5),
            ("River.session.older".into(), 0.8),
        ];
        assert_eq!(texts(&folder), kept, "{opens}");
        assert_eq!(session.is_saved(), Some(true));
        assert!(!beside.exists());
        drop(session);
        // An ordinary song from then on.
        let session = SessionHistory::new(1);
        assert_eq!(session.open(&file).unwrap(), Opened::History);
        session.look_back();
        assert_eq!((at(&session), session.came_back()), (0.5, None));
        session.save().unwrap();
        assert_eq!(texts(&folder), kept);
    }
}

#[test]
fn going_back_to_the_file_an_older_version_left_is_one_undoable_step() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("River/Mix");
    let file = text_at(&folder.join("River.session"), 0.8);
    worked_by_an_older_version(&file, 0.5);
    let session = opened(&file);
    use history::HistoryStore as _;
    session
        .apply(
            history::HistoryAction::RestoreHistory {
                to: history::RestoreTo::SavedFile,
            },
            history::By::default(),
            history::When(7),
        )
        .unwrap();
    assert_eq!((at(&session), session.is_saved()), (0.8, Some(true)));
    session
        .execute_all(&[ProjectAction::History(project::HistoryAction::Undo)])
        .unwrap();
    assert_eq!(at(&session), 0.5);
}

#[test]
fn the_own_file_written_since_an_older_version_saved_beside_it_is_asked_about() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("River/Mix");
    let file = text_at(&folder.join("River.session"), 0.8);
    worked_by_an_older_version(&file, 0.5);
    // Somewhere else, later.
    let text = fs::read_to_string(&file).unwrap().replace("Drums", "Kit");
    fs::write(&file, text).unwrap();
    let later = SystemTime::now() + Duration::from_secs(5);
    fs::File::options().write(true).open(&file).unwrap().set_modified(later).unwrap();
    let session = opened(&file);
    assert_eq!(session.state().tracks.get(TrackId(1)).unwrap().name, "Kit");
    assert!(session.came_back().is_some_and(|said| said.outside.is_some()));
    assert_eq!(session.save().unwrap(), file);
    assert!(folder.join("Mix.session.older").exists(), "{:?}", texts(&folder));
}

#[test]
fn a_backup_beside_the_song_is_never_taken_for_it() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let file = text_at(&folder.join("Song.session"), 0.8);
    // Made before Session ever opened it, with its date kept.
    let backup = text_at(&folder.join("Song backup.session"), 0.8);
    assert_eq!(worked(&folder, 0.5), file);
    assert_eq!(worked(&file, 0.4), file);
    assert_eq!(says(&backup), 0.8);
    assert!(SessionHistory::new(1).open(&backup).is_err());
}

#[test]
fn a_copy_is_saved_among_copies_and_never_beside_an_album_song() {
    let dir = tempfile::tempdir().unwrap();
    let file = text_at(&dir.path().join("River/Mix/River.session"), 0.8);
    let copies = dir.path().join("Copies");
    fs::create_dir_all(&copies).unwrap();
    let session = opened(&text_at(&dir.path().join("Song/Song.session"), 0.6));
    let save = |to: &Path| {
        let to = Some(to.display().to_string());
        session.run(ProjectFileAction::SaveSession { to }, When(1))
    };
    for name in ["one.session", "two.session", "three.session"] {
        save(&copies.join(name)).unwrap();
        assert_eq!(says(&copies.join(name)), 0.6);
    }
    let refused = save(&file.with_file_name("Mix.session"));
    assert!(matches!(refused, Err(ProjectFileError::InAnotherSongsFolder { .. })), "{refused:?}");
    assert!(matches!(save(&file), Err(ProjectFileError::AlreadyThere { .. })));
    assert_eq!(says(&file), 0.8);
    assert!(matches!(
        SessionHistory::new(1).create(file.parent().unwrap()),
        Err(SessionError::AlreadyASession { .. })
    ));
}

#[test]
fn a_damaged_history_is_recovered_from_the_songs_own_file() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("River/Mix");
    let file = text_at(&folder.join("River.session"), 0.8);
    assert_eq!(worked(&file, 0.5), file);
    let history = folder.join(crate::HISTORY);
    let _ = fs::remove_file(folder.join(".session-history-wal"));
    fs::write(&history, b"cut").unwrap();
    let session = opened(&file);
    assert_eq!(at(&session), 0.5);
    assert!(session.take_recovery().is_some());
    session.execute_all(&[gain(0.4)]).unwrap();
    assert_eq!(session.save().unwrap(), file);
    assert_eq!(says(&file), 0.4);
}

#[test]
fn a_history_from_somewhere_else_never_names_a_file_outside_its_folder() {
    let dir = tempfile::tempdir().unwrap();
    let file = text_at(&dir.path().join("Song/Song.session"), 0.8);
    let folder = file.parent().unwrap();
    let other = text_at(&dir.path().join("Other/Other.session"), 0.3);
    for name in ["../Other/Other.session", "/tmp/Other.session", ".profile", ""] {
        let session = opened(folder);
        session
            .inner()
            .folder
            .as_ref()
            .unwrap()
            .store
            .store()
            .set_meta("song_file", name)
            .unwrap();
        drop(session);
        assert_eq!(worked(folder, 0.5), file, "{name}");
    }
    assert_eq!(says(&other), 0.3);
}

#[test]
fn a_text_in_another_songs_folder_opens_as_its_own_beside_it_playing_the_same_files() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("River/Mix");
    let song = text_at(&folder.join("River.session"), 0.8);
    worked(&song, 0.5);
    let loud = text_at(&folder.join("Loud.session"), 0.2);
    let audio = |state: ProjectState| audio_item::sources(state.items.all()).map(str::to_owned).collect::<Vec<_>>();
    let text = fs::read_to_string(&loud).unwrap();
    let state = session_text::from_text(&text).unwrap();
    let item = audio_item::AudioItem::new("media/kick.wav").item(item::ItemId(1), TrackId(1), 0.0, 1.0);
    let state = state.apply_all(&[ProjectAction::Item(item::ItemAction::AddItem { item })]).unwrap();
    assert_eq!(audio(state.clone()), ["media/kick.wav"]);
    fs::write(&loud, session_text::to_text(&state)).unwrap();
    let before = fs::read(&loud).unwrap();

    let session = opened(&song);
    let refused = session.run(
        ProjectFileAction::OpenSession {
            name: None,
            path: Some(loud.display().to_string()),
        },
        When(1),
    );
    let Err(ProjectFileError::InAnotherSongsFolder { song: whose, .. }) = refused else {
        panic!("{refused:?}")
    };
    assert_eq!(whose, "River");
    let own = ProjectFileAction::OpenAsItsOwnSong {
        path: loud.display().to_string(),
    };
    let made = dir.path().join("River/Loud/Loud.session");
    let done = session.run(own.clone(), When(2)).unwrap();
    assert_eq!(
        done,
        project_file::FileDone::Saved {
            path: made.display().to_string()
        }
    );
    assert_eq!((at(&session), session.text_file()), (0.2, Some(made.clone())));
    let whole = folder.join("media/kick.wav").display().to_string();
    assert_eq!(audio(session.state()), [whole]);
    assert_eq!(fs::read(&loud).unwrap(), before, "left as it is");
    assert_eq!(says(&song), 0.5);
    // Again: another copy, never over the first; and never in a song's folder.
    assert_eq!(folder_for(&loud), dir.path().join("River/Loud 2"));
    assert!(matches!(copy_into(&loud, &folder), Err(SessionError::AlreadyASession { .. })));
    session.run(own, When(3)).unwrap();
    assert_eq!(session.text_file(), Some(dir.path().join("River/Loud 2/Loud 2.session")));
}

/// Take writing from `folder` and all in it, or give it back.
#[cfg(unix)]
fn lock(folder: &Path, locked: bool) {
    use std::os::unix::fs::PermissionsExt as _;
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            lock(&path, locked);
        } else {
            fs::set_permissions(&path, fs::Permissions::from_mode(if locked { 0o444 } else { 0o644 })).unwrap();
        }
    }
    fs::set_permissions(folder, fs::Permissions::from_mode(if locked { 0o555 } else { 0o755 })).unwrap();
}

/// A song on a locked disk can't be worked in there. A copy has all of it,
/// what was done since its last save too, and nothing there is touched.
#[cfg(unix)]
#[test]
fn a_song_in_a_locked_folder_is_copied_with_its_unsaved_work() {
    let dir = tempfile::tempdir().unwrap();
    let song = text_at(&dir.path().join("Backup/Harbour/Mix/Harbour.session"), 0.5);
    let folder = song.parent().unwrap();
    worked(&song, 0.6);
    let session = opened(&song);
    session.execute_all(&[gain(0.7)]).unwrap();
    session.flush();
    drop(session);
    assert!(!is_locked(folder));
    lock(folder, true);
    let there = || {
        let mut all: Vec<_> = fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()).collect();
        all.sort();
        all.into_iter()
            .map(|path| (fs::read(&path).unwrap_or_default(), path))
            .collect::<Vec<_>>()
    };
    let before = there();

    assert!(is_locked(folder));
    assert!(SessionHistory::new(1).open(&song).is_err());
    for (from, name) in [(song.as_path(), "Harbour"), (folder, "Harbour 2")] {
        let copy = copy_into(from, &dir.path().join("Songs").join(name)).unwrap();
        assert_eq!(copy, dir.path().join(format!("Songs/{name}/{name}.session")));
        assert_eq!(says(&copy), 0.7);
        assert_eq!(at(&opened(&copy)), 0.7);
        let around: Vec<_> = texts(copy.parent().unwrap());
        assert_eq!(around, [(format!("{name}.session"), 0.7)]);
        assert!(!copy.with_file_name(".session-copying").exists());
    }
    assert!(there() == before, "the locked folder was written in");
    lock(folder, false);
}
