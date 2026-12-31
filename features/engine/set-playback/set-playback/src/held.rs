//! What's held of the set: each song made ready ahead, inside a budget of
//! memory.
//!
//! - [`Prepared`]: how ready a song is, and why when it isn't.
//! - [`held_ready`]: which songs are held. All of them while the set fits
//!   its budget; otherwise the song it stands on and the [`AHEAD`] after
//!   it, and those asked for by name, each only as far as it still fits.
//!   The song it stands on is always held: it plays.
//! - [`may_prepare`]: whether one more song asked for fits.
//!
//! The budget is of memory alone. A song made ready is parked: it takes no
//! processor time until it's gone to, so there is nothing of it to share out.

use alloc::{string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{SetError, SongId};

/// How many songs after the current one a set over its budget holds.
pub const AHEAD: usize = 2;

/// How ready a song of the set is to be gone to. One that isn't ready is
/// still gone to: it's loaded then.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Prepared {
    /// Its turn hasn't come.
    #[default]
    Waiting,
    Loading,
    /// Going to it reads nothing. `missing`: its recordings that aren't
    /// here, or don't read (they're silent).
    Ready {
        #[serde(default)]
        missing: u32,
    },
    /// Left out, as the set doesn't fit its budget. It takes its turn as
    /// the set comes near it.
    OverBudget,
    /// Let go by name (`release_song`): held again once it's asked for.
    Released,
    /// It couldn't be made ready.
    Failed {
        why: String,
    },
}

impl Prepared {
    /// Whether it takes memory now.
    pub fn is_held(&self) -> bool {
        matches!(self, Prepared::Loading | Prepared::Ready { .. })
    }
}

/// A song of the set, and how ready it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PreparedSong {
    pub song: SongId,
    /// The memory its recordings take while it's held, bytes; none before
    /// it's been worked out.
    #[serde(default)]
    pub bytes: Option<u64>,
    #[serde(flatten)]
    pub prepared: Prepared,
}

/// Every song of the set, and the budget they're held in.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
pub struct SetPrepared {
    /// The most memory the songs held may take, bytes.
    pub budget: u64,
    /// What those held take, bytes.
    pub used: u64,
    pub songs: Vec<PreparedSong>,
}

/// What a song would take, for [`held_ready`]: in the order the set comes
/// to them, the one it stands on first and those behind it last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Need {
    /// Bytes; `None` before it's been worked out.
    pub bytes: Option<u64>,
    /// Asked for by name (`Some(true)`), let go by name (`Some(false)`), or
    /// left to the set.
    pub asked: Option<bool>,
    /// Before the one it stands on.
    pub behind: bool,
}

/// Which of `songs` are held inside `budget` bytes. A song whose need isn't
/// known isn't, and neither is the whole set until every need is.
pub fn held_ready(songs: &[Need], budget: u64) -> Vec<bool> {
    let wanted = |song: &Need| song.asked != Some(false);
    let all = songs
        .iter()
        .enumerate()
        .filter(|(at, song)| *at == 0 || wanted(song))
        .try_fold(0u64, |sum, (_, song)| Some(sum.saturating_add(song.bytes?)));
    if all.is_some_and(|all| all <= budget) {
        return songs.iter().enumerate().map(|(at, song)| at == 0 || wanted(song)).collect();
    }
    let mut held = alloc::vec![false; songs.len()];
    let mut used = 0u64;
    if let Some(first) = songs.first() {
        held[0] = true;
        used = first.bytes.unwrap_or(0);
    }
    let asked = (1..songs.len()).filter(|at| songs[*at].asked == Some(true));
    let next = (1..songs.len())
        .filter(|at| songs[*at].asked.is_none() && !songs[*at].behind)
        .take(AHEAD);
    for at in asked.chain(next) {
        let Some(bytes) = songs[at].bytes else { continue };
        if used.saturating_add(bytes) <= budget {
            used += bytes;
            held[at] = true;
        }
    }
    held
}

/// Whether the song at `song` in `songs` may be asked for by name: it fits
/// beside the one the set stands on and the others asked for.
///
/// # Errors
///
/// [`SetError::OverBudget`], with what it would come to.
pub fn may_prepare(songs: &[Need], song: usize, budget: u64) -> Result<(), SetError> {
    let needs = songs
        .iter()
        .enumerate()
        .filter(|(at, other)| *at == 0 || *at == song || other.asked == Some(true))
        .fold(0u64, |sum, (_, need)| sum.saturating_add(need.bytes.unwrap_or(0)));
    // The one it stands on is held whatever it takes.
    if song == 0 || needs <= budget {
        Ok(())
    } else {
        Err(SetError::OverBudget { needs, has: budget })
    }
}
