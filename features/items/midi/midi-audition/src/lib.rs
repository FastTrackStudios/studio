//! Hearing notes while a MIDI item is edited (#850): a note clicked, drawn or
//! moved, a key of the piano beside the roll, what's under the pointer on the
//! ruler, a chord.
//!
//! [`HearNotes`](MidiAuditionAction::HearNotes) says everything one editor has
//! sounding on an item's track, so a note is let go by leaving it out: an
//! editor closed, a drag cancelled or a pointer lost sends an empty list, and
//! nothing is counted. What plays them ends every one by itself too: after
//! its time, and after [`LONGEST_MS`] whatever happened to whoever asked.
//!
//! They reach the track's instrument as the item's own notes do. None of it
//! is in the project: nothing is saved and nothing is undone.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::vec::Vec;

use item::ItemId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// How long a note sounds at most, milliseconds.
pub const LONGEST_MS: u32 = 10_000;

/// How many sound at once at most.
pub const MOST_NOTES: usize = 64;

/// A note to be heard, as it's written in the item (a named row that plays
/// another note plays that one).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
pub struct HeardNote {
    /// 0 to 127.
    pub pitch: u8,
    /// 1 to 127.
    pub velocity: u8,
    /// 0 to 15.
    #[serde(default)]
    pub channel: u8,
}

/// What can be heard while editing. Live: never in the project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum MidiAuditionAction {
    /// Sound these notes on the instrument of the item's track, and end the
    /// ones heard before that aren't among them. None: silence.
    HearNotes {
        item: ItemId,
        notes: Vec<HeardNote>,
        /// End them by themselves after this many milliseconds (none: when
        /// they're left out, and after 10 seconds at the latest).
        #[serde(default)]
        ms: Option<u32>,
    },
    /// Hear these items alone, as if every other that sounds were muted.
    /// None: everything again.
    SoloItems { items: Vec<ItemId> },
}

/// Why notes couldn't be heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum MidiAuditionError {
    #[error("no item {item:?} is playing here")]
    NoSuchItem { item: ItemId },
    #[error("item {item:?} is no MIDI item")]
    NotMidi { item: ItemId },
    #[error("a note is pitch 0 to 127, velocity 1 to 127, channel 0 to 15, not {pitch}, {velocity}, {channel}")]
    BadNote { pitch: u8, velocity: u8, channel: u8 },
    #[error("{count} notes at once is more than {most}")]
    TooMany { count: usize, most: usize },
    #[error("a note is heard for 1 to {most} ms, not {ms}")]
    TooLong { ms: u32, most: u32 },
}

impl MidiAuditionAction {
    /// Whether what it says can be played at all, whatever the song holds.
    ///
    /// # Errors
    /// A note no instrument can be sent, too many of them, or too long.
    pub fn check(&self) -> Result<(), MidiAuditionError> {
        let MidiAuditionAction::HearNotes { notes, ms, .. } = self else {
            return Ok(());
        };
        if notes.len() > MOST_NOTES {
            return Err(MidiAuditionError::TooMany {
                count: notes.len(),
                most: MOST_NOTES,
            });
        }
        if let Some(ms) = *ms
            && !(1..=LONGEST_MS).contains(&ms)
        {
            return Err(MidiAuditionError::TooLong { ms, most: LONGEST_MS });
        }
        let bad = |note: &&HeardNote| note.pitch > 127 || !(1..=127).contains(&note.velocity) || note.channel > 15;
        match notes.iter().find(bad) {
            Some(&HeardNote { pitch, velocity, channel }) => Err(MidiAuditionError::BadNote { pitch, velocity, channel }),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests;
