//! What a session keeps beside its document: the history's steps and marks,
//! and the song's versions, checkpoints, backups and pruning.

use std::path::Path;

use crate::{SessionHistory, fresh_peer};
use history::{By, HistoryAction, HistoryAnswer, HistoryError, HistoryQuery, HistoryStore, Moment, NewStep, RestoreTo, Revision};
use project::{HistoryAction as Undo, ProjectAction, ProjectState};
use project_file::{FileDone, MAIN_VERSION, ProjectFileAction, ProjectFileError, ProjectFiles, SongFile, When};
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

/// Going back to an older mix is often the answer to a comment: it stays,
/// and on its beat where the song's items stay on theirs.
#[test]
fn what_was_said_since_stays_when_the_song_goes_back() {
    let dir = tempfile::tempdir().unwrap();
    let session = in_folder(&dir.path().join("Song"));
    let run = |action: ProjectAction| session.execute_all(&[action]).expect("done");
    let beats = timebase::Timebase::Beats;
    run(timebase::TimebaseAction::SetProjectTimebase { timebase: beats }.into());
    run(tempo_map::TempoAction::SetSongTempo { bpm: 60.0 }.into());
    add(&session, 1, "Bass");
    let mark = HistoryAction::MarkHistory { name: "Slow".into() };
    session.apply(mark, By::default(), history::When(2_000)).unwrap();
    run(tempo_map::TempoAction::SetSongTempo { bpm: 120.0 }.into());
    let ada = comment::Writer::person(2, "Ada");
    let said = comment::Comment::new(ada, 1, comment::Moment::at(4.0), "too fast");
    let id = said.id.clone();
    run(comment::CommentAction::AddComment { comment: said }.into());
    let to = RestoreTo::Mark { name: "Slow".into() };
    session
        .apply(HistoryAction::RestoreHistory { to }, By::default(), history::When(3_000))
        .unwrap();
    let state = session.state();
    let at = state.comments.get(&id).expect("still said").at;
    assert_eq!((at.seconds, at.beat), (8.0, Some(8.0)));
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

/// An edit as a window makes it: it goes into the document, and no step of
/// the history says so.
fn window_adds(session: &SessionHistory, id: u64, name: &str) {
    let track = Track::new(TrackId(id), name);
    session
        .execute_all(&[ProjectAction::Track(TrackAction::AddTrack { track })])
        .expect("a track");
}

fn mark(session: &SessionHistory, name: &str) {
    let mark = HistoryAction::MarkHistory { name: name.into() };
    session.apply(mark, By::default(), history::When(2_000)).expect("a mark");
}

fn back_to(session: &SessionHistory, name: &str) -> Result<Revision, HistoryError> {
    let to = RestoreTo::Mark { name: name.into() };
    session.apply(HistoryAction::RestoreHistory { to }, By::default(), history::When(3_000))
}

fn reopened(session: SessionHistory, folder: &Path) -> SessionHistory {
    drop(session);
    let again = SessionHistory::new(fresh_peer());
    again.open(folder).expect("opened again");
    again
}

/// A mark kept the last step's number, and what a window had edited since
/// was gone when it was gone back to.
#[test]
fn a_mark_is_the_song_as_it_was_with_what_a_window_edited_before_it() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = in_folder(&folder);
    add(&session, 1, "Bass");
    window_adds(&session, 2, "Keys");
    mark(&session, "Here");
    window_adds(&session, 3, "Drums");
    back_to(&session, "Here").expect("back to it");
    assert_eq!(names(&session.state()), ["Bass", "Keys"], "all there was at the mark, and no more");
    session.execute_all(&[ProjectAction::History(Undo::Undo)]).expect("one undo");
    assert_eq!(names(&session.state()), ["Bass", "Keys", "Drums"], "one undo takes it back");
    // What was edited since the last step was kept as one before going back.
    back_to(&session, "Here").expect("back to it again");
    let HistoryAnswer::Changes(changes) = session.answer(HistoryQuery::ListChanges {
        since: Revision(0),
        offset: 0,
        limit: None,
    }) else {
        panic!("changes")
    };
    let before = changes
        .changes
        .iter()
        .rfind(|step| step.restored.is_none())
        .expect("a step")
        .revision;
    let session = reopened(session, &folder);
    let to = RestoreTo::Step { revision: before };
    session
        .apply(HistoryAction::RestoreHistory { to }, By::default(), history::When(4_000))
        .expect("back to before");
    assert_eq!(names(&session.state()), ["Bass", "Keys", "Drums"], "out of nobody's reach");
    back_to(&session, "Here").expect("back to it once opened again");
    assert_eq!(names(&session.state()), ["Bass", "Keys"]);
}

