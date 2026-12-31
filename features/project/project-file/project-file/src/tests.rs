extern crate std;
use std::{string::ToString, vec, vec::Vec};

use super::{ProjectFileAction::*, *};

const NOW: When = When(1_000_000);
const DAY: i64 = 86_400;

fn version(name: &str, when: i64, parent: Option<&str>) -> Version {
    Version {
        name: name.to_string(),
        path: format!("/songs/Song.session/{name}"),
        when: When(when),
        parent: parent.map(ToString::to_string),
    }
}

/// "Song" at /songs/Song.session, with a person's checkpoint "Mix A" and
/// three automatic ones, a day apart.
fn files() -> ProjectFile {
    let mut song = SongFile::at("Song", "/songs/Song.session", When(NOW.0 - 10));
    song.versions.extend([
        version("Mix A", NOW.0 - 5 * DAY, Some(MAIN_VERSION)),
        version("Before QUANTIZE 2026-10-01 10:00", NOW.0 - 3 * DAY, Some(MAIN_VERSION)),
        version("Before QUANTIZE 2026-10-02 10:00", NOW.0 - 2 * DAY, Some(MAIN_VERSION)),
        version("Before QUANTIZE 2026-10-03 10:00", NOW.0 - DAY, Some(MAIN_VERSION)),
    ]);
    ProjectFile::default().opened(song, NOW)
}

fn names(files: &ProjectFile) -> Vec<String> {
    files
        .song
        .as_ref()
        .unwrap()
        .versions
        .iter()
        .map(|version| version.name.clone())
        .collect()
}

#[test]
fn opened_puts_the_song_first_of_the_recent_ones_once() {
    let other = ProjectFile::default().opened(SongFile::at("Other", "/songs/Other.session", NOW), When(1));
    let both = other
        .opened(files().song.unwrap(), When(2))
        .opened(SongFile::at("Other", "/songs/Other.session", NOW), When(3));
    let recent: Vec<&str> = both.recent().iter().map(|recent| recent.title.as_str()).collect();
    assert_eq!(recent, ["Other", "Song"]);
    assert_eq!(both.recent()[1].alternatives.len(), 4);
    assert_eq!(both.opening, Opening::Idle);
    let many = (0..30).fold(ProjectFile::default(), |files, n| {
        files.opened(SongFile::at("S", format!("/s{n}.session"), NOW), When(n))
    });
    assert_eq!(many.recent().len(), MAX_RECENT);
    assert_eq!(
        ProjectFile::default().opened(SongFile::untitled("New"), NOW).recent(),
        [],
        "an untitled song isn't recent"
    );
}

#[test]
fn failed_keeps_the_song_open_before() {
    let failed = files().failed("no such file");
    assert_eq!(
        failed.opening,
        Opening::Failed {
            why: "no such file".to_string()
        }
    );
    assert_eq!(failed.song, files().song);
}

#[test]
fn new_session_starts_an_open_named_for_the_song() {
    let new = |new: NewSong| ProjectFile::default().apply(&NewSession(new), NOW);
    let opening = |title: &str| Opening::Opening {
        step: OpenStep::Opening,
        title: title.to_string(),
    };
    let empty = NewSong {
        title: Some("Hymn".to_string()),
        form: vec!["Intro".to_string(), "Verse 16".to_string()],
        tempo: Some(72.0),
        ..NewSong::default()
    };
    assert_eq!(new(empty).unwrap().opening, opening("Hymn"));
    let from = NewSong {
        from: Some("/stems/Live Take/".to_string()),
        ..NewSong::default()
    };
    assert_eq!(new(from).unwrap().opening, opening("Live Take"));
    assert_eq!(new(NewSong::default()).unwrap().opening, opening("Untitled"));
}

#[test]
fn new_session_is_refused_for_a_bad_form_tempo_or_template() {
    let new = |new: NewSong| ProjectFile::default().apply(&NewSession(new), NOW);
    assert_eq!(
        new(NewSong {
            form: vec!["Verse 0".to_string()],
            ..NewSong::default()
        }),
        Err(ProjectFileError::NotASection {
            text: "Verse 0".to_string()
        })
    );
    assert_eq!(
        new(NewSong {
            tempo: Some(900.0),
            ..NewSong::default()
        }),
        Err(ProjectFileError::TempoOutOfRange { tempo: 900.0 })
    );
    assert_eq!(
        new(NewSong {
            template: Some("Worship".to_string()),
            ..NewSong::default()
        }),
        Err(ProjectFileError::NoSuchTemplate {
            name: "Worship".to_string()
        })
    );
    assert_eq!(
        new(NewSong {
            from: Some("a.RPP".to_string()),
            form: vec!["Verse".to_string()],
            ..NewSong::default()
        }),
        Err(ProjectFileError::FormFromFile)
    );
}

