//! A song's files for tests, kept by the contract's rules
//! (`project-file-conformance`) and no disk: each action checked by
//! [`ProjectFile::apply`]; a backup reports the path `backup_path` gives,
//! read back whole; pruning lets go of what `prune_plan` says.

use std::sync::{Mutex, MutexGuard, PoisonError};

use project_file::{
    BackupReport, FileDone, ImportReport, IntegrityCheck, ProjectFile, ProjectFileAction, ProjectFileAnswer, ProjectFileError,
    ProjectFileQuery, ProjectFiles, SavedCheck, SongFile, When, backup_path, prune_plan,
};

pub struct MemoryFiles {
    files: Mutex<ProjectFile>,
}

impl MemoryFiles {
    /// A song `title` saved at `path` (its `.session`).
    pub fn saved(title: &str, path: &str) -> MemoryFiles {
        MemoryFiles {
            files: Mutex::new(ProjectFile::default().opened(SongFile::at(title, path, When(0)), When(0))),
        }
    }

    fn files(&self) -> MutexGuard<'_, ProjectFile> {
        self.files.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl ProjectFiles for MemoryFiles {
    fn run(&self, action: ProjectFileAction, now: When) -> Result<FileDone, ProjectFileError> {
        let mut files = self.files();
        let before = files.clone();
        let next = files.apply(&action, now)?;
        let done = match &action {
            ProjectFileAction::BackupSession { to } => {
                let song = before.song.as_ref().and_then(|song| song.path.clone()).unwrap_or_default();
                FileDone::Backup(BackupReport {
                    path: backup_path(&song, to.as_deref(), &now.0.to_string()),
                    bytes: 0,
                    check: IntegrityCheck {
                        ok: true,
                        opened: true,
                        versions: 1,
                        steps: 0,
                        song_loaded: true,
                        why: None,
                    },
                })
            }
            ProjectFileAction::PruneCheckpoints { keep, older_than_days, .. } => {
                let song = before.song.as_ref().ok_or(ProjectFileError::NoSong)?;
                FileDone::Pruned(prune_plan(song, *keep, *older_than_days, now))
            }
            ProjectFileAction::CheckSavedSession { .. } => FileDone::Checked(SavedCheck::default()),
            // Nothing was done anywhere else.
            ProjectFileAction::CompareCopy { .. } => FileDone::Compared(project_file::CopyCompared::default()),
            ProjectFileAction::MergeCopy { .. } => FileDone::Merged(project_file::CopyMerged::default()),
            // The shows are files: nothing kept here.
            ProjectFileAction::ChooseLightShow { .. } => FileDone::Done,
            ProjectFileAction::ImportOldSession { to, .. } | ProjectFileAction::ImportShow { to, .. } => FileDone::Imported(ImportReport {
                folder: to.clone(),
                ..ImportReport::default()
            }),
            // A folder of its own beside the one it's in.
            ProjectFileAction::OpenAsItsOwnSong { path } => {
                let title = project_file::title_of(path);
                let file = format!("{title}/{title}{}", project_file::EXTENSION);
                *files = next.opened(project_file::SongFile::at(title, file.clone(), now), now);
                return Ok(FileDone::Saved { path: file });
            }
            ProjectFileAction::SaveSession { .. } => FileDone::Saved {
                path: next.song.as_ref().and_then(|song| song.path.clone()).unwrap_or_default(),
            },
            ProjectFileAction::OpenSession { name: Some(name), .. } => {
                let mut opened = next.song.clone().ok_or(ProjectFileError::NoSong)?;
                opened.open.clone_from(name);
                *files = next.opened(opened, now);
                return Ok(FileDone::Done);
            }
            ProjectFileAction::NewSession(_) | ProjectFileAction::OpenSession { .. } | ProjectFileAction::CheckpointSession { .. } => {
                FileDone::Done
            }
        };
        *files = next;
        Ok(done)
    }

    fn read(&self, query: ProjectFileQuery) -> ProjectFileAnswer {
        self.files().answer(&query)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved(folder: &std::path::Path) -> MemoryFiles {
        MemoryFiles::saved("Song", &folder.join("Song.session").display().to_string())
    }

    project_file_conformance::suite!(saved);
}
