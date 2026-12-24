//! What a comp holds to, for a group comped as one (a kit): its **main
//! take**, the one the song is played from and left only where it has to
//! be, and stretches **kept** as they are (a fill whose take was chosen by
//! ear), held against everything that would choose again.
//!
//! With a main take, stepping through the takes holds them up to it and
//! ranks it first, and comping the best leaves it only where a take alike
//! to it plays clearly better. A kept stretch names the take it is comped
//! from: stepping over it holds the takes up to that take; placing seams
//! never moves one into it; comping the best leaves it out
//! ([`CompHolds::outside`]).
//!
//! From the old `engine-edit/src/comp_keep.rs` at `6985ad98f` (`COMP_KEEP`,
//! `COMP_MAIN`; kept on the kit folder's ext state, `fts.comp_kept` and
//! `fts.comp_main`), its rules unchanged.

use alloc::{string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A take of a group: its recording pass, named alike on every track of
/// the group (`quantize_dsp::comp::Candidate::take`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct Take(pub String);

impl From<&str> for Take {
    fn from(pass: &str) -> Take {
        Take(pass.into())
    }
}

/// A stretch kept as comped, and the take it is comped from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Kept {
    pub start: f64,
    pub end: f64,
    pub take: Take,
}

/// Shorter than this, what's left of a stretch beside a kept one is
/// nothing (the old `comp::GRAIN`).
pub const GRAIN: f64 = 1e-4;

/// A group's main take and kept stretches.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(from = "HoldsDescription")]
pub struct CompHolds {
    #[serde(default)]
    main: Option<Take>,
    /// In time order, never overlapping.
    #[serde(default)]
    kept: Vec<Kept>,
}

#[derive(Deserialize, JsonSchema)]
struct HoldsDescription {
    #[serde(default)]
    main: Option<Take>,
    #[serde(default)]
    kept: Vec<Kept>,
}

impl From<HoldsDescription> for CompHolds {
    fn from(description: HoldsDescription) -> CompHolds {
        CompHolds::from_parts(description.main, description.kept)
    }
}

impl CompHolds {
    /// The holds from whatever a merged document holds: stretches that
    /// aren't times or have no length dropped, the rest in time order, a
    /// later one overlapping an earlier taking its place (as keeping it
    /// would), an empty main take none.
    pub fn from_parts(main: Option<Take>, kept: impl IntoIterator<Item = Kept>) -> CompHolds {
        let mut out = CompHolds {
            main: main.filter(|take| !take.0.trim().is_empty()),
            kept: Vec::new(),
        };
        for keep in kept {
            if check_stretch(keep.start, keep.end).is_ok() {
                out.kept = with(&out.kept, keep);
            }
        }
        out
    }

    pub fn main(&self) -> Option<&Take> {
        self.main.as_ref()
    }

    /// The kept stretches, in time order.
    pub fn kept(&self) -> &[Kept] {
        &self.kept
    }

    /// The kept stretch that holds most of `start..end`, more than half of
    /// it, if one does (the old `holding`): what a toggle lets go.
    pub fn holding(&self, start: f64, end: f64) -> Option<&Kept> {
        let half = (end - start) / 2.0;
        self.kept
            .iter()
            .map(|kept| (kept, kept.end.min(end) - kept.start.max(start)))
            .filter(|(_, shared)| *shared > half)
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(kept, _)| kept)
    }

    /// `spans` with the kept stretches cut out of them: what is left to
    /// choose a take for (the old `outside`).
    pub fn outside(&self, spans: &[(f64, f64)]) -> Vec<(f64, f64)> {
        spans
            .iter()
            .flat_map(|&(start, end)| {
                let mut left = Vec::from([(start, end)]);
                for kept in &self.kept {
                    left = left
                        .into_iter()
                        .flat_map(|(a, b)| {
                            if kept.end <= a || kept.start >= b {
                                Vec::from([(a, b)])
                            } else {
                                [(a, kept.start), (kept.end, b)]
                                    .into_iter()
                                    .filter(|(x, y)| y - x > GRAIN)
                                    .collect()
                            }
                        })
                        .collect();
                }
                left
            })
            .collect()
    }

    /// The holds after `action`, or why it's refused.
    pub fn apply(&self, action: &CompHoldAction) -> Result<CompHolds, CompHoldError> {
        let mut next = self.clone();
        match action {
            CompHoldAction::KeepCompStretch { start, end, take } => {
                check_stretch(*start, *end)?;
                check_take(take)?;
                next.kept = with(
                    &self.kept,
                    Kept {
                        start: *start,
                        end: *end,
                        take: take.clone(),
                    },
                );
            }
            CompHoldAction::ReleaseCompStretch { start, end } => {
                check_stretch(*start, *end)?;
                let left: Vec<Kept> = self
                    .kept
                    .iter()
                    .filter(|kept| kept.end <= *start || kept.start >= *end)
                    .cloned()
                    .collect();
                if left.len() == self.kept.len() {
                    return Err(CompHoldError::NothingKept { start: *start, end: *end });
                }
                next.kept = left;
            }
            CompHoldAction::SetMainTake { take } => {
                if let Some(take) = take {
                    check_take(take)?;
                }
                next.main.clone_from(take);
            }
        }
        Ok(next)
    }
}

/// `all` with `keep` in it: the kept stretches it overlaps taken out (the
/// old `with`).
fn with(all: &[Kept], keep: Kept) -> Vec<Kept> {
    let mut out: Vec<Kept> = all
        .iter()
        .filter(|kept| kept.end <= keep.start || kept.start >= keep.end)
        .cloned()
        .collect();
    out.push(keep);
    out.sort_by(|a, b| a.start.total_cmp(&b.start));
    out
}

fn check_stretch(start: f64, end: f64) -> Result<(), CompHoldError> {
    if !start.is_finite() || !end.is_finite() {
        return Err(CompHoldError::NotATime);
    }
    if end > start {
        Ok(())
    } else {
        Err(CompHoldError::EmptyStretch { start, end })
    }
}

fn check_take(take: &Take) -> Result<(), CompHoldError> {
    if take.0.trim().is_empty() {
        Err(CompHoldError::NoTake)
    } else {
        Ok(())
    }
}

/// Everything anyone can do to what a group's comp holds to. As JSON
/// `{"action": "keep_comp_stretch", "start": 12.0, "end": 14.5, "take": "3"}`.
///
/// Covers `COMP_KEEP` (keep, `release`; its toggle is [`CompHolds::holding`]
/// then a release or a keep) and `COMP_MAIN`'s setting of the main take
/// (comping it back in is ordinary [`crate::CompingAction::AddCompArea`]s).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum CompHoldAction {
    /// Keep `start..end` comped from `take`; kept stretches it overlaps
    /// are let go.
    KeepCompStretch { start: f64, end: f64, take: Take },
    /// Let go every kept stretch `start..end` overlaps.
    ReleaseCompStretch { start: f64, end: f64 },
    /// Make `take` the group's main take, or none.
    SetMainTake {
        #[serde(default)]
        take: Option<Take>,
    },
}

/// Why a hold action was refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum CompHoldError {
    #[error("that isn't a time")]
    NotATime,
    #[error("a stretch from {start} to {end} has no length")]
    EmptyStretch { start: f64, end: f64 },
    #[error("say which take")]
    NoTake,
    #[error("nothing is kept from {start} to {end}")]
    NothingKept { start: f64, end: f64 },
}

/// The JSON Schema of [`CompHoldAction`].
pub fn hold_action_schema() -> schemars::Schema {
    schemars::schema_for!(CompHoldAction)
}
