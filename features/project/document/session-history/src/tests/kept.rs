//! What a session keeps beside its document: the history's steps and marks,
//! and the song's versions, checkpoints, backups and pruning.

use std::path::Path;

use crate::{SessionHistory, fresh_peer};
use history::{By, HistoryAction, HistoryAnswer, HistoryError, HistoryQuery, HistoryStore, Moment, NewStep, RestoreTo, Revision};
use project::{HistoryAction as Undo, ProjectAction, ProjectState};
use project_file::{FileDone, ProjectFileAction, ProjectFileError, ProjectFiles, When};
use track::{Track, TrackAction, TrackId};

fn add(session: &SessionHistory, id: u64, name: &str) {
    session
        .execute_all(&[ProjectAction::Track(TrackAction::AddTrack {
            track: Track::new(TrackId(id), name),
        })])
        .expect("a track");
    session.record(NewStep {
        by: By { person: 7, device: 1 },
        action: Some("track.add_track".into()),
        label: format!("Add {name}"),
        when: history::When(1_000 + id as i64),
        ..NewStep::default()
    });
}

fn names(state: &ProjectState) -> Vec<String> {
    state.tracks.all().iter().map(|t| t.name.clone()).collect()
}

fn in_folder(folder: &Path) -> SessionHistory {
    let session = SessionHistory::new(fresh_peer());
    session.create(folder).expect("a new session");
    session
}

mod memory {
    use super::*;

    history_conformance::suite!(|| SessionHistory::new(fresh_peer()));
}

mod on_disk {
    use super::*;

    fn saved(folder: &Path) -> SessionHistory {
        let session = in_folder(&folder.join("Song"));
        session.save().expect("saved");
        session
    }

    project_file_conformance::suite!(saved);
}

#[test]
fn going_back_to_a_mark_is_one_new_step_that_one_undo_takes_back() {
    let dir = tempfile::tempdir().unwrap();
    let session = in_folder(&dir.path().join("Song"));
    add(&session, 1, "Bass");
    session
        .apply(
            HistoryAction::MarkHistory { name: "Labelled".into() },
            By::default(),
            history::When(2_000),
        )
        .unwrap();
    let labelled = session.state();
    add(&session, 2, "Keys");
    session
        .execute_all(&[ProjectAction::Track(TrackAction::RenameTrack {
            id: TrackId(1),
            name: "Bass DI".into(),
        })])
        .unwrap();
    session.record(NewStep {
        label: "Rename".into(),
        ..NewStep::default()
    });
    let edited = session.state();
    assert_ne!(edited, labelled);
    let restore = HistoryAction::RestoreHistory {
        to: RestoreTo::Mark { name: "Labelled".into() },
    };
    session
        .apply(restore, By { person: 3, device: 1 }, history::When(3_000))
        .expect("a restore");
    assert_eq!(session.state(), labelled, "the project is as it was at the mark");
    let HistoryAnswer::Changes(changes) = session.answer(HistoryQuery::ListChanges {
        since: Revision(0),
        offset: 0,
        limit: None,
    }) else {
        panic!("changes")
    };
    assert_eq!(changes.changes.len(), 4, "the steps before are all there, the restore after them");
    assert_eq!(changes.changes[0].by.person, 7, "each with who made it");
    session.execute_all(&[ProjectAction::History(Undo::Undo)]).expect("one undo");
    assert_eq!(session.state(), edited, "one undo takes the restore back");
}

#[test]
fn a_named_step_undoes_as_one() {
    let session = SessionHistory::new(fresh_peer());
    add(&session, 1, "Bass");
    let before = session.state();
    session
        .apply(
            HistoryAction::BeginHistoryStep {
                name: "Agent: build".into(),
                timeout_s: None,
            },
            By::default(),
            history::When(10),
        )
        .unwrap();
    add(&session, 2, "Keys");
    add(&session, 3, "Drums");
    session
        .apply(
            HistoryAction::EndHistoryStep {
                name: "Agent: build".into(),
                unfinished: false,
            },
            By::default(),
            history::When(11),
        )
        .unwrap();
    session.execute_all(&[ProjectAction::History(Undo::Undo)]).expect("one undo");
    assert_eq!(session.state(), before, "both tracks went with one undo");
}

