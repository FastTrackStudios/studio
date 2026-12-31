//! The roll's rows (#843): a key each, or a note map's names; which groups
//! are folded, and the name being changed.

use alloc::{collections::BTreeSet, string::String};

use note_map::RowKey;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What the rows are ([`Dial::RowsShown`](crate::Dial::RowsShown)).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum MidiRows {
    /// The note map's names when there is one, else the keys.
    #[default]
    Auto,
    Keys,
    /// The note map's rows in its order, and the pitches with notes it
    /// doesn't name.
    Named,
    /// Only the pitches with notes.
    Used,
    /// The scale's pitches, and the others with notes.
    Scale,
}

impl MidiRows {
    pub const ALL: [MidiRows; 5] = [MidiRows::Auto, MidiRows::Keys, MidiRows::Named, MidiRows::Used, MidiRows::Scale];
}

/// [`MidiRows::ALL`], as the dial says them.
pub(crate) const ROWS: &[&str] = &["Auto", "Keys", "Names", "Used", "In the scale"];

/// What of a named row is typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RowText {
    Name,
    Short,
    Group,
}

impl RowText {
    pub const ALL: [RowText; 3] = [RowText::Name, RowText::Short, RowText::Group];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            RowText::Name => "Name",
            RowText::Short => "Short",
            RowText::Group => "Group",
        }
    }

    /// These words of `row`.
    #[must_use]
    pub fn of(self, row: &note_map::Row) -> &str {
        match self {
            RowText::Name => &row.name,
            RowText::Short => &row.short,
            RowText::Group => &row.group,
        }
    }

    pub fn set(self, row: &mut note_map::Row, words: String) {
        match self {
            RowText::Name => row.name = words,
            RowText::Short => row.short = words,
            RowText::Group => row.group = words,
        }
    }
}

/// The groups put away, the row whose names the panel changes, and which
/// of them is being typed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NamedRows {
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub folded: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chosen: Option<RowKey>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub typing: Option<RowText>,
}
