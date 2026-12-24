//! What a change touches in the document: each thing it adds, changes or
//! takes away, named as the document names it ([`Touched`]). What a preview
//! answers with (`preview.preview_actions`), worked out by comparing the document
//! before and after (`studio-engine`'s `parts/preview/diff.rs`).

use alloc::string::String;
use core::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A thing's id, as its contract writes it: a number (`3`), or words
/// (a block's `7` is text, an owner's `track 1`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum ThingId {
    Number(u64),
    Text(String),
}

impl fmt::Display for ThingId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ThingId::Number(number) => write!(f, "{number}"),
            ThingId::Text(text) => f.write_str(text),
        }
    }
}

/// What becomes of a thing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum How {
    Removed,
    Added,
    Changed,
}

/// One thing in the document, and what becomes of it. As JSON `{"kind":
/// "track", "id": 2, "name": "Snare Top", "how": "removed"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Touched {
    /// `track`, `item`, `send`, `marker`, `region`, `chain`, `block`,
    /// `envelope`, …; the document's own part (`tempo`, `key`) where it's
    /// no one thing's.
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<ThingId>,
    /// What a person calls it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// What it is in, when its id alone doesn't say (`chain track 1, layer
    /// Main` for a block, `item 3` for a note).
    #[serde(default, rename = "in", skip_serializing_if = "Option::is_none")]
    pub inside: Option<String>,
    pub how: How,
}

/// The thing in words: `track 2 “Snare Top”`.
impl fmt::Display for Touched {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.kind)?;
        if let Some(id) = &self.id {
            write!(f, " {id}")?;
        }
        match &self.name {
            Some(name) if self.id != Some(ThingId::Text(name.clone())) => write!(f, " “{name}”"),
            _ => Ok(()),
        }
    }
}