/// Whoever opened a step is gone: closed on the clock given, what they did
/// is one undo and what others do after it another.
#[test]
fn what_is_done_after_an_abandoned_step_is_not_undone_with_it() {
    let session = SessionHistory::new(fresh_peer());
    add(&session, 1, "Bass");
    let before = session.state();
    let begin = HistoryAction::BeginHistoryStep {
        name: "Agent: build".into(),
        timeout_s: Some(300.0),
    };
    session.apply(begin, By::default(), history::When(1_001)).unwrap();
    // Each kept at 1,000 s and its number.
    add(&session, 2, "Keys");
    add(&session, 3, "Drums");
    let built = session.state();
    assert!(!session.close_abandoned(history::When(1_303)));
    assert!(session.close_abandoned(history::When(1_304)));
    add(&session, 4, "A person's");
    let undo = || session.execute_all(&[ProjectAction::History(Undo::Undo)]).expect("one undo");
    undo();
    assert_eq!(session.state(), built, "theirs alone");
    undo();
    assert_eq!(session.state(), before, "the agent's, as one");
}

#[test]
fn a_checkpoint_outlives_a_prune_and_the_steps_before_it_do_not() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = in_folder(&folder);
    for n in 1..=40 {
        add(&session, n, &format!("Track {n}"));
    }
    let checkpoint = session.state();
    session
        .run(ProjectFileAction::CheckpointSession { name: "Mix A".into() }, When(5_000))
        .expect("a checkpoint");
    add(&session, 41, "After");
    let after = session.state();
    let prune = ProjectFileAction::PruneCheckpoints {
        keep: Some(5),
        older_than_days: None,
        dry_run: false,
    };
    let Ok(FileDone::Pruned(pruned)) = session.run(prune, When(6_000)) else {
        panic!("a prune")
    };
    eprintln!("a prune gave back {} bytes", pruned.reclaimed_bytes);
    assert!(pruned.reclaimed_bytes > 0, "{pruned:?}");
    assert!(pruned.removed.is_empty(), "a person's checkpoint is never pruned");
    let back = HistoryAction::RestoreHistory {
        to: RestoreTo::Step { revision: Revision(3) },
    };
    assert_eq!(
        session.apply(back, By::default(), history::When(7_000)),
        Err(HistoryError::NotRestorable { revision: Revision(3) })
    );
    // Opened again, from what the prune kept: the song as it is, the checkpoint still there.
    drop(session);
    let again = SessionHistory::new(fresh_peer());
    again.open(&folder).expect("opened again");
    assert_eq!(names(&again.state()), names(&after));
    again
        .run(
            ProjectFileAction::OpenSession {
                name: Some("Mix A".into()),
                path: None,
            },
            When(8_000),
        )
        .expect("the checkpoint opens");
    assert_eq!(names(&again.state()), names(&checkpoint), "the song as it was at the checkpoint");
}

#[test]
fn a_backup_is_a_session_of_plain_files_that_opens_as_the_song() {
    let dir = tempfile::tempdir().unwrap();
    let session = in_folder(&dir.path().join("Song"));
    add(&session, 1, "Bass");
    add(&session, 2, "Keys");
    let to = dir.path().join("Copies");
    let Ok(FileDone::Backup(report)) = session.run(
        ProjectFileAction::BackupSession {
            to: Some(to.display().to_string()),
        },
        When(1_764_597_907),
    ) else {
        panic!("a backup")
    };
    assert!(report.check.ok && report.bytes > 0, "{report:?}");
    assert_eq!(report.path, to.join("Song 2025-12-01 140507").display().to_string());
    let copy = SessionHistory::new(fresh_peer());
    assert_eq!(
        copy.open(Path::new(&report.path)).unwrap(),
        crate::Opened::Text,
        "a history built from its text"
    );
    assert_eq!(copy.state(), session.state());
    let again = session.run(
        ProjectFileAction::BackupSession {
            to: Some(to.display().to_string()),
        },
        When(1_764_597_907),
    );
    assert!(
        matches!(again, Err(project_file::ProjectFileError::AlreadyThere { .. })),
        "never written over"
    );
}