/// Marked with no step at all, the mark meant however the song opened next.
#[test]
fn a_mark_on_a_song_only_windows_edited_is_still_that_song_when_opened_again() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = in_folder(&folder);
    window_adds(&session, 1, "Bass");
    mark(&session, "Here");
    window_adds(&session, 2, "Keys");
    let session = reopened(session, &folder);
    back_to(&session, "Here").expect("back to it");
    assert_eq!(names(&session.state()), ["Bass"]);
}

/// One an older build set at no step names nothing that's known: refused,
/// and the song left as it is.
#[test]
fn an_older_builds_mark_at_no_step_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = in_folder(&folder);
    window_adds(&session, 1, "Bass");
    {
        let inner = session.inner();
        let open = inner.folder.as_ref().expect("a folder");
        open.store.store().put_mark("Here", 0, 2_000).expect("a mark");
    }
    let session = reopened(session, &folder);
    window_adds(&session, 2, "Keys");
    assert_eq!(
        back_to(&session, "Here"),
        Err(HistoryError::NotRestorable { revision: Revision(0) })
    );
    assert_eq!(names(&session.state()), ["Bass", "Keys"]);
}

/// The marks of a song never saved stayed behind when its folder was made.
#[test]
fn marks_made_before_the_first_save_are_in_the_songs_folder() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = SessionHistory::new(fresh_peer());
    window_adds(&session, 1, "Bass");
    mark(&session, "Here");
    add(&session, 2, "Keys");
    let to = Some(folder.display().to_string());
    session.run(ProjectFileAction::SaveSession { to }, When(5_000)).expect("saved");
    let session = reopened(session, &folder);
    assert_eq!(names(&session.state()), ["Bass", "Keys"]);
    back_to(&session, "Here").expect("back to it");
    assert_eq!(names(&session.state()), ["Bass"]);
}

fn open_version(session: &SessionHistory, name: &str) {
    let open = ProjectFileAction::OpenSession {
        name: Some(name.into()),
        path: None,
    };
    session.run(open, When(8_000)).expect("the version opens");
    assert_eq!(version_open(session), name);
}

fn song_file(session: &SessionHistory) -> SongFile {
    session.inner().kept.files.song.clone().expect("a song")
}

fn version_open(session: &SessionHistory) -> String {
    song_file(session).open
}

fn versions(session: &SessionHistory) -> Vec<String> {
    song_file(session).versions.into_iter().map(|version| version.name).collect()
}

/// A song with a version `Mix A` of its bass, and keys added to its own since.
fn with_a_version(folder: &Path) -> SessionHistory {
    let session = in_folder(folder);
    add(&session, 1, "Bass");
    let checkpoint = ProjectFileAction::CheckpointSession { name: "Mix A".into() };
    session.run(checkpoint, When(5_000)).expect("a checkpoint");
    window_adds(&session, 2, "Keys");
    session
}

/// Opening the song's own version said so and left the other's mix there.
#[test]
fn the_songs_own_version_comes_back_as_it_was_left() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = with_a_version(&folder);
    let own = session.state();
    open_version(&session, "Mix A");
    assert_eq!(names(&session.state()), ["Bass"]);
    open_version(&session, MAIN_VERSION);
    assert_eq!(session.state(), own);
    assert_eq!(versions(&session), [MAIN_VERSION, "Mix A"], "nothing was changed in it to keep");
    // Closed with the other open, it's still the one open.
    open_version(&session, "Mix A");
    let session = reopened(session, &folder);
    assert_eq!(version_open(&session), "Mix A");
    assert_eq!(names(&session.state()), ["Bass"]);
    open_version(&session, MAIN_VERSION);
    assert_eq!(names(&session.state()), names(&own));
    let session = reopened(session, &folder);
    assert_eq!(version_open(&session), MAIN_VERSION);
    assert_eq!(names(&session.state()), names(&own));
}