#[test]
fn a_section_is_its_kind_then_its_bars() {
    let section = |kind: &str, bars| Section {
        kind: kind.to_string(),
        bars,
    };
    assert_eq!(parse_section("Verse 8"), Ok(section("Verse", 8)));
    assert_eq!(parse_section(" Pre-Chorus 4 "), Ok(section("Pre-Chorus", 4)));
    assert_eq!(parse_section("Chorus"), Ok(section("Chorus", 8)));
    assert_eq!(parse_section("Intro"), Ok(section("Intro", 4)));
    assert_eq!(parse_section("OUTRO"), Ok(section("OUTRO", 4)));
    assert!(parse_section("").is_err());
    assert!(parse_section("Verse 99999999999").is_err());
    assert!(
        NewSong {
            from: Some("x/Song.rpp".to_string()),
            ..NewSong::default()
        }
        .is_from_project()
    );
}

#[test]
fn open_session_opens_a_version_by_name_or_any_song_by_path() {
    let opened = files()
        .apply(
            &OpenSession {
                name: Some("Mix A".to_string()),
                path: None,
            },
            NOW,
        )
        .unwrap();
    assert!(matches!(opened.opening, Opening::Opening { ref title, .. } if title == "Song"));
    let by_path = files()
        .apply(
            &OpenSession {
                name: None,
                path: Some("/songs/Other.session".to_string()),
            },
            NOW,
        )
        .unwrap();
    assert!(matches!(by_path.opening, Opening::Opening { ref title, .. } if title == "Other"));
}

#[test]
fn open_session_is_refused_for_neither_both_or_a_version_that_isnt_there() {
    let open = |name: Option<&str>, path: Option<&str>| {
        files().apply(
            &OpenSession {
                name: name.map(ToString::to_string),
                path: path.map(ToString::to_string),
            },
            NOW,
        )
    };
    assert_eq!(open(None, None), Err(ProjectFileError::OpenWhat));
    assert_eq!(open(Some("Mix A"), Some("/x")), Err(ProjectFileError::OpenWhat));
    assert_eq!(
        open(Some("Nope"), None),
        Err(ProjectFileError::NoSuchVersion { name: "Nope".to_string() })
    );
    assert_eq!(
        ProjectFile::default().apply(
            &OpenSession {
                name: Some("Mix A".to_string()),
                path: None
            },
            NOW
        ),
        Err(ProjectFileError::NoSong)
    );
}

#[test]
fn save_session_clears_unsaved_and_dates_the_open_version() {
    let saved = files().edited().apply(&SaveSession { to: None }, When(NOW.0 + 5)).unwrap();
    let song = saved.song.unwrap();
    assert!(!song.unsaved);
    assert_eq!(song.version(MAIN_VERSION).unwrap().when, When(NOW.0 + 5));
    let elsewhere = files()
        .edited()
        .apply(
            &SaveSession {
                to: Some("/tmp/x".to_string()),
            },
            NOW,
        )
        .unwrap();
    assert!(elsewhere.song.unwrap().unsaved, "saving elsewhere leaves the song's own alone");
}

#[test]
fn save_session_names_an_untitled_song_and_refuses_one_with_nowhere_to_go() {
    let untitled = ProjectFile::default().opened(SongFile::untitled("New"), NOW);
    assert_eq!(untitled.apply(&SaveSession { to: None }, NOW), Err(ProjectFileError::Untitled));
    let named = untitled
        .apply(
            &SaveSession {
                to: Some("/songs/New".to_string()),
            },
            NOW,
        )
        .unwrap();
    assert_eq!(named.song.unwrap().path.as_deref(), Some("/songs/New.session"));
    assert_eq!(
        ProjectFile::default().apply(&SaveSession { to: None }, NOW),
        Err(ProjectFileError::NoSong)
    );
}