/// A kit cut in pieces, its files outside the song: each is copied once,
/// and the pieces, their takes and their guides play the copies.
#[test]
fn a_backup_copies_each_outside_file_once_and_plays_the_copies() {
    use audio_item::AudioItem;
    use item::{ItemAction, ItemId};
    let dir = tempfile::tempdir().unwrap();
    let outside = dir.path().join("Recordings");
    std::fs::create_dir_all(&outside).unwrap();
    let file = |name: &str| {
        let path = outside.join(name);
        std::fs::write(&path, name).unwrap();
        path.display().to_string()
    };
    let (kick, over, other) = (file("Kick.wav"), file("Over.wav"), file("Kick take 2.wav"));
    let session = in_folder(&dir.path().join("Song"));
    add(&session, 1, "Kick");
    let pieces = (1..=50).map(|n| {
        let audio = AudioItem {
            guide: Some(audio_item::Guide {
                source: over.as_str().into(),
                later: 0.0,
            }),
            ..AudioItem::new(kick.as_str())
        };
        let mut item = audio.item(ItemId(n), TrackId(1), n as f64, 1.0);
        if n == 1 {
            let take = serde_json::json!({ "lane": 1, "data": AudioItem::new(other.as_str()).to_data() });
            item.takes = vec![serde_json::from_value(take).unwrap()];
        }
        ProjectAction::Item(ItemAction::AddItem { item })
    });
    let takes = project::lanes::LaneAction {
        owner: project::lanes::Owner::Item(ItemId(1)),
        action: comping::CompingAction::AddLane {
            lane: comping::Lane::new(comping::LaneId(1), "Take 2"),
            at: None,
        },
    };
    let steps: Vec<ProjectAction> = pieces.chain([ProjectAction::Lanes(takes)]).collect();
    session.execute_all(&steps).unwrap();
    let to = dir.path().join("Copies");
    let Ok(FileDone::Backup(report)) = session.run(
        ProjectFileAction::BackupSession {
            to: Some(to.display().to_string()),
        },
        When(1_764_597_907),
    ) else {
        panic!("a backup")
    };
    assert_eq!(
        std::fs::read_dir(Path::new(&report.path).join("media")).unwrap().count(),
        3,
        "each file once"
    );
    let copy = SessionHistory::new(fresh_peer());
    copy.open(Path::new(&report.path)).unwrap();
    let state = copy.state();
    let named: std::collections::BTreeSet<&str> = audio_item::sources(state.items.all()).collect();
    let mut held: Vec<String> = named
        .iter()
        .map(|source| std::fs::read_to_string(Path::new(&report.path).join(source)).unwrap())
        .collect();
    held.sort();
    assert_eq!(held, ["Kick take 2.wav", "Kick.wav", "Over.wav"], "all in the backup: {named:?}");
}

/// Where the other process finds the folder.
const FOLDER: &str = "KEPT_TEST_FOLDER";

#[test]
fn history_written_by_one_process_is_read_by_another() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = in_folder(&folder);
    add(&session, 1, "Bass");
    session
        .apply(
            HistoryAction::MarkHistory { name: "Here".into() },
            By::default(),
            history::When(2_000),
        )
        .unwrap();
    add(&session, 2, "Keys");
    drop(session);
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "tests::kept::reads_the_history_another_process_wrote",
            "--ignored",
            "--nocapture",
        ])
        .env(FOLDER, &folder)
        .status()
        .expect("the test binary runs again");
    assert!(status.success(), "the other process read the history");
}

