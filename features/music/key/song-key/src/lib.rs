//! The song's key: where it is in which key, and changing the whole song's
//! key at once (old `SONG_KEY`).
//!
//! - [`Key`] and [`KeyChange`]; [`SongKey`]: every change, in time order.
//! - [`SongKeyAction`] and [`SongKey::apply`]: what each does, and when
//!   it's refused.
//! - [`interval`] and [`plan`]: the pure part of changing the key, the
//!   nearer interval and which tracks are pitched. What a key change does
//!   to the items is ordinary `item.set_pitch` actions (each pitched
//!   track's items get the interval added to their pitch), all in one step
//!   with [`SongKeyAction::ChangeSongKey`]; the chart's chords follow
//!   through `song_chart.set_chart` with the chart transposed (chord-chart's
//!   `transpose_source`).
//!
//! From `engine-domain/src/key_change.rs` and `engine-edit/src/key_change.rs`
//! at `6985ad98f`, where the key lived as labels on a `KEY` track: here it
//! is the song's own state, so the `KEY` track (one of the markup tracks the
//! plan leaves alone) is no longer needed.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The plain names of the twelve pitch classes, with sharps and with
/// flats: `spelling::Spelling::plain`'s (a test holds them to it), kept as
/// text so [`Key::root_name`] can lend them out.
const SHARP: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
const FLAT: [&str; 12] = ["C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B"];

/// A key: its root as a pitch class (C is 0, B is 11), its mode, and
/// whether its name is spelled with sharps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Key {
    pub root: u8,
    #[serde(default)]
    pub minor: bool,
    #[serde(default)]
    pub sharps: bool,
}

impl Key {
    pub const fn major(root: u8) -> Key {
        Key {
            root,
            minor: false,
            sharps: false,
        }
    }

    pub const fn minor(root: u8) -> Key {
        Key {
            root,
            minor: true,
            sharps: false,
        }
    }

    /// The root `name` names (`C`, `Eb`, `F#`, `bb`), as a pitch class, and
    /// whether it is spelled with a sharp.
    pub fn parse_root(name: &str) -> Option<(u8, bool)> {
        let mut chars = name.trim().chars();
        let letter = chars.next()?.to_ascii_uppercase();
        let natural: i32 = match letter {
            'C' => 0,
            'D' => 2,
            'E' => 4,
            'F' => 5,
            'G' => 7,
            'A' => 9,
            'B' => 11,
            _ => return None,
        };
        let (shift, sharps) = match chars.as_str() {
            "" => (0, false),
            "#" | "♯" => (1, true),
            "b" | "♭" => (-1, false),
            _ => return None,
        };
        Some(((natural + shift).rem_euclid(12) as u8, sharps))
    }

    /// Its root's name, spelled as it says.
    pub fn root_name(&self) -> &'static str {
        let at = usize::from(self.root % 12);
        if self.sharps { SHARP[at] } else { FLAT[at] }
    }

    /// Its tonic as written.
    pub fn tonic(&self) -> spelling::Spelling {
        spelling::Spelling::plain(self.root % 12, self.sharps)
    }

    /// Its key signature (the `spelling` crate's).
    pub fn signature(&self) -> spelling::KeySignature {
        spelling::KeySignature::new(self.tonic(), self.minor)
    }

    /// Moved by `semitones`, its mode and spelling kept.
    pub fn moved(self, semitones: i32) -> Key {
        Key {
            root: (i32::from(self.root) + semitones).rem_euclid(12) as u8,
            ..self
        }
    }
}

/// A key from `at` seconds on.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct KeyChange {
    pub at: f64,
    pub key: Key,
}

/// Every key change of the song, in time order; the first is the song's
/// key. Empty: the song has no key yet.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(from = "Description")]
pub struct SongKey {
    #[serde(default)]
    changes: Vec<KeyChange>,
}

#[derive(Deserialize, JsonSchema)]
struct Description {
    #[serde(default)]
    changes: Vec<KeyChange>,
}

impl From<Description> for SongKey {
    fn from(description: Description) -> SongKey {
        SongKey::from_changes(description.changes)
    }
}

impl SongKey {
    /// The key changes as a merged document or an importer holds them: a
    /// time that isn't a number or a root past B is dropped, a repeated
    /// time keeps its first, and they're put in time order.
    pub fn from_changes(changes: impl IntoIterator<Item = KeyChange>) -> SongKey {
        let mut song = SongKey::default();
        for change in changes {
            if change.at.is_finite() && change.key.root < 12 && song.at(change.at).is_none() {
                song.changes.push(change);
            }
        }
        song.sort();
        song
    }

    fn sort(&mut self) {
        self.changes.sort_by(|a, b| a.at.total_cmp(&b.at));
    }

    pub fn changes(&self) -> &[KeyChange] {
        &self.changes
    }

    /// The song's key: its first change's.
    pub fn key(&self) -> Option<Key> {
        self.changes.first().map(|change| change.key)
    }

    /// The key at `at` seconds: the last change at or before it (before
    /// the first, the first's).
    pub fn key_at(&self, at: f64) -> Option<Key> {
        self.changes
            .iter()
            .rev()
            .find(|change| change.at <= at)
            .or(self.changes.first())
            .map(|change| change.key)
    }

    fn at(&self, at: f64) -> Option<usize> {
        self.changes.iter().position(|change| change.at == at)
    }