#[test]
fn checkpoint_session_forks_a_version_from_the_one_open() {
    let forked = files()
        .apply(
            &CheckpointSession {
                name: "Organized".to_string(),
            },
            NOW,
        )
        .unwrap();
    let song = forked.song.unwrap();
    assert_eq!(song.open, MAIN_VERSION, "the song stays open under its own name");
    assert_eq!(song.version("Organized"), Some(&version("Organized", NOW.0, Some(MAIN_VERSION))));
}

#[test]
fn checkpoint_session_is_refused_for_a_taken_or_empty_name_or_an_untitled_song() {
    assert_eq!(
        files().apply(&CheckpointSession { name: "Mix A".to_string() }, NOW),
        Err(ProjectFileError::VersionExists { name: "Mix A".to_string() })
    );
    assert_eq!(
        files().apply(&CheckpointSession { name: " ".to_string() }, NOW),
        Err(ProjectFileError::NoName)
    );
    let untitled = ProjectFile::default().opened(SongFile::untitled("New"), NOW);
    assert_eq!(
        untitled.apply(&CheckpointSession { name: "A".to_string() }, NOW),
        Err(ProjectFileError::Untitled)
    );
}

#[test]
fn backup_and_check_saved_change_nothing_and_need_a_saved_song() {
    assert_eq!(files().apply(&BackupSession { to: None }, NOW), Ok(files()));
    assert_eq!(
        files().apply(
            &CheckSavedSession {
                path: "/songs/Song.session".to_string()
            },
            NOW
        ),
        Ok(files())
    );
    let untitled = ProjectFile::default().opened(SongFile::untitled("New"), NOW);
    assert_eq!(untitled.apply(&BackupSession { to: None }, NOW), Err(ProjectFileError::Untitled));
    assert_eq!(
        ProjectFile::default().apply(&CheckSavedSession { path: "x".to_string() }, NOW),
        Err(ProjectFileError::NoSong)
    );
    assert!(SavedCheck::default().is_same());
}

