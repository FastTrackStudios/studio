//! A shared document for tests, in memory: a grow-only set of edits, each
//! numbered by the copy that made it. Versions and updates are bytes, as a
//! real document's are, so a session, a carrier or a repair loop is tested
//! against something that behaves like one: updates arrive late, twice or
//! out of order, and an edit whose earlier ones from the same copy haven't
//! arrived waits for them (as a CRDT's would) before it counts.
//!
//! It keeps the contract's promises (`sync-conformance`).

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Mutex, MutexGuard, PoisonError},
};

use sync::{SharedDocument, SyncError, Update, Version};

/// The first byte of an update and of a version, so other bytes are refused.
const UPDATE: u8 = 0xD1;
const VERSION: u8 = 0xD2;

/// One edit: which copy made it, its number on that copy, and its value.
type Edit = (u64, u64, u64);

/// One copy of the document.
pub struct FakeDocument {
    peer: u64,
    edits: Mutex<BTreeSet<Edit>>,
}

impl FakeDocument {
    /// A new, empty copy. `peer` is different for every copy.
    pub fn new(peer: u64) -> FakeDocument {
        FakeDocument {
            peer,
            edits: Mutex::new(BTreeSet::new()),
        }
    }

    /// Nothing that holds the lock can panic, so a poisoned lock still holds good edits.
    fn edits(&self) -> MutexGuard<'_, BTreeSet<Edit>> {
        self.edits.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Make an edit here holding `value`. Gives the update to send.
    pub fn edit(&self, value: u64) -> Update {
        let mut edits = self.edits();
        let number = edits
            .iter()
            .filter(|(peer, ..)| *peer == self.peer)
            .map(|(_, number, _)| *number)
            .max()
            .unwrap_or(0)
            + 1;
        let edit = (self.peer, number, value);
        edits.insert(edit);
        encode_update(&[edit])
    }

    /// What the document holds: every edit whose earlier ones (from the same
    /// copy) are all here, by copy and number.
    pub fn state(&self) -> BTreeMap<(u64, u64), u64> {
        let edits = self.edits();
        let have = contiguous(&edits);
        edits
            .iter()
            .filter(|(peer, number, _)| have.get(peer).is_some_and(|last| number <= last))
            .map(|(peer, number, value)| ((*peer, *number), *value))
            .collect()
    }
}

/// For each copy, the last number up to which every edit is here.
fn contiguous(edits: &BTreeSet<Edit>) -> BTreeMap<u64, u64> {
    let mut have: BTreeMap<u64, u64> = BTreeMap::new();
    // In order, by copy then number: each copy's run from 1.
    for (peer, number, _) in edits {
        let last = have.entry(*peer).or_insert(0);
        if *number == *last + 1 {
            *last = *number;
        }
    }
    have.retain(|_, last| *last > 0);
    have
}

fn encode_update(edits: &[Edit]) -> Update {
    let mut bytes = vec![UPDATE];
    for (peer, number, value) in edits {
        for n in [peer, number, value] {
            bytes.extend_from_slice(&n.to_le_bytes());
        }
    }
    Update(bytes)
}

fn decode_update(update: &Update) -> Option<Vec<Edit>> {
    let (&first, rest) = update.0.split_first()?;
    if first != UPDATE || rest.len() % 24 != 0 {
        return None;
    }
    Some(
        rest.as_chunks::<24>()
            .0
            .iter()
            .map(|edit| {
                let n = |at: usize| u64::from_le_bytes(edit[at..at + 8].try_into().expect("eight bytes"));
                (n(0), n(8), n(16))
            })
            .collect(),
    )
}

fn decode_version(version: &Version) -> Option<BTreeMap<u64, u64>> {
    if version.0.is_empty() {
        return Some(BTreeMap::new());
    }
    let (&first, rest) = version.0.split_first()?;
    if first != VERSION || rest.len() % 16 != 0 {
        return None;
    }
    Some(
        rest.as_chunks::<16>()
            .0
            .iter()
            .map(|pair| {
                let n = |at: usize| u64::from_le_bytes(pair[at..at + 8].try_into().expect("eight bytes"));
                (n(0), n(8))
            })
            .collect(),
    )
}

impl SharedDocument for FakeDocument {
    fn version(&self) -> Version {
        let mut bytes = vec![VERSION];
        for (peer, last) in contiguous(&self.edits()) {
            bytes.extend_from_slice(&peer.to_le_bytes());
            bytes.extend_from_slice(&last.to_le_bytes());
        }
        Version(bytes)
    }

    fn updates_since(&self, theirs: Version) -> Result<Option<Update>, SyncError> {
        let theirs = decode_version(&theirs).ok_or(SyncError::NotAVersion)?;
        let missing: Vec<Edit> = self
            .edits()
            .iter()
            .filter(|(peer, number, _)| theirs.get(peer).is_none_or(|last| number > last))
            .copied()
            .collect();
        Ok((!missing.is_empty()).then(|| encode_update(&missing)))
    }

    fn receive(&self, updates: Vec<Update>) -> Result<(), SyncError> {
        let mut refused = None;
        let mut edits = self.edits();
        for (index, update) in updates.iter().enumerate() {
            match decode_update(update) {
                Some(arrived) => edits.extend(arrived),
                None => refused = refused.or(Some(SyncError::NotAnUpdate { index })),
            }
        }
        refused.map_or(Ok(()), Err)
    }

    fn put_back(&self) -> Option<Update> {
        None // Nothing here takes another's place.
    }
}

#[cfg(test)]
mod tests {
    mod conformance;

    use super::*;

    #[test]
    fn an_edit_waits_for_the_ones_before_it_from_the_same_copy() {
        let (cody, carter) = (FakeDocument::new(1), FakeDocument::new(2));
        let first = cody.edit(10);
        let second = cody.edit(20);
        carter.receive(vec![second]).unwrap();
        assert!(carter.state().is_empty(), "the second waits for the first");
        carter.receive(vec![first]).unwrap();
        assert_eq!(carter.state(), cody.state());
        assert_eq!(carter.state().len(), 2);
    }
}
