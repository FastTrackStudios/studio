//! What scripts and agents keep with a song: text under a section and a
//! key, the song's own or one track's (REAPER's extension state). It is the
//! song's: saved, undone and shared with it. Studio's own state is never
//! kept here; that is typed, each part in its contract.
//!
//! - **A section is whose it is** ([`Entry::section`]): a script's name, so
//!   two scripts using one key don't meet.
//! - **An entry is one value**: two people setting different keys keep
//!   both, the same key the last one set.
//! - **Small** ([`MOST_NAME`], [`MOST_VALUE`]): it travels with every copy
//!   of the song. A file belongs in the song's folder.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{collections::BTreeMap, string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

/// The longest section or key, bytes.
pub const MOST_NAME: usize = 256;
/// The longest value, bytes.
pub const MOST_VALUE: usize = 65_536;

/// One value kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Entry {
    /// The track it's about; the song's own when there's none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<TrackId>,
    pub section: String,
    pub key: String,
    pub value: String,
}

type Name = (Option<TrackId>, String, String);

/// Everything kept with a song, in order of track, section and key.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Vec<Entry>", into = "Vec<Entry>")]
pub struct ScriptState(BTreeMap<Name, String>);

impl From<Vec<Entry>> for ScriptState {
    /// Entries nothing could have set are left out; of two with one name,
    /// the last.
    fn from(entries: Vec<Entry>) -> ScriptState {
        ScriptState(
            entries
                .into_iter()
                .filter(|entry| allowed(&entry.section, &entry.key, &entry.value).is_ok())
                .map(|entry| ((entry.track, entry.section, entry.key), entry.value))
                .collect(),
        )
    }
}

impl From<ScriptState> for Vec<Entry> {
    fn from(state: ScriptState) -> Vec<Entry> {
        state.all().collect()
    }
}

/// Everything anyone can do to it. As JSON `{"action": "set_script_state",
/// "section": "my-script", "key": "last-run", "value": "3"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ScriptStateAction {
    /// Keep a value with the song, or with one of its tracks, under a
    /// section (your script's name) and a key. It replaces what was there.
    SetScriptState {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        track: Option<TrackId>,
        section: String,
        key: String,
        /// Text, 65,536 bytes at most.
        value: String,
    },
    /// Forget a value kept with the song or a track.
    RemoveScriptState {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        track: Option<TrackId>,
        section: String,
        key: String,
    },
}

/// Why it was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum ScriptStateError {
    #[error("a section and a key are needed to keep a value by")]
    NoName,
    #[error("a section or a key is at most {limit} bytes")]
    KeyTooLong { limit: usize },
    #[error("a value is at most {limit} bytes: keep a file in the song's folder and its name here")]
    ValueTooLarge { limit: usize },
    #[error("nothing is kept under {key} in {section}")]
    NoSuchState { section: String, key: String },
}

/// Whether a value can be kept so.
///
/// # Errors
/// No name, or one of them too long.
pub fn allowed(section: &str, key: &str, value: &str) -> Result<(), ScriptStateError> {
    if section.is_empty() || key.is_empty() {
        return Err(ScriptStateError::NoName);
    }
    if section.len().max(key.len()) > MOST_NAME {
        return Err(ScriptStateError::KeyTooLong { limit: MOST_NAME });
    }
    if value.len() > MOST_VALUE {
        return Err(ScriptStateError::ValueTooLarge { limit: MOST_VALUE });
    }
    Ok(())
}

impl ScriptState {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    #[must_use]
    pub fn get(&self, track: Option<TrackId>, section: &str, key: &str) -> Option<&str> {
        self.0.get(&(track, section.into(), key.into())).map(String::as_str)
    }

    pub fn all(&self) -> impl Iterator<Item = Entry> {
        self.0.iter().map(|((track, section, key), value)| Entry {
            track: *track,
            section: section.clone(),
            key: key.clone(),
            value: value.clone(),
        })
    }

    /// Without what's kept of tracks that aren't `there`.
    #[must_use]
    pub fn of_tracks(mut self, there: impl Fn(TrackId) -> bool) -> ScriptState {
        self.0.retain(|(track, ..), _| track.is_none_or(&there));
        self
    }

    /// # Errors
    /// A name or a value that can't be kept, or nothing there to forget.
    pub fn apply(&self, action: &ScriptStateAction) -> Result<ScriptState, ScriptStateError> {
        let mut next = self.clone();
        match action {
            ScriptStateAction::SetScriptState {
                track,
                section,
                key,
                value,
            } => {
                allowed(section, key, value)?;
                next.0.insert((*track, section.clone(), key.clone()), value.clone());
            }
            ScriptStateAction::RemoveScriptState { track, section, key } => {
                let name = (*track, section.clone(), key.clone());
                if next.0.remove(&name).is_none() {
                    return Err(ScriptStateError::NoSuchState {
                        section: section.clone(),
                        key: key.clone(),
                    });
                }
            }
        }
        Ok(next)
    }