#[test]
fn a_copy_is_compared_and_brought_in_by_name_into_a_saved_song() {
    let compare = |path: &str| CompareCopy { path: path.to_string() };
    let merge = |path: &str| MergeCopy {
        path: path.to_string(),
        seen: None,
    };
    for action in [compare("/songs/Copy"), merge("/songs/Copy")] {
        assert_eq!(files().apply(&action, NOW), Ok(files()));
        let untitled = ProjectFile::default().opened(SongFile::untitled("New"), NOW);
        assert_eq!(untitled.apply(&action, NOW), Err(ProjectFileError::Untitled));
    }
    for action in [compare(" "), merge("")] {
        assert!(matches!(files().apply(&action, NOW), Err(ProjectFileError::CopyRefused { .. })));
    }
    let bare: ProjectFileAction = serde_json::from_str(r#"{"action": "merge_copy", "path": "/songs/Copy"}"#).unwrap();
    assert_eq!(bare, merge("/songs/Copy"));
}

#[test]
fn a_backup_goes_beside_the_song_or_where_it_is_told() {
    let song = "/songs/Unbreakable.session";
    assert_eq!(
        backup_path(song, None, "2026-11-23 101500"),
        "/songs/Backups/Unbreakable 2026-11-23 101500.session"
    );
    assert_eq!(backup_path(song, Some("/backups/"), "s"), "/backups/Unbreakable s.session");
    assert_eq!(backup_path(song, Some("/backups/mine.session"), "s"), "/backups/mine.session");
    assert_eq!(backup_path("Song.session", None, "s"), "Backups/Song s.session");
}

#[test]
fn prune_checkpoints_lets_go_of_older_automatic_ones_only() {
    let pruned = files()
        .apply(
            &PruneCheckpoints {
                keep: Some(1),
                older_than_days: None,
                dry_run: false,
            },
            NOW,
        )
        .unwrap();
    assert_eq!(names(&pruned), [MAIN_VERSION, "Mix A", "Before QUANTIZE 2026-10-03 10:00"]);
    let by_age = files()
        .apply(
            &PruneCheckpoints {
                keep: None,
                older_than_days: Some(2.5),
                dry_run: false,
            },
            NOW,
        )
        .unwrap();
    assert_eq!(names(&by_age).len(), 4);
    let dry = files()
        .apply(
            &PruneCheckpoints {
                keep: Some(0),
                older_than_days: None,
                dry_run: true,
            },
            NOW,
        )
        .unwrap();
    assert_eq!(dry, files());
}

#[test]
fn prune_checkpoints_is_refused_without_a_keep_or_an_age() {
    let prune = |keep, older_than_days| {
        files().apply(
            &PruneCheckpoints {
                keep,
                older_than_days,
                dry_run: true,
            },
            NOW,
        )
    };
    assert_eq!(prune(None, None), Err(ProjectFileError::PruneByWhat));
    assert_eq!(prune(None, Some(-1.0)), Err(ProjectFileError::PruneByWhat));
    assert_eq!(
        ProjectFile::default().apply(
            &PruneCheckpoints {
                keep: Some(1),
                older_than_days: None,
                dry_run: true
            },
            NOW
        ),
        Err(ProjectFileError::NoSong)
    );
}

#[test]
fn prune_plan_never_lets_go_of_the_version_open_or_a_parent() {
    let mut song = files().song.unwrap();
    song.open = "Before QUANTIZE 2026-10-01 10:00".to_string();
    song.versions
        .push(version("Child", NOW.0, Some("Before QUANTIZE 2026-10-02 10:00")));
    let plan = prune_plan(&song, Some(0), None, NOW);
    assert_eq!(plan.removed, ["Before QUANTIZE 2026-10-03 10:00"]);
    assert_eq!((plan.kept, plan.left.len()), (2, 2));
    assert!(plan.left[0].contains("forked from it"));
}

#[test]
fn automatic_checkpoints_are_the_ones_forked_before_a_rewrite() {
    assert!(is_automatic("Before DRUMS_REQUANTIZE 2026-10-31 14:05"));
    assert!(is_automatic("Before QUANTIZE 2026-10-31 14:05 2"));
    assert!(!is_automatic("Before joining Sunday"));
    assert!(!is_automatic("Mix A"));
}

#[test]
fn the_reads_answer_from_the_files() {
    let ProjectFileAnswer::Versions { versions, unsaved } = files().edited().answer(&ProjectFileQuery::ListVersions) else {
        panic!("versions")
    };
    assert_eq!(versions[0].name, MAIN_VERSION, "the newest first");
    assert!(versions[0].open && !versions[1].open);
    assert_eq!(unsaved, Some(true));
    let ProjectFileAnswer::Versions { unsaved, .. } = ProjectFile::default()
        .opened(SongFile::untitled("New"), NOW)
        .answer(&ProjectFileQuery::ListVersions)
    else {
        panic!("versions")
    };
    assert_eq!(unsaved, None, "no file, nothing to be unsaved against");
    assert_eq!(
        files().answer(&ProjectFileQuery::GetOpening),
        ProjectFileAnswer::Opening(Opening::Idle)
    );
    assert!(matches!(files().answer(&ProjectFileQuery::ListRecent), ProjectFileAnswer::Recent(recent) if recent.len() == 1));
    assert_eq!(
        files().answer(&ProjectFileQuery::GetSongFile),
        ProjectFileAnswer::SongFile(Some(SongFileRow {
            title: "Song".to_string(),
            file: Some("/songs/Song.session".to_string()),
            version: MAIN_VERSION.to_string(),
            came_back: None,
        }))
    );
}

#[test]
fn as_json_an_action_names_itself_and_reads_back() {
    let action = CheckpointSession { name: "Mix A".to_string() };
    let json = serde_json::to_string(&action).unwrap();
    assert_eq!(json, r#"{"action":"checkpoint_session","name":"Mix A"}"#);
    assert_eq!(serde_json::from_str::<ProjectFileAction>(&json).unwrap(), action);
    let new: ProjectFileAction = serde_json::from_str(r#"{"action":"new_session","title":"Hymn","form":["Verse 8"]}"#).unwrap();
    assert!(matches!(new, NewSession(ref new) if new.title.as_deref() == Some("Hymn")));
    let files: ProjectFile = serde_json::from_value(serde_json::to_value(files()).unwrap()).unwrap();
    assert_eq!(files, self::files());
    assert!(action_schema().as_value().to_string().contains("prune_checkpoints"));
    assert!(query_schema().as_value().to_string().contains("list_versions"));
}