    /// The key after `action`, or why it's refused.
    pub fn apply(&self, action: &SongKeyAction) -> Result<SongKey, SongKeyError> {
        let mut next = self.clone();
        match action {
            SongKeyAction::SetKeyChange { change } => {
                if !change.at.is_finite() {
                    return Err(SongKeyError::NotATime { at: change.at });
                }
                check_root(change.key.root)?;
                match next.at(change.at) {
                    Some(n) => next.changes[n].key = change.key,
                    None => next.changes.push(*change),
                }
            }
            SongKeyAction::RemoveKeyChange { at } => {
                let n = next.at(*at).ok_or(SongKeyError::NoKeyChangeAt { at: *at })?;
                next.changes.remove(n);
            }
            SongKeyAction::ChangeSongKey { root, sharps } => {
                check_root(*root)?;
                let from = self.key().ok_or(SongKeyError::NoKey)?;
                let semitones = interval(from.root, *root);
                for change in &mut next.changes {
                    change.key = Key {
                        sharps: *sharps,
                        ..change.key.moved(semitones)
                    };
                }
            }
        }
        next.sort();
        Ok(next)
    }
}

fn check_root(root: u8) -> Result<(), SongKeyError> {
    if root < 12 {
        Ok(())
    } else {
        Err(SongKeyError::NoSuchRoot { root })
    }
}

/// The interval from root `from` to root `to` (pitch classes), the nearer
/// way: −5…+6, a tritone up (old `key_change.rs` `interval`).
pub fn interval(from: u8, to: u8) -> i32 {
    let up = (i32::from(to) - i32::from(from)).rem_euclid(12);
    if up > 6 { up - 12 } else { up }
}

/// Everything anyone can do to the song's key. As JSON
/// `{"action": "change_song_key", "root": 3}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum SongKeyAction {
    /// A key from `change.at` on; one already at that time is replaced.
    SetKeyChange { change: KeyChange },
    /// Remove the key change at `at` seconds.
    RemoveKeyChange { at: f64 },
    /// Change the whole song to `root`, every change moved by the nearer
    /// interval from the song's key, each keeping its mode; spelled with
    /// sharps when `sharps`. Old `SONG_KEY` (with the items' `item.set_pitch`
    /// in the same step). Refused when the song has no key.
    ChangeSongKey {
        root: u8,
        #[serde(default)]
        sharps: bool,
    },
}

/// Why a key action was refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum SongKeyError {
    #[error("{at} isn't a time")]
    NotATime { at: f64 },
    #[error("there's no root {root}: a root is 0 (C) to 11 (B)")]
    NoSuchRoot { root: u8 },
    #[error("there's no key change at {at} s")]
    NoKeyChangeAt { at: f64 },
    #[error("the song has no key to change from")]
    NoKey,
}

/// A track as the plan sees it, by whatever id the caller uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanTrack<Id> {
    pub id: Id,
    pub name: String,
    /// The folder it is in.
    pub parent: Option<Id>,
    pub is_folder: bool,
}

/// Which tracks a key change pitches and which it leaves alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyChangePlan<Id> {
    pub pitched: Vec<Id>,
    pub left_alone: Vec<Id>,
}

/// Folders whose tracks are percussion.
const PERCUSSION_FOLDERS: [&str; 3] = ["drums", "percussion", "perc"];
/// Tracks that are the song's markup, not sound.
const MARKUP_TRACKS: [&str; 4] = ["key", "chord", "lines", "hits"];
/// Words that mark a track as unpitched when no folder says so.
const UNPITCHED_WORDS: [&str; 30] = [
    "drum",
    "drums",
    "kick",
    "snare",
    "tom",
    "toms",
    "hat",
    "hihat",
    "hh",
    "cymbal",
    "cymbals",
    "overhead",
    "overheads",
    "oh",
    "room",
    "rooms",
    "perc",
    "percussion",
    "shaker",
    "tambourine",
    "tamb",
    "clap",
    "claps",
    "click",
    "count",
    "countin",
    "guide",
    "cue",
    "cues",
    "metronome",
];

fn lower(text: &str) -> String {
    text.trim().chars().map(|c| c.to_ascii_lowercase()).collect()
}

/// Whether a track's name reads as percussion, click, count or guide.
pub fn name_is_unpitched(name: &str) -> bool {
    lower(name)
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|word| UNPITCHED_WORDS.contains(&word))
}

fn in_percussion_folder<Id: PartialEq>(tracks: &[PlanTrack<Id>], track: &PlanTrack<Id>) -> bool {
    let mut at = track.parent.as_ref();
    // Bounded: a parent loop mustn't hang the plan.
    for _ in 0..tracks.len() {
        let Some(parent) = at.and_then(|id| tracks.iter().find(|t| &t.id == id)) else {
            return false;
        };
        if PERCUSSION_FOLDERS.contains(&lower(&parent.name).as_str()) {
            return true;
        }
        at = parent.parent.as_ref();
    }
    false
}

/// Which tracks changing the key pitches: every track that isn't a folder,
/// except those in a Drums or Percussion folder, the markup tracks, and
/// those whose names read as percussion, click, count or guide (old
/// `key_change.rs` `plan`).
pub fn plan<Id: Clone + PartialEq>(tracks: &[PlanTrack<Id>]) -> KeyChangePlan<Id> {
    let mut out = KeyChangePlan {
        pitched: Vec::new(),
        left_alone: Vec::new(),
    };
    for track in tracks.iter().filter(|t| !t.is_folder) {
        let unpitched =
            MARKUP_TRACKS.contains(&lower(&track.name).as_str()) || in_percussion_folder(tracks, track) || name_is_unpitched(&track.name);
        if unpitched { &mut out.left_alone } else { &mut out.pitched }.push(track.id.clone());
    }
    out
}

/// The JSON Schema of [`SongKeyAction`].
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(SongKeyAction)
}

#[cfg(test)]
mod tests;