/// Run by the test above, in a process of its own.
#[test]
#[ignore = "run by history_written_by_one_process_is_read_by_another"]
fn reads_the_history_another_process_wrote() {
    let folder = std::env::var(FOLDER).expect("run by the test that writes the history");
    let session = SessionHistory::new(fresh_peer());
    session.open(Path::new(&folder)).expect("the folder opens");
    let HistoryAnswer::History(moments) = session.answer(HistoryQuery::ListHistory { offset: 0, limit: None }) else {
        panic!("the history")
    };
    let read: Vec<String> = moments
        .moments
        .iter()
        .map(|m| match m {
            Moment::Step { label, .. } => label.clone(),
            Moment::Mark { name, .. } => format!("mark {name}"),
        })
        .collect();
    assert_eq!(read, ["Add Keys", "mark Here", "Add Bass"]);
    assert_eq!(names(&session.state()), ["Bass", "Keys"]);
}

/// One audio item on a track of its own playing each of `sources`.
fn playing(session: &SessionHistory, sources: &[&str]) {
    let steps: Vec<ProjectAction> = std::iter::once(ProjectAction::Track(TrackAction::AddTrack {
        track: Track::new(TrackId(1), "Vocal"),
    }))
    .chain((1_u64..).zip(sources).map(|(n, source)| {
        item::ItemAction::AddItem {
            item: audio_item::AudioItem::new(*source).item(item::ItemId(n), TrackId(1), n as f64, 1.0),
        }
        .into()
    }))
    .collect();
    session.execute_all(&steps).unwrap();
}

fn sources(state: &ProjectState) -> Vec<String> {
    audio_item::sources(state.items.all()).map(str::to_owned).collect()
}

fn backed_up(session: &SessionHistory, to: &Path) -> project_file::BackupReport {
    let action = ProjectFileAction::BackupSession {
        to: Some(to.display().to_string()),
    };
    match session.run(action, When(1_764_597_907)) {
        Ok(FileDone::Backup(report)) => report,
        other => panic!("a backup: {other:?}"),
    }
}

/// A backup was called good with takes missing from it, and one from
/// outside could take the place of the song's own of the same name.
#[test]
fn a_backup_says_whats_missing_and_replaces_nothing_in_it() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = in_folder(&folder);
    let outside = dir.path().join("Take.wav");
    std::fs::write(&outside, "outside").unwrap();
    std::fs::create_dir_all(folder.join("media")).unwrap();
    std::fs::write(folder.join("media/1-Take.wav"), "its own").unwrap();
    std::fs::write(folder.join("media/Whole.wav"), "whole").unwrap();
    let whole = folder.join("media/Whole.wav").display().to_string();
    playing(
        &session,
        &["media/1-Take.wav", &outside.display().to_string(), &whole, "media/Gone.wav"],
    );
    let report = backed_up(&session, &dir.path().join("Copies"));
    assert!(!report.check.ok && report.check.song_loaded, "{report:?}");
    let why = report.check.why.unwrap();
    assert!(why.starts_with("1 of the song's") && why.contains("media/Gone.wav"), "{why}");
    let copy = SessionHistory::new(fresh_peer());
    copy.open(Path::new(&report.path)).unwrap();
    let named = sources(&copy.state());
    let held: Vec<Option<String>> = named
        .iter()
        .map(|source| std::fs::read_to_string(Path::new(&report.path).join(source)).ok())
        .collect();
    let held: Vec<Option<&str>> = held.iter().map(Option::as_deref).collect();
    assert_eq!(held, [Some("its own"), Some("outside"), Some("whole"), None], "{named:?}");
    assert!(named.iter().all(|source| Path::new(source).is_relative()), "all its own: {named:?}");
}

