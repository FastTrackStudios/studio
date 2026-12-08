//! The project-file contract's promises, as tests any [`ProjectFiles`] runs:
//!
//! ```ignore
//! project_file_conformance::suite!(<make one>); // Fn(&Path) -> impl ProjectFiles
//! ```
//!
//! The maker is given an empty folder and opens a song called `Song` saved
//! there (a store on disk keeps its files in it; one in memory ignores it).

use std::path::Path;

use project_file::{FileDone, MAIN_VERSION, ProjectFileAction, ProjectFileAnswer, ProjectFileError, ProjectFileQuery, ProjectFiles, When};

fn versions(files: &impl ProjectFiles) -> Vec<(String, bool)> {
    match files.read(ProjectFileQuery::ListVersions) {
        ProjectFileAnswer::Versions { versions, .. } => {
            let mut names: Vec<(String, bool)> = versions.into_iter().map(|v| (v.name, v.open)).collect();
            names.sort();
            names
        }
        other => panic!("versions were asked for: {other:?}"),
    }
}

fn checkpoint(files: &impl ProjectFiles, name: &str, now: i64) -> Result<FileDone, ProjectFileError> {
    files.run(ProjectFileAction::CheckpointSession { name: name.into() }, When(now))
}

/// A checkpoint is a version of its own, listed beside the song's, named
/// once.
pub fn a_checkpoint_is_a_version<F: ProjectFiles>(new: impl Fn(&Path) -> F) {
    let folder = tempfile::tempdir().expect("a folder");
    let files = new(folder.path());
    assert_eq!(versions(&files), [(MAIN_VERSION.to_string(), true)]);
    checkpoint(&files, "Mix A", 100).expect("a checkpoint");
    assert_eq!(versions(&files), [("Mix A".to_string(), false), (MAIN_VERSION.to_string(), true)]);
    assert_eq!(
        checkpoint(&files, "Mix A", 101),
        Err(ProjectFileError::VersionExists { name: "Mix A".into() })
    );
    assert_eq!(checkpoint(&files, " ", 101), Err(ProjectFileError::NoName));
    let ProjectFileAnswer::SongFile(Some(song)) = files.read(ProjectFileQuery::GetSongFile) else {
        panic!("a song is open")
    };
    assert_eq!((song.title.as_str(), song.version.as_str()), ("Song", MAIN_VERSION));
}

/// Pruning lets go of the older automatic checkpoints, never a person's;
/// a dry run says so and lets go of nothing.
pub fn pruning_lets_go_of_older_automatic_checkpoints<F: ProjectFiles>(new: impl Fn(&Path) -> F) {
    let folder = tempfile::tempdir().expect("a folder");
    let files = new(folder.path());
    for (n, name) in [
        "Before QUANTIZE 2026-01-01 10:00",
        "Before QUANTIZE 2026-01-02 10:00",
        "Mix A",
        "Before QUANTIZE 2026-01-03 10:00",
    ]
    .into_iter()
    .enumerate()
    {
        checkpoint(&files, name, 100 + n as i64).expect("a checkpoint");
    }
    let prune = |dry_run| ProjectFileAction::PruneCheckpoints {
        keep: Some(1),
        older_than_days: None,
        dry_run,
    };
    let Ok(FileDone::Pruned(dry)) = files.run(prune(true), When(200)) else {
        panic!("a dry run")
    };
    assert_eq!(
        dry.removed,
        ["Before QUANTIZE 2026-01-02 10:00", "Before QUANTIZE 2026-01-01 10:00"]
    );
    assert_eq!(versions(&files).len(), 5, "a dry run lets go of nothing");
    let Ok(FileDone::Pruned(pruned)) = files.run(prune(false), When(200)) else {
        panic!("a prune")
    };
    assert_eq!(pruned.removed, dry.removed);
    let left: Vec<String> = versions(&files).into_iter().map(|(name, _)| name).collect();
    assert_eq!(left, ["Before QUANTIZE 2026-01-03 10:00", "Mix A", MAIN_VERSION]);
    let neither = ProjectFileAction::PruneCheckpoints {
        keep: None,
        older_than_days: None,
        dry_run: false,
    };
    assert_eq!(files.run(neither, When(201)), Err(ProjectFileError::PruneByWhat));
}

/// Opening a version names one there is; a backup is read back whole.
pub fn opens_and_backups_keep_the_rules<F: ProjectFiles>(new: impl Fn(&Path) -> F) {
    let folder = tempfile::tempdir().expect("a folder");
    let files = new(folder.path());
    let open = |name: Option<&str>| ProjectFileAction::OpenSession {
        name: name.map(String::from),
        path: None,
    };
    assert_eq!(files.run(open(None), When(1)), Err(ProjectFileError::OpenWhat));
    assert_eq!(
        files.run(open(Some("Nope")), When(1)),
        Err(ProjectFileError::NoSuchVersion { name: "Nope".into() })
    );
    let to = folder.path().join("Backups").display().to_string();
    let Ok(FileDone::Backup(report)) = files.run(ProjectFileAction::BackupSession { to: Some(to.clone()) }, When(1_700_000_000)) else {
        panic!("a backup")
    };
    assert!(report.check.ok, "{report:?}");
    assert!(report.path.starts_with(&to), "{} is in {to}", report.path);
}

/// Each promise is a test in the crate that calls this.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {
        /// The project-file contract's promises (`project-file-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn a_checkpoint_is_a_version() {
                $crate::a_checkpoint_is_a_version($new);
            }

            #[test]
            fn pruning_lets_go_of_older_automatic_checkpoints() {
                $crate::pruning_lets_go_of_older_automatic_checkpoints($new);
            }

            #[test]
            fn opens_and_backups_keep_the_rules() {
                $crate::opens_and_backups_keep_the_rules($new);
            }
        }
    };
}
