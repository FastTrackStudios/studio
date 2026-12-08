//! What an edit acts on: the selection, as tracks and stretches of time,
//! and the edit group those tracks are cut with.
//!
//! Select some tracks of a group (a folder of them, one of them, a razor
//! over them, or a stretch of time alone) and quantize: what is selected
//! is a [`Scope`], its tracks pick the [`EditGroup`](crate::EditGroup), and
//! the group says what is cut as one (every track of it) and how (its
//! preset and settings).
//!
//! From `daw-edit/src/scope.rs` at `6985ad98f`, where the tracks picked a
//! *profile* by their top folder's name (`Drums` only). Here the edit
//! groups say which tracks are whose, so any material is edited the same
//! way; the rule is otherwise the old one: tracks of two groups are
//! refused, and a stretch of time alone is the one group's when there is
//! one.

use alloc::{format, string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

use crate::{EditGroup, EditGroupId};

/// A stretch of project time, seconds.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Span {
    pub from: f64,
    pub to: f64,
}

impl Span {
    /// The stretch between `a` and `b`, whichever is first.
    #[must_use]
    pub fn between(a: f64, b: f64) -> Self {
        Self {
            from: a.min(b),
            to: a.max(b),
        }
    }

    /// Whether `at` is in it (its end not).
    #[must_use]
    pub fn contains(&self, at: f64) -> bool {
        (self.from..self.to).contains(&at)
    }

    /// Whether it is a stretch of time: both ends times, the end after the start.
    #[must_use]
    pub fn is_time(&self) -> bool {
        self.from.is_finite() && self.to.is_finite() && self.to > self.from
    }
}

/// What is selected: tracks (a folder stands for everything under it,
/// [`expand`]) and stretches of time. No tracks: the stretches alone. No
/// stretches: the whole song.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Scope {
    #[serde(default)]
    pub tracks: Vec<TrackId>,
    #[serde(default)]
    pub spans: Vec<Span>,
}

impl Scope {
    /// Nothing selected at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty() && self.spans.is_empty()
    }

    /// The stretches in time order, those that overlap or touch made one.
    #[must_use]
    pub fn merged(&self) -> Vec<Span> {
        let mut spans: Vec<Span> = self.spans.iter().filter(|s| s.to > s.from).copied().collect();
        spans.sort_by(|a, b| a.from.total_cmp(&b.from));
        let mut out: Vec<Span> = Vec::with_capacity(spans.len());
        for span in spans {
            match out.last_mut() {
                Some(last) if span.from <= last.to => last.to = last.to.max(span.to),
                _ => out.push(span),
            }
        }
        out
    }

    /// Everything the stretches cover, first to last; `None` with none.
    #[must_use]
    pub fn hull(&self) -> Option<Span> {
        let merged = self.merged();
        Some(Span {
            from: merged.first()?.from,
            to: merged.last()?.to,
        })
    }
}

/// A track as a scope reads the song's tree.
#[derive(Clone, Copy, Debug)]
pub struct Node<'a> {
    pub id: TrackId,
    pub name: &'a str,
    pub parent: Option<TrackId>,
}

/// The tracks `picked` stands for, in the tree's order: each picked track
/// and everything under it.
#[must_use]
pub fn expand(tree: &[Node<'_>], picked: &[TrackId]) -> Vec<TrackId> {
    tree.iter()
        .filter(|n| ancestry(tree, n.id).any(|a| picked.contains(&a.id)))
        .map(|n| n.id)
        .collect()
}

/// `id` and every folder above it, nearest first.
fn ancestry<'t, 'a>(tree: &'t [Node<'a>], id: TrackId) -> impl Iterator<Item = Node<'a>> + 't {
    let mut at = tree.iter().find(|n| n.id == id).copied();
    // A tree is never deeper than it is long: a cycle stops there.
    let mut left = tree.len();
    core::iter::from_fn(move || {
        let here = at?;
        left = left.checked_sub(1)?;
        at = here.parent.and_then(|p| tree.iter().find(|n| n.id == p).copied());
        Some(here)
    })
}

/// Why a scope has no one edit group.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum ScopeError {
    /// A track in no edit group (named): it isn't edited this way yet.
    #[error("{name} is in no edit group: make one with its tracks first")]
    NotInAGroup { name: String },
    /// Tracks of two groups.
    #[error("the selection is {first} and {second}: edit one at a time")]
    TwoGroups { first: String, second: String },
    /// Time alone, and no single group to give it to.
    #[error("there are {count} edit groups: say which one by selecting its tracks")]
    WhichGroup { count: u32 },
}

/// The one edit group the scope's tracks are cut with.
///
/// The tracks picked (a folder standing for what is under it) must all be
/// one group's. No tracks — a stretch of time alone — is the one group's
/// when the song has exactly one (as Q always was the kit's).
///
/// # Errors
///
/// A track in no group (named), tracks of two groups, or time alone with
/// other than one group.
pub fn group_of(tree: &[Node<'_>], groups: &[EditGroup], scope: &Scope) -> Result<EditGroupId, ScopeError> {
    let mut found: Option<&EditGroup> = None;
    for track in expand(tree, &scope.tracks) {
        let is_folder = tree.iter().any(|n| n.parent == Some(track));
        let Some(group) = groups.iter().find(|g| g.has(track)) else {
            if is_folder {
                // A folder needn't be cut: what is under it decides.
                continue;
            }
            let name = tree
                .iter()
                .find(|n| n.id == track)
                .map_or_else(|| format!("track {}", track.0), |n| String::from(n.name));
            return Err(ScopeError::NotInAGroup { name });
        };
        match found {
            Some(was) if was.id != group.id => {
                return Err(ScopeError::TwoGroups {
                    first: was.name.clone(),
                    second: group.name.clone(),
                });
            }
            _ => found = Some(group),
        }
    }
    match (found, groups) {
        (Some(group), _) => Ok(group.id),
        (None, [only]) => Ok(only.id),
        (None, _) => Err(ScopeError::WhichGroup {
            count: groups.len() as u32,
        }),
    }
}
