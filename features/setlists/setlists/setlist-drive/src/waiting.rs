//! What was changed here and isn't on Drive yet, action by action: kept on
//! the device ([`Waiting::to_json`]) so a page closed with no connection
//! loses none, and done again on top when another device's change to the
//! same file came first ([`Waiting::again`]): a set changed on two devices
//! has both, entry by entry.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use setlist::{Details, EntryId, Piece, SetlistAction, SetlistError, SetlistId, SetlistStore};
use text_files::{Files as _, InMemory};

/// One action done here, and what it did.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Made {
    action: SetlistAction,
    /// The entry it added: another device may have given its number to another.
    added: Option<EntryId>,
    /// The files it changed and that aren't written yet, each as it was
    /// after ([`mark`]).
    files: BTreeMap<PathBuf, u64>,
    /// What the entry it's about was: another device may have taken that one
    /// out and given its number to another.
    #[serde(default)]
    about: Option<String>,
}

/// The actions not on Drive yet, in the order they were done.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Waiting {
    made: Vec<Made>,
}

impl Waiting {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.made.is_empty()
    }

    /// `action` done on `store`, to wait until its files are written.
    ///
    /// # Errors
    ///
    /// The store refused it: nothing changed.
    pub(crate) fn act<S: InMemory + SetlistStore>(&mut self, store: &S, action: SetlistAction) -> Result<(), SetlistError> {
        let made = done(store, parted(store, action))?;
        self.made.extend((!made.files.is_empty()).then_some(made));
        Ok(())
    }

    /// `other`'s after these.
    pub(crate) fn join(&mut self, other: Waiting) {
        self.made.extend(other.made);
    }

    /// `path` is on Drive with `text`: what was done up to it no longer waits.
    pub(crate) fn written(&mut self, path: &Path, text: &str) {
        let mark = mark(text);
        let Some(last) = self.made.iter().rposition(|made| made.files.get(path) == Some(&mark)) else {
            return;
        };
        for made in &mut self.made[..=last] {
            made.files.remove(path);
        }
        self.made.retain(|made| !made.files.is_empty());
    }

    /// `path` was read again from Drive into `store` (none: all of it was):
    /// what waited to be written to it done again on top. Those that can't be any more (the
    /// entry was taken out there) are let go, and how many said.
    pub(crate) fn again<S: InMemory + SetlistStore>(&mut self, store: &S, path: Option<&Path>) -> usize {
        let (again, rest): (Vec<Made>, Vec<Made>) = std::mem::take(&mut self.made)
            .into_iter()
            .partition(|made| path.is_none_or(|path| made.files.contains_key(path)));
        self.made = rest;
        // An entry added here may get another number on top of theirs.
        let mut called: BTreeMap<(SetlistId, EntryId), EntryId> = BTreeMap::new();
        let mut lost = 0;
        for was in again {
            let action = renumbered(was.action, &called);
            if was.about.is_some() && about(store, &action) != was.about {
                lost += 1;
                continue;
            }
            let set = subject(&action).map(|(set, _)| set);
            match done(store, action) {
                Ok(now) => {
                    if let (Some(set), Some(was), Some(new)) = (set, was.added, now.added) {
                        called.insert((set, was), new);
                    }
                    self.made.extend((!now.files.is_empty()).then_some(now));
                }
                // Made there too: what was put in it follows.
                Err(SetlistError::SetlistTaken { .. }) => {}
                Err(_) => lost += 1,
            }
        }
        lost
    }

    /// Every file something waits to be written to.
    pub(crate) fn files(&self) -> Vec<PathBuf> {
        let mut files: Vec<PathBuf> = self.made.iter().flat_map(|made| made.files.keys().cloned()).collect();
        files.sort();
        files.dedup();
        files
    }

    /// As the device keeps it.
    #[must_use]
    pub fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    /// What a device kept; none when it doesn't read.
    #[must_use]
    pub fn from_json(json: &[u8]) -> Option<Waiting> {
        serde_json::from_slice(json).ok()
    }
}

/// `action` done on `store`, and what it changed.
fn done<S: InMemory + SetlistStore>(store: &S, action: SetlistAction) -> Result<Made, SetlistError> {
    let texts = || -> BTreeMap<PathBuf, u64> {
        let files = store.in_memory();
        let listed = files.listed().into_iter().filter(|(_, known)| *known);
        listed
            .filter_map(|(path, _)| {
                let text = files.read(&path).ok()?;
                Some((path, mark(&text)))
            })
            .collect()
    };
    let last = |set: &SetlistId| {
        let sets = store.setlists();
        sets.get(set).and_then(|set| set.entries.iter().map(|entry| entry.id).max())
    };
    let adds = match &action {
        SetlistAction::AddEntry { setlist, .. } | SetlistAction::AddReferenceSong { setlist, .. } => Some(setlist.clone()),
        _ => None,
    };
    let (before, about) = (texts(), about(store, &action));
    store.execute(action.clone())?;
    let files = texts().into_iter().filter(|(path, now)| before.get(path) != Some(now)).collect();
    Ok(Made {
        action,
        added: adds.and_then(|set| last(&set)),
        files,
        about,
    })
}

/// What the entry `action` is about is now: its song, or what it's called.
fn about<S: SetlistStore>(store: &S, action: &SetlistAction) -> Option<String> {
    let (set, entry) = subject(action)?;
    let sets = store.setlists();
    Some(match &sets.get(&set)?.entry(entry?)?.piece {
        Piece::Song { song, .. } => song.0.clone(),
        other => other.title(),
    })
}

/// `action`, said as only what it changes: done again, it leaves what
/// another device changed of the rest.
fn parted<S: SetlistStore>(store: &S, action: SetlistAction) -> SetlistAction {
    let now = |set: &SetlistId| store.setlists().get(set).map(|set| set.details.clone());
    match action {
        SetlistAction::SetDetails { setlist, details } => match now(&setlist) {
            Some(from) => SetlistAction::ChangeDetails {
                setlist,
                from,
                to: details,
            },
            None => SetlistAction::SetDetails { setlist, details },
        },
        SetlistAction::SetLineup { setlist, lineup } => match now(&setlist) {
            Some(from) => {
                let to = Details { lineup, ..from.clone() };
                SetlistAction::ChangeDetails { setlist, from, to }
            }
            None => SetlistAction::SetLineup { setlist, lineup },
        },
        other => other,
    }
}

/// The set `action` is about, and the entry.
fn subject(action: &SetlistAction) -> Option<(SetlistId, Option<EntryId>)> {
    #[derive(Deserialize)]
    struct About {
        setlist: SetlistId,
        entry: Option<EntryId>,
    }
    let about: About = serde_json::from_value(serde_json::to_value(action).ok()?).ok()?;
    Some((about.setlist, about.entry))
}

/// `action` on the entry as it is `called` now.
fn renumbered(action: SetlistAction, called: &BTreeMap<(SetlistId, EntryId), EntryId>) -> SetlistAction {
    let new = subject(&action).and_then(|(set, entry)| called.get(&(set, entry?)));
    let changed = new.and_then(|new| {
        let mut value = serde_json::to_value(&action).ok()?;
        *value.get_mut("entry")? = serde_json::to_value(new).ok()?;
        serde_json::from_value(value).ok()
    });
    changed.unwrap_or(action)
}

/// A text's mark (FNV-1a): the same in every build, as the device keeps it.
fn mark(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |mark, byte| {
        (mark ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3)
    })
}
