//! A track's automation mode: one per track and one for the master, read
//! by every envelope the track owns (its strip's, its sends', its effects',
//! its items'). Which envelopes a writing mode writes is each envelope's
//! arm. A per-person override (REAPER's global automation override) is not
//! document state: it lives with the writer (automation 07).

use alloc::{collections::BTreeMap, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

use crate::Mode;

/// Whose mode: a track's, or the master's. As JSON `{"track": 1}` or
/// `"master"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ModeOwner {
    Track(TrackId),
    Master,
}

/// One owner's mode, as saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OwnedMode {
    pub owner: ModeOwner,
    pub mode: Mode,
}

/// Every track's mode that isn't the default ([`Mode::TrimRead`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(from = "Vec<OwnedMode>", into = "Vec<OwnedMode>")]
pub struct TrackModes {
    modes: BTreeMap<ModeOwner, Mode>,
}

impl TrackModes {
    /// `owner`'s mode: what it was set to, or trim-read.
    #[must_use]
    pub fn mode_of(&self, owner: ModeOwner) -> Mode {
        self.modes.get(&owner).copied().unwrap_or_default()
    }

    /// Set `owner`'s mode; the default is kept as no entry, so a document
    /// never holds a mode nobody chose.
    pub fn set(&mut self, owner: ModeOwner, mode: Mode) {
        if mode == Mode::default() {
            self.modes.remove(&owner);
        } else {
            self.modes.insert(owner, mode);
        }
    }

    /// Every mode set, in owner order.
    pub fn iter(&self) -> impl Iterator<Item = OwnedMode> + '_ {
        self.modes.iter().map(|(owner, mode)| OwnedMode {
            owner: *owner,
            mode: *mode,
        })
    }

    /// The modes of the owners `keep` says are still there.
    #[must_use]
    pub fn retain(&self, keep: impl Fn(ModeOwner) -> bool) -> TrackModes {
        TrackModes {
            modes: self
                .modes
                .iter()
                .filter(|(owner, _)| keep(**owner))
                .map(|(owner, mode)| (*owner, *mode))
                .collect(),
        }
    }
}

impl From<Vec<OwnedMode>> for TrackModes {
    fn from(saved: Vec<OwnedMode>) -> TrackModes {
        let mut modes = TrackModes::default();
        for owned in saved {
            modes.set(owned.owner, owned.mode);
        }
        modes
    }
}

impl From<TrackModes> for Vec<OwnedMode> {
    fn from(modes: TrackModes) -> Vec<OwnedMode> {
        modes.iter().collect()
    }
}

/// The mode an old save's envelopes give their owner: the most frequent
/// among them (ties go to the first saved), never `Off` (an envelope saved
/// off is bypassed instead, `Envelope::bypassed`). `None` with none.
pub(crate) fn most_frequent(modes: impl IntoIterator<Item = Mode>) -> Option<Mode> {
    let mut counts: Vec<(Mode, usize)> = Vec::new();
    for mode in modes.into_iter().filter(|mode| *mode != Mode::Off) {
        match counts.iter_mut().find(|(seen, _)| *seen == mode) {
            Some((_, count)) => *count += 1,
            None => counts.push((mode, 1)),
        }
    }
    // `max_by_key` keeps the last of equals: walk backwards so ties go to the first.
    counts.into_iter().rev().max_by_key(|(_, count)| *count).map(|(mode, _)| mode)
}
