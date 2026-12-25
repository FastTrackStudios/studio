//! Keeping copies of one document identical across devices, whatever the
//! document is and however the bytes travel.
//!
//! - [`Update`] and [`Version`]: opaque bytes. An update is changes to a
//!   document; a version says what a copy has. Only the document knows what
//!   is inside either, so a Loro document implements this, and so does a
//!   test's `Vec` of numbers (`sync-fake`).
//! - [`SharedDocument`]: the service a copy offers: what it has, what
//!   another copy lacks, and taking in what arrived.
//! - [`Hold`]: the per-device lock (old `SESSION_TOGETHER_LOCK`), as a
//!   value with its actions ([`SyncAction`]) and rule ([`Hold::apply`]).
//!
//! **One case for everything that goes wrong** (the guide's
//! `collaboration/one-session-every-device.md`): a lost message, a device
//! that was offline for an hour, and a newcomer with nothing are the same.
//! Each copy says what it has now and then ([`SharedDocument::version`]);
//! whoever has more answers with what's missing
//! ([`SharedDocument::updates_since`]). A newcomer's version is
//! [`Version::NOTHING`], so the answer is everything.
//!
//! **What every copy promises** (`sync-conformance`): copies that have
//! taken in the same updates are identical, in whatever order the updates
//! came, late or twice; `updates_since` sends exactly what's missing and
//! then nothing; bytes that aren't an update or a version are refused,
//! never trusted, and change nothing; and many copies making random edits
//! over a network that loses a fifth of its messages end identical after a
//! round of version exchanges.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::vec::Vec;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Changes to a document, as bytes: what one copy sends the others.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct Update(pub Vec<u8>);

/// What a copy has, as bytes: sent so others can answer with what it lacks.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct Version(pub Vec<u8>);

impl Version {
    /// A copy with nothing: a newcomer's version. Every document reads the
    /// empty version as nothing, so the answer to it is everything.
    pub const NOTHING: Version = Version(Vec::new());
}

/// Why updates or a version were refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum SyncError {
    /// The `index`th of the updates given isn't an update of this
    /// document. The others were taken in.
    #[error("update {index} of those given isn't an update of this document")]
    NotAnUpdate { index: usize },
    #[error("that isn't a version of this document")]
    NotAVersion,
    #[error("this device is already locked")]
    AlreadyLocked,
    #[error("this device isn't locked")]
    NotLocked,
}

/// One copy of a shared document, as the session sees it: bytes in, bytes
/// out. Edits are made through the document's own actions, which hand back
/// the update to send (`ProjectDocument::execute_all`); this is everything
/// else a copy does for the others.
#[architect::service]
pub trait SharedDocument {
    /// What this copy has. Cheap: sent every couple of seconds.
    #[traced(skip)]
    fn version(&self) -> Version;

    /// What this copy has that a copy at `theirs` lacks, or `None` when it
    /// has nothing they lack. [`Version::NOTHING`] gets everything.
    fn updates_since(&self, theirs: Version) -> Result<Option<Update>, SyncError>;

    /// Take in updates from other copies, as one batch. Each that is an
    /// update is taken in, once however often it comes; the first that
    /// isn't is the error, and changes nothing.
    fn receive(&self, updates: Vec<Update>) -> Result<(), SyncError>;

    /// What this copy made of its own as it took updates in (something of
    /// ours that theirs took the place of, put back elsewhere), handed over
    /// once: nobody else has it, so it's sent on at once.
    #[traced(skip)]
    fn put_back(&self) -> Option<Update>;
}

/// The per-device lock: old Studio's `Hold` (`session-sync/src/hold.rs`).
/// Live, an edit here goes out at once and an edit from anyone else is
/// taken in as it arrives. Locked, both wait: what arrives is held, and
/// what's edited here stays here. Unlocking hands both over, this
/// device's first, and the copies merge as any two do.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Hold {
    pub locked: bool,
    /// Updates that arrived while locked, in order.
    incoming: Vec<Update>,
    /// Updates made here while locked, in order.
    outgoing: Vec<Update>,
}

/// What a lock kept back, handed over as it's lifted.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Held {
    /// Made here while locked: send these.
    pub outgoing: Vec<Update>,
    /// Arrived while locked: take these in.
    pub incoming: Vec<Update>,
}

