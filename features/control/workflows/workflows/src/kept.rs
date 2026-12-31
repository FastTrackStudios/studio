//! Runs kept in the song's folder: `workflows/<run>.json`, one a file, so a
//! run goes where the song goes and is there tomorrow.

use std::path::{Path, PathBuf};

use crate::{Run, WorkflowError};

/// The folder in the song's.
pub const FOLDER: &str = "workflows";
/// The longest file read as a run.
const LONGEST: u64 = 1 << 20;

fn file(song: &Path, run: u64) -> PathBuf {
    song.join(FOLDER).join(format!("{run}.json"))
}

/// Every run kept in `song`, the first first. What isn't one is passed over.
#[must_use]
pub fn runs(song: &Path) -> Vec<Run> {
    let Ok(files) = std::fs::read_dir(song.join(FOLDER)) else {
        return Vec::new();
    };
    let mut runs: Vec<Run> = files
        .filter_map(|file| {
            let file = file.ok()?.path();
            let run: u64 = file.file_name()?.to_str()?.strip_suffix(".json")?.parse().ok()?;
            read(song, run)
        })
        .collect();
    runs.sort_by_key(|run| run.run);
    runs
}

/// Run `run` of `song`.
#[must_use]
pub fn read(song: &Path, run: u64) -> Option<Run> {
    let file = file(song, run);
    let small = std::fs::metadata(&file).is_ok_and(|about| about.is_file() && about.len() <= LONGEST);
    let read: Run = small.then(|| serde_json::from_slice(&std::fs::read(&file).ok()?).ok())??;
    (read.run == run).then_some(read)
}

/// `run` kept as it is now, whole or not at all.
///
/// # Errors
/// The folder couldn't be written.
pub fn write(song: &Path, run: &Run) -> Result<(), WorkflowError> {
    let not = |why: &dyn std::fmt::Display| WorkflowError::NotKept { why: why.to_string() };
    let to = file(song, run.run);
    let beside = to.with_extension("json.new");
    let text = serde_json::to_vec_pretty(run).map_err(|why| not(&why))?;
    std::fs::create_dir_all(song.join(FOLDER))
        .and_then(|()| std::fs::write(&beside, text))
        .and_then(|()| std::fs::rename(&beside, &to))
        .map_err(|why| not(&why))
}
