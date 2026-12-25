//! The song played here: Signal's own transport while no show is followed.
//! What plays it ([`SongPlayer`]) is the app's, an engine on a thread of its
//! own; this is what the window asks of it and hears back.

use std::path::PathBuf;

use setlist::{EntryId, Hearing};
use song_key::Key;

/// A song to play.
#[derive(Debug, Clone, PartialEq)]
pub struct Asked {
    pub entry: EntryId,
    /// Its `.session`, its recordings beside it. Read, never written.
    pub session: PathBuf,
    /// From here, seconds; at its end or past it, from its start.
    pub from: f64,
    /// The part of the session it is: from its start to its end, when the set
    /// names one (a session may hold several songs), else to the last thing in it.
    pub part: (f64, Option<f64>),
    /// Its tracks or its reference, as the set says.
    pub hear: Hearing,
    /// The key the set plays it in; `None`: as its file has it.
    pub key: Option<InKey>,
}

/// A song moved to a set's key.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InKey {
    pub key: Key,
    /// The song's own, as the library has it: for a session that doesn't say.
    pub own: Option<Key>,
}

/// Where the song is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Now {
    pub entry: EntryId,
    pub seconds: f64,
    pub playing: bool,
}

/// Plays one song at a time beside the rig. Every call returns at once.
pub trait SongPlayer {
    fn play(&self, song: Asked);
    /// Stopped where it is.
    fn stop(&self);
    fn seek(&self, seconds: f64);
    /// Stopped, and no song on: another was chosen, or a show is followed.
    fn forget(&self);
    /// The song on, playing or stopped; `None` before any and after [`forget`](Self::forget).
    fn now(&self) -> Option<Now>;
}
