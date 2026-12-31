//! What happened to the document, for whoever follows it: every applied
//! step, numbered, with who it was by and which actions it ran (old
//! `watch`, a subscription from a revision).
//!
//! - [`Applied`]: one action of one step, at its revision.
//! - [`ChangeLog`]: the rule. Each step gets the next revision; the last
//!   [`ChangeLog::KEPT`] actions are kept; [`ChangeLog::since`] answers a
//!   follower with what came after its revision, and says `lost` when it
//!   fell behind what's kept or asks from a revision there never was (a
//!   restart): then it reads the state again.
//! - [`Changes`]: the service: `since` for a reader that asks, `applied`
//!   for one that's told. [`WatchQuery`]: the read a front end calls.
//! - [`Touched`]: a thing in the document a change adds, changes or takes
//!   away.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod touched;

pub use touched::{How, ThingId, Touched};

use alloc::{collections::VecDeque, string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use session::Author;

/// One action applied, at the revision of the step it was in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Applied {
    pub revision: u64,
    pub by: Author,
    /// Its full name: `mixer.set_volume`, or [`BY_HAND`].
    pub name: String,
    /// The step's name, when it was given one (a batch's label).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// The name of a step made by hand in a window: what it did is its label.
pub const BY_HAND: &str = "window.edit";

/// What happened since a revision: pass `next` back to keep following.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Happened {
    pub next: u64,
    pub actions: Vec<Applied>,
    /// Some were missed (fell behind what's kept, or a restart): read the
    /// state again.
    pub lost: bool,
}

/// The steps applied so far, the latest kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeLog {
    next: u64,
    kept: VecDeque<Applied>,
    capacity: usize,
    /// The latest revision some action of which is no longer kept (0: none).
    forgotten: u64,
}

impl Default for ChangeLog {
    fn default() -> ChangeLog {
        ChangeLog::new(ChangeLog::KEPT)
    }
}

impl ChangeLog {
    /// How many actions a log keeps by default (old Studio's).
    pub const KEPT: usize = 2000;

    /// An empty log keeping the last `capacity` actions (at least one).
    #[must_use]
    pub fn new(capacity: usize) -> ChangeLog {
        ChangeLog {
            next: 1,
            kept: VecDeque::new(),
            capacity: capacity.max(1),
            forgotten: 0,
        }
    }

    /// The revision the next step will have; a follower starting now
    /// passes this to `since`.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.next
    }

    /// The log after one step by `by` that ran `names` (in order), and
    /// what it recorded. A step that ran nothing is no step.
    #[must_use]
    pub fn record(&self, by: Author, names: impl IntoIterator<Item = String>, label: Option<String>) -> (ChangeLog, Vec<Applied>) {
        let revision = self.next;
        let applied: Vec<Applied> = names
            .into_iter()
            .map(|name| Applied {
                revision,
                by,
                name,
                label: label.clone(),
            })
            .collect();
        if applied.is_empty() {
            return (self.clone(), applied);
        }
        let mut next = self.clone();
        next.next += 1;
        next.kept.extend(applied.iter().cloned());
        while next.kept.len() > next.capacity {
            if let Some(dropped) = next.kept.pop_front() {
                next.forgotten = dropped.revision;
            }
        }
        (next, applied)
    }

    /// What came at or after revision `since` (nothing for `None`: a
    /// follower starting now); `lost` when some of it isn't kept any
    /// more, or `since` is past every revision there has been.
    #[must_use]
    pub fn since(&self, since: Option<u64>) -> Happened {
        let Some(since) = since else {
            return Happened {
                next: self.next,
                actions: Vec::new(),
                lost: false,
            };
        };
        let lost = since > self.next || since <= self.forgotten;
        Happened {
            next: self.next,
            actions: self.kept.iter().filter(|applied| applied.revision >= since).cloned().collect(),
            lost,
        }
    }
}

/// The read a front end calls. As JSON `{"action": "changes_since", "since": 41}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum WatchQuery {
    /// What was done since revision `since` (an answer's `next`), and by whom.
    ChangesSince {
        #[serde(default)]
        since: Option<u64>,
    },
}

/// Whoever follows the document asks here: what happened since, or to be
/// told as it happens. Nobody polls.
#[architect::service(fake)]
pub trait Changes {
    /// What came since a revision ([`ChangeLog::since`]).
    #[traced(skip)]
    fn since(&self, since: Option<u64>) -> Happened;

    /// Each action as it's applied, from now on.
    fn applied(&self) -> architect::Subscription<Applied>;
}

#[cfg(test)]
mod tests;