#[test]
fn what_is_changed_with_a_version_open_is_kept_as_one_beside_it() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = with_a_version(&folder);
    open_version(&session, "Mix A");
    window_adds(&session, 3, "Strings");
    open_version(&session, MAIN_VERSION);
    assert_eq!(names(&session.state()), ["Bass", "Keys"]);
    let session = reopened(session, &folder);
    assert_eq!(versions(&session), [MAIN_VERSION, "Mix A", "Mix A (changed)"]);
    open_version(&session, "Mix A (changed)");
    assert_eq!(names(&session.state()), ["Bass", "Strings"], "what was changed");
    open_version(&session, "Mix A");
    assert_eq!(names(&session.state()), ["Bass"], "the version as it was made");
}

fn step(session: &SessionHistory, step: Undo) {
    session.execute_all(&[ProjectAction::History(step)]).expect("a step");
}

/// Undone, the opening of a version left the other's name on the song, and
/// what was done after was filed under it.
#[test]
fn undoing_the_opening_of_a_version_opens_the_one_it_was_opened_from() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = with_a_version(&folder);
    open_version(&session, "Mix A");
    window_adds(&session, 3, "Strings");
    step(&session, Undo::Undo);
    assert_eq!(version_open(&session), "Mix A", "only the strings went");
    step(&session, Undo::Undo);
    assert_eq!(version_open(&session), MAIN_VERSION);
    step(&session, Undo::Redo);
    assert_eq!(version_open(&session), "Mix A");
    assert_eq!(names(&session.state()), ["Bass"]);
    step(&session, Undo::Undo);
    window_adds(&session, 4, "Horns");
    let session = reopened(session, &folder);
    open_version(&session, MAIN_VERSION);
    assert_eq!(
        names(&session.state()),
        ["Bass", "Keys", "Horns"],
        "the song's own, with what was done since"
    );
    assert_eq!(versions(&session), [MAIN_VERSION, "Mix A"]);
}

#[test]
fn going_back_to_a_mark_opens_the_version_it_was_set_on() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = with_a_version(&folder);
    mark(&session, "Own");
    window_adds(&session, 3, "Drums");
    open_version(&session, "Mix A");
    mark(&session, "A");
    let session = reopened(session, &folder);
    back_to(&session, "Own").expect("back to it");
    assert_eq!(version_open(&session), MAIN_VERSION);
    window_adds(&session, 4, "Horns");
    back_to(&session, "A").expect("back to it");
    assert_eq!(
        (version_open(&session), names(&session.state())),
        ("Mix A".to_owned(), vec!["Bass".to_owned()])
    );
    open_version(&session, MAIN_VERSION);
    assert_eq!(names(&session.state()), ["Bass", "Keys", "Horns"], "as it was left by the mark");
    assert_eq!(versions(&session), [MAIN_VERSION, "Mix A"]);
}

/// Kept once: what's the same as a version there is needs no other.
#[test]
fn a_changed_version_is_kept_once_however_often_its_left() {
    let dir = tempfile::tempdir().unwrap();
    let session = with_a_version(&dir.path().join("Song"));
    open_version(&session, "Mix A");
    window_adds(&session, 3, "Strings");
    for _ in 0..2 {
        open_version(&session, MAIN_VERSION);
        assert_eq!(versions(&session), [MAIN_VERSION, "Mix A", "Mix A (changed)"]);
        step(&session, Undo::Undo);
        assert_eq!(names(&session.state()), ["Bass", "Strings"]);
        assert_eq!(version_open(&session), "Mix A (changed)");
    }
}