impl Hold {
    /// An update arrived: the update to take in now, or `None` when it's
    /// held.
    pub fn arrived(&mut self, update: Update) -> Option<Update> {
        if self.locked {
            self.incoming.push(update);
            None
        } else {
            Some(update)
        }
    }

    /// An update was made here: the update to send now, or `None` when
    /// it's held.
    pub fn made(&mut self, update: Update) -> Option<Update> {
        if self.locked {
            self.outgoing.push(update);
            None
        } else {
            Some(update)
        }
    }

    /// How many updates each way are waiting.
    pub fn waiting(&self) -> (usize, usize) {
        (self.outgoing.len(), self.incoming.len())
    }

    /// The hold after `action`, with what it hands over, or why it's
    /// refused.
    pub fn apply(&self, action: &SyncAction) -> Result<(Hold, Held), SyncError> {
        match action {
            SyncAction::Lock => {
                if self.locked {
                    return Err(SyncError::AlreadyLocked);
                }
                Ok((
                    Hold {
                        locked: true,
                        ..Hold::default()
                    },
                    Held::default(),
                ))
            }
            SyncAction::Unlock => {
                if !self.locked {
                    return Err(SyncError::NotLocked);
                }
                Ok((
                    Hold::default(),
                    Held {
                        outgoing: self.outgoing.clone(),
                        incoming: self.incoming.clone(),
                    },
                ))
            }
        }
    }
}

/// Everything anyone can do to how this device syncs. As JSON
/// `{"action": "lock"}`. Old `SESSION_TOGETHER_LOCK` (`locked` true or
/// false).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum SyncAction {
    /// Stop syncing: others' edits wait, this device's stay here.
    Lock,
    /// Sync again: this device's edits go out, the others' come in.
    Unlock,
}

/// The JSON Schema of [`SyncAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(SyncAction)
}

#[cfg(test)]
mod tests {
    mod old_session_sync;

    extern crate std;
    use std::vec;

    use super::*;

    fn update(n: u8) -> Update {
        Update(vec![n])
    }

    #[test]
    fn live_passes_everything_straight_through() {
        let mut hold = Hold::default();
        assert_eq!(hold.arrived(update(1)), Some(update(1)));
        assert_eq!(hold.made(update(2)), Some(update(2)));
        assert_eq!(hold.waiting(), (0, 0));
    }

    #[test]
    fn locking_holds_both_ways_and_unlocking_hands_them_over() {
        let (mut hold, held) = Hold::default().apply(&SyncAction::Lock).unwrap();
        assert_eq!(held, Held::default());
        assert_eq!(hold.arrived(update(1)), None);
        assert_eq!(hold.made(update(2)), None);
        assert_eq!(hold.arrived(update(3)), None);
        assert_eq!(hold.waiting(), (1, 2));
        let (hold, held) = hold.apply(&SyncAction::Unlock).unwrap();
        assert_eq!(
            held,
            Held {
                outgoing: vec![update(2)],
                incoming: vec![update(1), update(3)],
            }
        );
        assert_eq!(hold, Hold::default(), "live again, nothing waiting");
    }

    #[test]
    fn locking_twice_and_unlocking_what_isnt_locked_are_refused() {
        let (locked, _) = Hold::default().apply(&SyncAction::Lock).unwrap();
        assert_eq!(locked.apply(&SyncAction::Lock), Err(SyncError::AlreadyLocked));
        assert_eq!(Hold::default().apply(&SyncAction::Unlock), Err(SyncError::NotLocked));
    }

    #[test]
    fn nothing_is_the_empty_version_and_bytes_read_as_json_arrays() {
        assert_eq!(Version::NOTHING, Version::default());
        assert_eq!(serde_json::to_string(&Update(vec![1, 2])).unwrap(), "[1,2]");
        let action: SyncAction = serde_json::from_str(r#"{"action": "unlock"}"#).unwrap();
        assert_eq!(action, SyncAction::Unlock);
        assert_eq!(
            serde_json::to_value(SyncError::NotAVersion).unwrap(),
            serde_json::json!({"error": "not_a_version"})
        );
    }
}