/// A song from someone else may name any file here: a backup, whose folder
/// may be shared, takes sound and video only.
#[test]
fn a_backup_takes_no_file_that_isnt_media() {
    let dir = tempfile::tempdir().unwrap();
    let session = in_folder(&dir.path().join("Song"));
    let private = dir.path().join("id_key");
    std::fs::write(&private, "private").unwrap();
    playing(&session, &[&private.display().to_string()]);
    let report = backed_up(&session, &dir.path().join("Copies"));
    assert!(report.check.why.unwrap().contains("id_key"));
    assert!(!Path::new(&report.path).join("media").exists());
}

/// A copy's text saved elsewhere looked for the media beside itself.
#[test]
fn a_copy_saved_elsewhere_plays_the_songs_own_media() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = in_folder(&folder);
    playing(&session, &["Media/Take.wav", "/Away/Other.wav"]);
    let save = |to: &Path| {
        session
            .run(
                ProjectFileAction::SaveSession {
                    to: Some(to.display().to_string()),
                },
                When(1_764_597_907),
            )
            .unwrap();
        crate::kept::rebuilt(&std::fs::read_to_string(to).unwrap()).unwrap()
    };
    let elsewhere = dir.path().join("Copies");
    std::fs::create_dir_all(&elsewhere).unwrap();
    assert_eq!(
        sources(&save(&elsewhere.join("Mix two.session"))),
        [folder.join("Media/Take.wav").display().to_string(), "/Away/Other.wav".to_owned()]
    );
    // The song itself is as it was.
    assert_eq!(sources(&session.state()), ["Media/Take.wav", "/Away/Other.wav"]);
}

/// A folder opens as one song: a copy saved beside it couldn't be opened.
#[test]
fn a_copy_goes_in_a_folder_of_its_own_and_not_beside_a_song() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = in_folder(&folder);
    add(&session, 1, "Bass");
    let save = |to: &Path| {
        let to = Some(to.display().to_string());
        session.run(ProjectFileAction::SaveSession { to }, When(1_764_597_907))
    };
    // Beside it before it was ever saved, and after.
    for _ in 0..2 {
        let beside = folder.join("Song v2.session");
        let refused = save(&beside);
        assert!(matches!(refused, Err(ProjectFileError::InAnotherSongsFolder { .. })), "{refused:?}");
        assert!(!beside.exists());
        session.save().unwrap();
    }
    let copy = dir.path().join("Song v2/Song v2.session");
    save(&copy).expect("its folder is made for it");
    let opened = SessionHistory::new(fresh_peer());
    opened.run(open_file(&copy), When(1_764_597_908)).expect("it opens");
    assert_eq!((opened.text_file(), names(&opened.state())), (Some(copy), vec!["Bass".to_owned()]));
}

fn open_file(file: &Path) -> ProjectFileAction {
    ProjectFileAction::OpenSession {
        name: None,
        path: Some(file.display().to_string()),
    }
}

/// A `.session` put beside a song opened the song, and said it had opened.
#[test]
fn a_text_in_another_songs_folder_is_refused_and_a_renamed_folders_own_opens() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let song = in_folder(&folder);
    add(&song, 1, "Bass");
    song.save().unwrap();
    drop(song);
    let beside = folder.join("Song v2.session");
    std::fs::copy(folder.join("Song.session"), &beside).unwrap();
    let opening = |file: &Path| {
        let session = SessionHistory::new(fresh_peer());
        session.run(open_file(file), When(1)).map(|_| names(&session.state()))
    };
    let refused = opening(&beside);
    assert!(matches!(refused, Err(ProjectFileError::InAnotherSongsFolder { .. })), "{refused:?}");
    assert_eq!(opening(&folder.join("Song.session")).unwrap(), ["Bass"]);
    assert_eq!(opening(&folder).unwrap(), ["Bass"]);
    // The folder renamed: its text has the old name, and is still its song's.
    std::fs::remove_file(&beside).unwrap();
    let renamed = dir.path().join("Better");
    std::fs::rename(&folder, &renamed).unwrap();
    assert_eq!(opening(&renamed.join("Song.session")).unwrap(), ["Bass"]);
}
