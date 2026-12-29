//! A song's folder back where it was, after its drive was gone.
//!
//! What had the history file open went with the drive: the file is the same,
//! the way to it isn't, and the drive may have come back under another
//! number. So it's opened again. Is it this song, at a version the open one
//! already has all of, it takes what it lacks and the song goes on in it.
//! One that isn't, or that was changed elsewhere meanwhile, is left as it
//! is, and the edits stay in the open song, to be saved as a copy.

use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

use loro_project::LoroProject;

use crate::{
    FileId, Folder, HISTORY, Upto,
    disk::{Stamp, stamp},
    file_id, fresh_peer,
    store::{Store, StoreResult},
};

/// What's known of a folder that was gone, on the writer's thread and off it.
#[derive(Clone, Default)]
pub(crate) struct Return(Arc<Mutex<Seen>>);

#[derive(Default)]
struct Seen {
    /// Being looked for: once at a time, however long the disk takes.
    looking: bool,
    /// There was no history file, for a while at least.
    was_gone: bool,
    /// The one there isn't to be written in, as it was then.
    not_ours: Option<(FileId, Stamp)>,
    /// Open again, the file with this number.
    opened: Option<FileId>,
}

impl Return {
    fn seen(&self) -> MutexGuard<'_, Seen> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The history file looked for at its place, on the writer's thread.
struct Look {
    path: PathBuf,
    /// The number of the file that was open.
    was: Option<FileId>,
    /// Whether that one takes nothing.
    refused: bool,
    /// The open song's version.
    ours: Vec<u8>,
    seen: Return,
    confirmed: Arc<Mutex<Upto>>,
    append_failed: Arc<AtomicBool>,
}

impl Folder {
    /// Try again what wasn't written, in the history file as it's found at
    /// its place now. `ours` is the open song's version, `refused` whether
    /// the file it has open takes nothing.
    pub(crate) fn look_for_the_file(&self, ours: Vec<u8>, refused: bool) {
        if std::mem::replace(&mut self.back_again.seen().looking, true) {
            return;
        }
        let look = Look {
            path: self.path.join(HISTORY),
            was: self.file,
            refused,
            ours,
            seen: self.back_again.clone(),
            confirmed: self.confirmed.clone(),
            append_failed: self.append_failed.clone(),
        };
        self.store.retry_in(move |store| {
            let is_open_again = look.at(store);
            look.seen.seen().looking = false;
            is_open_again
        });
    }

    /// Whether it was opened again since this was last asked. That file is
    /// the song's from here on, and what it lacks is still to be kept in it.
    pub(crate) fn opened_again(&mut self) -> bool {
        let Some(file) = self.back_again.seen().opened.take() else {
            return false;
        };
        self.file = Some(file);
        true
    }
}

impl Look {
    /// Whether `store` goes on in the file that's there now.
    fn at(&self, store: &Store) -> bool {
        let Some(now) = file_id(&self.path) else {
            self.seen.seen().was_gone = true;
            return false;
        };
        let is_other = self.was != Some(now);
        // The same one refuses for a reason of its own (a full disk), unless
        // it was gone meanwhile.
        let to_open = is_other || self.refused && self.seen.seen().was_gone;
        if !to_open || self.seen.seen().not_ours == Some((now, stamp(&self.path))) {
            return false;
        }
        if !is_other {
            // The library gives out the one it has of a file, which is dead.
            store.close();
        }
        let (file, theirs) = match Store::open(&self.path).and_then(|file| version_of(&file).map(|version| (file, version))) {
            Ok(found) => found,
            Err(why) => {
                tracing::warn!(%why, path = %self.path.display(), "the history file is back, and doesn't open");
                return false;
            }
        };
        let Some(theirs) = theirs.filter(|theirs| LoroProject::covers(&self.ours, theirs)) else {
            tracing::warn!(path = %self.path.display(), "what's in the song's place isn't the song as it was: left alone");
            drop(file);
            self.seen.seen().not_ours = Some((now, stamp(&self.path)));
            return false;
        };
        store.go_on_in(file);
        // Before any append there was: one still queued comes after what's missing.
        *self.confirmed.lock().unwrap_or_else(PoisonError::into_inner) = Upto {
            append: 0,
            version: theirs,
        };
        self.append_failed.store(true, Ordering::Release);
        *self.seen.seen() = Seen {
            opened: Some(now),
            ..Seen::default()
        };
        tracing::info!(path = %self.path.display(), "the song's drive is back: its history is open again");
        true
    }
}

/// The version of the song in `file`; none where there's nothing in it, or
/// it doesn't read.
fn version_of(file: &Store) -> StoreResult<Option<Vec<u8>>> {
    let all = file.load()?.all();
    let version = LoroProject::restore(fresh_peer(), &all).ok().map(|song| song.version());
    // One byte: nobody ever did anything.
    Ok(version.filter(|version| version.len() > 1))
}