    /// What makes this `to`.
    #[must_use]
    pub fn actions_to(&self, to: &ScriptState) -> Vec<ScriptStateAction> {
        let gone =
            self.0
                .keys()
                .filter(|name| !to.0.contains_key(*name))
                .map(|(track, section, key)| ScriptStateAction::RemoveScriptState {
                    track: *track,
                    section: section.clone(),
                    key: key.clone(),
                });
        let set =
            to.0.iter()
                .filter(|(name, value)| self.0.get(*name) != Some(*value))
                .map(|((track, section, key), value)| ScriptStateAction::SetScriptState {
                    track: *track,
                    section: section.clone(),
                    key: key.clone(),
                    value: value.clone(),
                });
        gone.chain(set).collect()
    }
}

impl ScriptStateAction {
    /// The track it's about, if one.
    #[must_use]
    pub const fn track(&self) -> Option<TrackId> {
        match self {
            ScriptStateAction::SetScriptState { track, .. } | ScriptStateAction::RemoveScriptState { track, .. } => *track,
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use alloc::string::ToString;

    fn set(track: Option<u64>, key: &str, value: &str) -> ScriptStateAction {
        ScriptStateAction::SetScriptState {
            track: track.map(TrackId),
            section: "tuner".into(),
            key: key.into(),
            value: value.into(),
        }
    }

    fn remove(key: &str) -> ScriptStateAction {
        ScriptStateAction::RemoveScriptState {
            track: None,
            section: "tuner".into(),
            key: key.into(),
        }
    }

    #[test]
    fn a_value_is_kept_replaced_and_forgotten() {
        let kept = ScriptState::default().apply(&set(None, "a", "1")).unwrap();
        assert_eq!(kept.get(None, "tuner", "a"), Some("1"));
        let twice = kept.apply(&set(None, "a", "2")).unwrap();
        assert_eq!(twice.get(None, "tuner", "a"), Some("2"));
        assert!(twice.apply(&remove("a")).unwrap().is_empty());
    }

    #[test]
    fn a_track_and_the_song_keep_one_key_apart() {
        let kept = ScriptState::default().apply(&set(None, "a", "song")).unwrap();
        let kept = kept.apply(&set(Some(3), "a", "track")).unwrap();
        assert_eq!(kept.get(None, "tuner", "a"), Some("song"));
        assert_eq!(kept.get(Some(TrackId(3)), "tuner", "a"), Some("track"));
        let left = kept.of_tracks(|_| false);
        assert_eq!(left.all().count(), 1);
    }

    #[test]
    fn what_cant_be_kept_is_refused() {
        let state = ScriptState::default();
        assert_eq!(state.apply(&set(None, "", "1")), Err(ScriptStateError::NoName));
        let long = "k".repeat(MOST_NAME + 1);
        assert_eq!(
            state.apply(&set(None, &long, "1")),
            Err(ScriptStateError::KeyTooLong { limit: MOST_NAME })
        );
        let large = "v".repeat(MOST_VALUE + 1);
        assert_eq!(
            state.apply(&set(None, "a", &large)),
            Err(ScriptStateError::ValueTooLarge { limit: MOST_VALUE })
        );
        assert_eq!(
            state.apply(&remove("a")),
            Err(ScriptStateError::NoSuchState {
                section: "tuner".to_string(),
                key: "a".to_string()
            })
        );
    }

    #[test]
    fn its_actions_make_one_state_the_other() {
        let state = |entries: &[(Option<u64>, &str, &str)]| {
            entries.iter().fold(ScriptState::default(), |state, (track, key, value)| {
                state.apply(&set(*track, key, value)).unwrap()
            })
        };
        let from = state(&[(None, "gone", "1"), (None, "same", "1"), (Some(2), "new", "1")]);
        let to = state(&[(None, "same", "1"), (Some(2), "new", "2"), (Some(4), "added", "")]);
        let actions = from.actions_to(&to);
        assert_eq!(actions.len(), 3);
        let made = actions.iter().fold(from, |state, action| state.apply(action).unwrap());
        assert_eq!(made, to);
    }

    #[test]
    fn it_reads_back_as_it_was_written() {
        let kept = ScriptState::default().apply(&set(Some(2), "a", "line\nline")).unwrap();
        let text = serde_json::to_string(&kept).unwrap();
        assert_eq!(serde_json::from_str::<ScriptState>(&text).unwrap(), kept);
    }
}