/// The mix heard in a compare was kept as the song's own.
#[test]
fn opening_a_version_ends_a_compare_first() {
    let dir = tempfile::tempdir().unwrap();
    let session = with_a_version(&dir.path().join("Song"));
    let snapshot = |value: serde_json::Value| ProjectAction::Snapshot(serde_json::from_value(value).expect("an action"));
    let level = |gain: f64| {
        ProjectAction::Mixer(mixer::MixerAction::SetVolume {
            id: mixer::StripId::Track(TrackId(1)),
            gain,
        })
    };
    let bass = |session: &SessionHistory| session.state().mixer.strip(TrackId(1)).gain;
    let take = snapshot(serde_json::json!({ "action": "take_snapshot", "id": 1, "name": "Quiet" }));
    session.execute_all(&[level(0.25), take, level(0.75)]).expect("a mix");
    session
        .execute_all(&[snapshot(serde_json::json!({ "action": "compare_snapshot", "id": 1 }))])
        .expect("a compare");
    assert_eq!(bass(&session), 0.25, "heard");
    open_version(&session, "Mix A");
    open_version(&session, MAIN_VERSION);
    assert_eq!(bass(&session), 0.75, "the song's own mix");
}

/// Stopped once the version was named, and before the song was brought to it.
#[test]
fn a_switch_cut_short_keeps_the_songs_own_version() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = with_a_version(&folder);
    let own = session.state();
    {
        let inner = session.inner();
        let store = inner.folder.as_ref().expect("a folder").store.store();
        store.set_main_text(&session_text::to_text(&own)).expect("its text");
        store.set_open_versions(r#"{"2":"Mix A"}"#).expect("the version's name");
    }
    let session = reopened(session, &folder);
    assert_eq!(version_open(&session), "Mix A");
    open_version(&session, MAIN_VERSION);
    assert_eq!(names(&session.state()), names(&own));
    assert_eq!(versions(&session), [MAIN_VERSION, "Mix A"], "nothing was made in it to keep");
}

#[test]
fn a_named_step_undoes_as_one() {
    let session = SessionHistory::new(fresh_peer());
    add(&session, 1, "Bass");
    let before = session.state();
    let since = sync::SharedDocument::version(&session);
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
                discard_if_exclusive: false,
                name: "Agent: build".into(),
                unfinished: false,
            },
            By::default(),
            history::When(11),
        )
        .unwrap();
    let rows = session.steps_since(&since).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].label, "Agent: build");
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

#[test]
fn a_temporary_lane_audition_is_not_the_reopened_choice() {
    use comping::{CompingAction, Lane, LaneId};
    use project::lanes::{LaneAction, Owner};
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let song = in_folder(&folder);
    add(&song, 1, "Guitar");
    let owner = Owner::Track(TrackId(1));
    let on = |action| ProjectAction::from(LaneAction { owner, action });
    let lane = |id| {
        on(CompingAction::AddLane {
            lane: Lane::new(LaneId(id), "Take"),
            at: None,
        })
    };
    song.execute_all(&[lane(1), lane(2), on(CompingAction::PlayLane { lane: LaneId(1) })])
        .unwrap();
    let chosen = song.state();
    song.execute_all(&[on(CompingAction::AuditionLane { lane: Some(LaneId(2)) })])
        .unwrap();
    assert_ne!(song.state(), chosen);
    assert_eq!(session_text::to_text(&song.state()), session_text::to_text(&chosen));
    song.save().unwrap();
    let song = reopened(song, &folder);
    assert_eq!(song.state(), chosen);
    assert_eq!(reopened(song, &folder).state(), chosen);
}

#[test]
fn a_window_restore_refuses_a_stale_copy_and_keeps_the_previous_step_on_disk() {
    use sync::SharedDocument as _;
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = in_folder(&folder);
    let window = SessionHistory::new(fresh_peer());
    add(&session, 1, "Bass");
    mark(&session, "Start");
    let receive = |from: &SessionHistory, to: &SessionHistory| {
        let update = from.updates_since(to.version()).unwrap().unwrap();
        to.receive(vec![update]).unwrap();
    };
    receive(&session, &window);
    window_adds(&session, 2, "Kick");
    let restore = || {
        session.restore_window(
            RestoreTo::Mark { name: "Start".into() },
            By::default(),
            history::When(3_000),
            &window,
            &window,
        )
    };
    assert!(matches!(restore(), Err(HistoryError::NotRestorable { .. })));
    assert_eq!(names(&session.state()), ["Bass", "Kick"]);
    assert_eq!(names(&window.state()), ["Bass"]);
    receive(&session, &window);
    let restored = restore().unwrap();
    assert_eq!(names(&session.state()), ["Bass"]);
    assert_eq!(session.state(), window.state());
    window.execute_all(&[ProjectAction::History(Undo::Undo)]).unwrap();
    receive(&window, &session);
    assert_eq!(names(&session.state()), ["Bass", "Kick"]);
    window.execute_all(&[ProjectAction::History(Undo::Redo)]).unwrap();
    receive(&window, &session);
    assert_eq!(names(&session.state()), ["Bass"]);
    let again = reopened(session, &folder);
    assert_eq!(names(&again.state()), ["Bass"]);
    let previous = RestoreTo::Step {
        revision: Revision(restored.0 - 1),
    };
    again
        .apply(HistoryAction::RestoreHistory { to: previous }, By::default(), history::When(4_000))
        .unwrap();
    assert_eq!(names(&again.state()), ["Bass", "Kick"]);
}

