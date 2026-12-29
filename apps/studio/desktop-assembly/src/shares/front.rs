//! Which song is in front: whoever may hear one song alone hears silence as
//! long as it's another.
//!
//! - It's silent at once, and for sure: sound is read first, and the engine
//!   asked after it whether the same song is still open ([`Stage::turn`],
//!   which moves before anything of another song is made). However the song
//!   was changed, nothing of the next one is in what was read before.
//! - It's heard again only when the engine says the song is in and the last one gone
//!   ([`Stage::heard`]), and [`RINGS`] later. That's looked at a few times a
//!   second, off the audio thread, and only while a song's link is answered.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// The song open on this machine, as its engine knows.
pub trait Stage: Send + Sync {
    /// Another number once another song takes the open one's place, before
    /// any of it is heard; none while what's heard is no song of this machine's.
    fn turn(&self) -> Option<u64>;
    /// The song that's heard, once it's in; none while that isn't known.
    /// Never waits.
    fn heard(&self) -> Option<SongHeard>;
}

/// The song that's heard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SongHeard {
    /// [`Stage::turn`] of it.
    pub turn: u64,
    pub folder: PathBuf,
    /// The device's frame it begins on.
    pub from: u64,
}

/// What a song may still leave ringing in the next one, in seconds.
const RINGS: u64 = 1;
const LOOKS: Duration = Duration::from_millis(100);

pub(super) struct Front {
    stage: Arc<dyn Stage>,
    mix: live_tap::Outgoing,
    rate: u32,
    is_looked_at: AtomicBool,
    now: Mutex<Option<InFront>>,
}

struct InFront {
    song: SongHeard,
    /// Its folder as the disk names it: one is reached by several paths.
    folder: PathBuf,
    /// The first of the device's frames that's its own.
    since: u64,
    /// How far the device had got when that was worked out.
    at: u64,
}

impl Front {
    pub(super) fn new(stage: Arc<dyn Stage>, mix: live_tap::Outgoing, rate: u32) -> Front {
        Front {
            stage,
            mix,
            rate,
            is_looked_at: AtomicBool::new(false),
            now: Mutex::default(),
        }
    }

    /// Whether nobody looked at it before: whoever asks does, from now on.
    pub(super) fn begins(&self) -> bool {
        !self.is_looked_at.swap(true, Ordering::AcqRel)
    }

    /// Whether what was made from the frame `clock` on, and has been read
    /// before this is asked, is the song in `folder` and nothing else.
    pub(super) fn is_in(&self, folder: &Path, clock: u64) -> bool {
        // In this order: whatever song this is the turn of was open while
        // all of that was made, if it was in by `since`.
        let turn = self.stage.turn();
        let now = self.now.lock().unwrap_or_else(PoisonError::into_inner);
        now.as_ref()
            .is_some_and(|now| Some(now.song.turn) == turn && now.folder == folder && clock >= now.since)
    }

    /// See what's in front.
    pub(super) fn look(&self) {
        let is_a_song = self.stage.turn().is_some();
        let heard = self.stage.heard();
        let at = self.mix.end();
        let mut now = self.now.lock().unwrap_or_else(PoisonError::into_inner);
        if !is_a_song {
            *now = None;
            return;
        }
        // Not known just now: what was in front is, for as long as it's its turn.
        let Some(song) = heard else { return };
        // The device's clock begins anew when it's opened again.
        let is_known = now
            .as_ref()
            .is_some_and(|now| now.song.turn == song.turn && now.song.folder == song.folder && at >= now.at);
        if is_known {
            return;
        }
        *now = Some(InFront {
            folder: whole(&song.folder),
            since: at.max(song.from) + RINGS * u64::from(self.rate),
            at,
            song,
        });
    }
}

/// Look at `front` for as long as somebody has it.
pub(super) async fn keep_looking(front: Weak<Front>) {
    while let Some(front) = front.upgrade() {
        // Nobody reads it: there's no link for a song now.
        if front.mix.readers() > 0 {
            front.look();
        }
        drop(front);
        tokio::time::sleep(LOOKS).await;
    }
}

/// `folder` as the disk names it.
pub(super) fn whole(folder: &Path) -> PathBuf {
    std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf())
}
