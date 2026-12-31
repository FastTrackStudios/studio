//! Another copy of the song open, worked on elsewhere: what it would change
//! here, in words, and brought in ([`session_history::AnotherCopy`]).

use std::path::Path;

use project_file::{CopyCompared, CopyMerged, ProjectFileError};
use session_history::CopyError;
use telemetry::metric;

use crate::{
    Engine,
    song_differences::{changed_in_both, differences},
};

fn refused(path: &Path) -> impl Fn(CopyError) -> ProjectFileError + '_ {
    move |why| match why {
        CopyError::NoSong => ProjectFileError::Untitled,
        why => ProjectFileError::CopyRefused {
            path: path.display().to_string(),
            why: why.to_string(),
        },
    }
}

impl Engine {
    /// What the copy of the song at `path` would change here. Reads a whole
    /// song and puts two together: never on a window's thread.
    ///
    /// # Errors
    ///
    /// Why it can't be brought in, in words.
    #[tracing::instrument(skip_all, name = "song.compare_copy")]
    pub fn compare_copy(&self, path: &Path) -> Result<CopyCompared, ProjectFileError> {
        let copy = self.session.look_at_copy(path).map_err(refused(path))?;
        let (here, both) = copy.here_and_both();
        let (base, ours, theirs) = copy.three_ways();
        Ok(CopyCompared {
            steps: u32::try_from(copy.steps).unwrap_or(u32::MAX),
            since: copy.since,
            until: copy.until,
            changes: if copy.is_nothing_new() {
                Vec::new()
            } else {
                differences(here, both)
            },
            both_changed: changed_in_both(base, ours, theirs),
            seen: copy.seen(),
        })
    }

    /// Bring that copy in as `by`'s doing, as it was `seen` when it was
    /// compared: one step, which the song's history goes back from.
    ///
    /// # Errors
    ///
    /// As [`compare_copy`](Self::compare_copy), or it was changed since; then
    /// nothing changed here.
    #[tracing::instrument(skip_all, name = "song.merge_copy")]
    pub fn merge_copy(&self, path: &Path, seen: Option<&str>, by: session::Author) -> Result<CopyMerged, ProjectFileError> {
        let taken = self.session.take_copy(path, seen);
        let outcome = if taken.is_ok() { "merged" } else { "refused" };
        tracing::info!({ metric::SONG_COPIES_MERGED } = 1, outcome, "another copy of the song");
        let taken = taken.map_err(refused(path))?;
        self.record_change(by, vec!["project_file.merge_copy".into()], None);
        Ok(CopyMerged {
            before: taken.before,
            media: u32::try_from(taken.media).unwrap_or(u32::MAX),
        })
    }
}