#[test]
fn item_levels_channels_polarity_and_points_survive_undo_and_reopening() {
    use audio_item::{AudioItemAction, ChannelMode};
    use automation::{AutomationAction, Envelope, EnvelopeId, Target};
    let directory = tempfile::tempdir().unwrap();
    let folder = directory.path().join("Song");
    let session = in_folder(&folder);
    playing(&session, &["Media/Take.wav"]);
    let id = item::ItemId(1);
    let verify = |action: ProjectAction| {
        let before = session.state();
        session.execute_all(&[action]).unwrap();
        let changed = session.state();
        assert_ne!(before, changed);
        session.execute_all(&[ProjectAction::History(Undo::Undo)]).unwrap();
        assert_eq!(session.state(), before);
        session.execute_all(&[ProjectAction::History(Undo::Redo)]).unwrap();
        assert_eq!(session.state(), changed);
    };
    for action in [
        AudioItemAction::SetItemPolarity { id, inverted: true },
        AudioItemAction::SetChannelMode {
            id,
            channels: ChannelMode::Right,
        },
        AudioItemAction::SetItemGain { id, gain: 0.625 },
    ] {
        verify(action.to_item_action(&session.state().items).unwrap().into());
    }
    for (n, target) in [
        Target::ItemVolume(id),
        Target::ItemPan(id),
        Target::ItemMute(id),
        Target::ItemPitch(id),
    ]
    .into_iter()
    .enumerate()
    {
        let id = EnvelopeId(10 + n as u64);
        let mut envelope = Envelope::new(id, target);
        envelope.points.push(curve::Point::new(0., 0.));
        verify(AutomationAction::AddEnvelope { envelope }.into());
        verify(
            AutomationAction::AddPoint {
                id,
                point: curve::Point::new(0.5, 1.),
            }
            .into(),
        );
        let point = session.state().automation.get(id).unwrap().identified().last().unwrap().0;
        verify(
            AutomationAction::MovePoint {
                id,
                point,
                to: curve::Point::new(0.75, 1.),
            }
            .into(),
        );
    }
    let expected = session.state();
    session.save().unwrap();
    drop(session);
    let opened = SessionHistory::new(fresh_peer());
    opened.open(&folder).unwrap();
    assert_eq!(opened.state(), expected);
}

#[test]
fn personal_undo_and_redo_after_reopening_a_saved_song() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Song");
    let session = in_folder(&folder);
    add(&session, 1, "Keys");
    let edit = |session: &SessionHistory, peer, action| {
        let mut window = session.for_window(peer).unwrap();
        window.remember_as(222);
        let bytes = window.execute_all(&[action]).unwrap();
        session.receive_of(session.document(), vec![sync::Update(bytes)]).unwrap();
        session.save().unwrap();
    };
    edit(
        &session,
        11,
        TrackAction::RenameTrack {
            id: TrackId(1),
            name: "Piano".into(),
        }
        .into(),
    );
    let session = reopened(session, &folder);
    assert_eq!(names(&session.state()), ["Piano"]);
    let mut other = session.for_window(12).unwrap();
    other.remember_as(223);
    assert!(other.execute_all(&[ProjectAction::History(Undo::Undo)]).is_err());
    edit(&session, 13, ProjectAction::History(Undo::Undo));
    let session = reopened(session, &folder);
    assert_eq!(names(&session.state()), ["Keys"]);
    edit(&session, 14, ProjectAction::History(Undo::Redo));
    let session = reopened(session, &folder);
    assert_eq!(names(&session.state()), ["Piano"]);
}
