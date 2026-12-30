//! The files asked about, looked at again: one that wasn't here has come (a
//! stem synced while its song is open, a drive plugged back in), or one
//! read before was written over (a stem bounced again). Whoever plays them
//! is told once the file has stopped growing, as a load that ended is, so
//! it's heard without opening the song again.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
    time::SystemTime,
};

use media::Window;

use crate::loads::{Held, Loads};

/// A file's length and when it was written: another, another recording.
type Stamp = (u64, Option<SystemTime>);

/// A file as last looked at.
pub(crate) struct Seen {
    /// Its stamp then; none when it isn't here.
    now: Option<Stamp>,
    /// The stamp of what was read from it, if it was ever here.
    read: Option<Stamp>,
    /// It has been gone since whoever plays it was last told.
    was_gone: bool,
}

fn stamp(path: &Path) -> Option<Stamp> {
    let file = std::fs::metadata(path).ok().filter(std::fs::Metadata::is_file)?;
    Some((file.len(), file.modified().ok()))
}

impl Seen {
    pub(crate) fn first(path: &Path) -> Seen {
        let now = stamp(path);
        Seen {
            now,
            read: now,
            was_gone: now.is_none(),
        }
    }

    pub(crate) fn here(&self) -> bool {
        self.now.is_some()
    }

    /// Looked at again, `now`: what's new, once it's the same twice
    /// running (a file still being copied grows from look to look).
    fn again(&mut self, now: Option<Stamp>) -> News {
        let settled = now.is_some() && now == self.now;
        self.now = now;
        if now.is_none() {
            self.was_gone = true;
        }
        if !settled {
            return News::None;
        }
        let changed = now != self.read;
        let came = std::mem::take(&mut self.was_gone);
        self.read = now;
        match (changed, came) {
            (true, _) => News::Changed,
            (false, true) => News::Back,
            (false, false) => News::None,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum News {
    None,
    /// Here again, as it was.
    Back,
    /// Here with something not read yet.
    Changed,
}

/// What a look again keeps fresh, held weakly: gone with the store.
pub(crate) struct Watch {
    pub(crate) seen: Weak<Mutex<HashMap<PathBuf, Seen>>>,
    pub(crate) loaded: Weak<Mutex<HashMap<PathBuf, Arc<media::Decoded>>>>,
    pub(crate) ready: Weak<Mutex<HashMap<PathBuf, Arc<Window>>>>,
    pub(crate) whole: Weak<Mutex<HashMap<PathBuf, u64>>>,
    pub(crate) opened: Weak<Mutex<HashMap<PathBuf, Vec<Weak<Window>>>>>,
    /// Files this long or longer are streamed, never held whole.
    pub(crate) longer_than: Option<u64>,
    pub(crate) loads: Weak<Loads>,
    pub(crate) rate: u32,
    pub(crate) quality: crate::Quality,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Watch {
    /// Each file looked at once more, off the locks. False once the store
    /// is gone.
    pub(crate) fn look(&self) -> bool {
        let Some(seen) = self.seen.upgrade() else { return false };
        let paths: Vec<PathBuf> = lock(&seen).keys().cloned().collect();
        let looked: Vec<(PathBuf, Option<Stamp>)> = paths
            .into_iter()
            .map(|path| {
                let now = stamp(&path);
                (path, now)
            })
            .collect();
        let news: Vec<(PathBuf, News)> = {
            let mut seen = lock(&seen);
            looked
                .into_iter()
                .filter_map(|(path, now)| {
                    let news = seen.get_mut(&path)?.again(now);
                    (news != News::None).then_some((path, news))
                })
                .collect()
        };
        drop(seen);
        if news.is_empty() {
            return true;
        }
        let (Some(loaded), Some(ready), Some(whole), Some(opened), Some(loads)) = (
            self.loaded.upgrade(),
            self.ready.upgrade(),
            self.whole.upgrade(),
            self.opened.upgrade(),
            self.loads.upgrade(),
        ) else {
            return false;
        };
        for (path, _) in news.iter().filter(|(_, news)| *news == News::Changed) {
            lock(&ready).remove(path);
            lock(&whole).remove(path);
            for window in lock(&opened).remove(path).unwrap_or_default() {
                if let Some(window) = window.upgrade() {
                    window.outdate();
                }
            }
            self.read_again(&loaded, path);
        }
        let came: Vec<PathBuf> = news.into_iter().map(|(path, _)| path).collect();
        loads.came(&came);
        true
    }

    /// Whether `path` is long enough to be streamed.
    fn streamed(&self, path: &Path) -> bool {
        use media::Frames as _;
        let Some(longer_than) = self.longer_than.filter(|_| crate::is_riff_wave(path)) else {
            return false;
        };
        crate::stream::WavFrames::open(path)
            .is_ok_and(|file| file.frames() * u64::from(self.rate) / u64::from(file.rate().max(1)) >= longer_than)
    }

    /// What was loaded for `path` (its proxy's, or what it held before)
    /// stays until the file is read: it may be playing.
    fn read_again(&self, loaded: &Held, path: &Path) {
        if !lock(loaded).contains_key(path) {
            return;
        }
        if self.streamed(path) {
            // Read as it plays from the follow this look ends in.
            lock(loaded).remove(path);
            return;
        }
        match crate::decode(path, self.rate, self.quality) {
            Ok(decoded) => {
                lock(loaded).insert(path.to_path_buf(), decoded);
            }
            Err(why) => tracing::warn!(path = %path.display(), %why, "a file written again doesn't read: as it was"),
        }
    }
}
