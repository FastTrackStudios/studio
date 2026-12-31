//! What some actions would do, asked without doing it: `preview.preview_actions`.
//!
//! The actions are tried one after another on a copy of the document, each
//! against what the ones before it leave, as a batch is checked, and the
//! copy is thrown away: no revision, no undo step, nobody told. What each
//! would touch is read from the copy, so it is what running it would touch.
//! An action that isn't an edit of the document (the transport, a device, a
//! file) isn't tried: its step says so.

use alloc::{
    string::{String, ToString},
    vec::Vec,
};

use changes::Touched;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Action, BatchError, Class, Effect, Retry};

/// The read. As JSON `{"action": "preview.preview_actions", "actions": [{"action":
/// "track.remove_track", "id": 2}]}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum PreviewAction {
    /// What these actions would do, run in order as one batch, without
    /// doing any of it: whether they'd be applied or which would be refused
    /// and why, what each would add, change and remove, and everything that
    /// would be destroyed. One action is a list of one.
    PreviewActions {
        /// Each as it would be sent: its name in `action`, its arguments beside it.
        #[schemars(with = "Vec<Call>")]
        actions: Vec<Action>,
        /// The revision the song was read at (`watch.changes_since`'s `next`):
        /// refused when something these change was changed since.
        #[serde(default)]
        if_revision: Option<u64>,
    },
}

/// An action as its schema is written here: by its name, whatever it takes
/// beside it (that is the action's own schema).
#[derive(JsonSchema)]
#[allow(dead_code, reason = "only its schema is used")]
struct Call {
    /// `contract.action`, e.g. `track.remove_track`.
    action: String,
}

/// What a preview answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Preview {
    pub would: Would,
    /// Each action tried, up to the one refused.
    pub steps: Vec<StepEffect>,
    /// Everything they'd take away that is there now.
    pub destroys: Vec<Touched>,
    /// All of it in a sentence: `removes track 2 “Snare Top” and 14 items`.
    pub summary: String,
    /// The document's revision it was tried on; none for a song that isn't open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
}

/// Whether they would be applied.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Would {
    Apply,
    /// None of them, for this.
    Refuse(Refused),
}

/// A refusal foreseen, as running them would answer it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Refused {
    pub class: Class,
    pub retry: Retry,
    pub see: Vec<String>,
    /// Its words.
    pub message: String,
    /// Which of them, from 0, when it is one's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<usize>,
    /// The batch's own refusal.
    pub detail: BatchError,
}

impl From<BatchError> for Refused {
    fn from(detail: BatchError) -> Refused {
        let reason = detail.reason();
        Refused {
            class: reason.class,
            retry: reason.retry,
            see: reason.see.iter().map(ToString::to_string).collect(),
            message: detail.to_string(),
            step: detail.step(),
            detail,
        }
    }
}

/// What one action would do.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StepEffect {
    /// Its full name.
    pub name: String,
    pub effect: Effect,
    /// Whether it was tried. False for one that isn't an edit of the
    /// document: `touches` says nothing of it.
    pub simulated: bool,
    pub touches: Vec<Touched>,
    pub summary: String,
}
