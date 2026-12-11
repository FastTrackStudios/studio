//! A song's notes, optionally anchored to a section or a bar: what someone
//! preparing for the gig writes down ("Bridge: drums too loud in the
//! monitors") and every app reads back.
//!
//! They live where a song's notes always did: [`crate::Song::notes`], in the
//! song's own file, one note a line. An anchored note starts with its anchor
//! in brackets: `[Bridge] drums too loud in the monitors`, `[bar 12] cut on
//! the 1`, `[Bridge, bar 3] …`. A line with no anchor is a note on the whole
//! song, so every song's old free text reads as notes already and is kept
//! exactly as it was.
//!
//! [`SongNotesAction`] is the contract every app's MCP serves
//! (`song_notes_read`, `song_notes_write`); [`SongNotesAction::Read`] changes
//! nothing and [`with_note`] is the whole of what a write does to the text.

use alloc::{
    format,
    string::{String, ToString},
    vec::Vec,
};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::SongError;

/// One note: its words, and where in the song it is, if anywhere.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SongNote {
    /// The section it's about (`Bridge`), as the song's sections name it.
    #[serde(default)]
    pub section: Option<String>,
    /// The bar it's about, from 1 (inside `section`, when both are given:
    /// counted from the start of the song).
    #[serde(default)]
    pub bar: Option<u32>,
    pub text: String,
}

impl SongNote {
    /// Whether it is `section` / `bar` (each only when asked for): a
    /// section is matched ignoring case.
    pub fn is_at(&self, section: Option<&str>, bar: Option<u32>) -> bool {
        let same_section = section.is_none_or(|wanted| {
            self.section
                .as_deref()
                .is_some_and(|mine| mine.trim().eq_ignore_ascii_case(wanted.trim()))
        });
        same_section && bar.is_none_or(|wanted| self.bar == Some(wanted))
    }

    /// Whether `other` is at this note's anchor: the same bar, and the same
    /// section (ignoring case) or none.
    fn same_anchor(&self, other: &SongNote) -> bool {
        let same_section = match (&self.section, &other.section) {
            (None, None) => true,
            (Some(mine), Some(theirs)) => mine.trim().eq_ignore_ascii_case(theirs.trim()),
            _ => false,
        };
        same_section && self.bar == other.bar
    }

    /// Its line in a song's notes.
    fn line(&self) -> String {
        let mut anchor: Vec<String> = Vec::new();
        anchor.extend(self.section.clone());
        anchor.extend(self.bar.map(|bar| format!("bar {bar}")));
        if anchor.is_empty() {
            self.text.clone()
        } else {
            format!("[{}] {}", anchor.join(", "), self.text)
        }
    }

    /// A line of a song's notes read as a note.
    fn of(line: &str) -> SongNote {
        let line = line.trim();
        let anchored = line.strip_prefix('[').and_then(|rest| rest.split_once(']'));
        let Some((anchor, text)) = anchored else {
            return SongNote {
                section: None,
                bar: None,
                text: line.to_string(),
            };
        };
        let (mut section, mut bar) = (None, None);
        for part in anchor.split(',').map(str::trim).filter(|part| !part.is_empty()) {
            match part
                .strip_prefix("bar ")
                .and_then(|number| number.trim().parse::<u32>().ok())
                .filter(|bar| *bar > 0)
            {
                Some(number) if bar.is_none() => bar = Some(number),
                _ if section.is_none() => section = Some(part.to_string()),
                _ => {}
            }
        }
        SongNote {
            section,
            bar,
            text: text.trim().to_string(),
        }
    }
}

/// Every note in `notes` (a song's [`crate::Song::notes`]), in the order written.
pub fn parse(notes: &str) -> Vec<SongNote> {
    notes
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(SongNote::of)
        .collect()
}

/// `notes` with `note` written: added at the end, or, with `replace`, in
/// place of the notes already at the same anchor (one note a place). Every
/// other line is exactly as it was.
pub fn with_note(notes: &str, note: &SongNote, replace: bool) -> Result<String, SongError> {
    let words: String = note.text.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.is_empty() {
        return Err(SongError::EmptyNote);
    }
    if let Some(section) = &note.section
        && (section.trim().is_empty() || section.contains([',', '[', ']', '\n']))
    {
        return Err(SongError::NotAnAnchor { section: section.clone() });
    }
    if note.bar == Some(0) {
        return Err(SongError::NotABar);
    }
    let note = SongNote {
        section: note.section.as_ref().map(|section| section.trim().to_string()),
        bar: note.bar,
        text: words,
    };
    let mut lines: Vec<String> = notes
        .lines()
        .filter(|line| !line.trim().is_empty())
        .filter(|line| !(replace && SongNote::of(line).same_anchor(&note)))
        .map(str::to_string)
        .collect();
    lines.push(note.line());
    Ok(lines.join("\n"))
}

/// What anyone does with a song's notes. As JSON `{"action": "read", "song":
/// "Fire"}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum SongNotesAction {
    /// A song's notes: all of them, or only those at `section` (ignoring
    /// case) and / or `bar`. Changes nothing.
    Read {
        /// The song's id or title, as the library has it (`read_get_library`).
        song: String,
        #[serde(default)]
        section: Option<String>,
        #[serde(default)]
        bar: Option<u32>,
    },
    /// Write a note on a song, at its `section` and / or `bar` or on the
    /// whole song, after the notes there are. With `replace`, the note at
    /// that anchor is this one instead (an unanchored note replaces the
    /// song's unanchored notes).
    Write {
        song: String,
        text: String,
        #[serde(default)]
        section: Option<String>,
        #[serde(default)]
        bar: Option<u32>,
        #[serde(default)]
        replace: bool,
    },
}

/// The JSON Schema of [`SongNotesAction`].
pub fn notes_action_schema() -> schemars::Schema {
    schemars::schema_for!(SongNotesAction)
}
