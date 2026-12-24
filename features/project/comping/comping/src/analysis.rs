//! Comp analysis, as reads: the takes of a group ranked for a stretch,
//! the comp's seams and where each is heard least, and the best take for
//! each phrase. **None of it changes anything**: what it proposes is done
//! with ordinary comping actions (comping a stretch from a take is an
//! [`AddCompArea`](crate::CompingAction::AddCompArea) on each track of the
//! group, which takes over what it covers; moving a seam is a
//! [`MoveCompAreaEdge`](crate::CompingAction::MoveCompAreaEdge)).
//!
//! The requests ([`CompAnalysisAction`]) and the answers' values are here;
//! the work is pure functions over the takes' hits and audio, which the
//! engine reads: `quantize_dsp::comp::rank` (a stretch's ranking) and
//! `step` (the next take), `quantize_dsp::seam::best` (a seam's best
//! cut), and `comping_dsp` (phrases, a seam cleared of hits, the main
//! take's stay-or-leave, a comp's seams and where each may move).
//!
//! From the old `COMP_CANDIDATES`, `COMP_SEAMS` and `COMP_BEST`
//! (`engine-edit/src/{comp_rank,seams,comp_song}.rs` at `6985ad98f`).

use alloc::{string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::holds::Take;

/// A stretch of the owner's time, `start` up to `end`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Stretch {
    pub start: f64,
    pub end: f64,
}

/// One hit, as a ranking shows it: what was hit, and when.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Hit {
    /// The class: `kick`, `snare`, `tom 1`.
    pub class: String,
    pub at: f64,
}

/// One take, as ranked for a stretch (`quantize_dsp::comp::Ranked`, and
/// what the engine knows of the take there).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TakeRank {
    pub take: Take,
    /// Its lane's name on the first track that has it: what to call it.
    #[serde(default)]
    pub lane: String,
    /// Best first.
    pub score: f64,
    /// How alike its hits are to the reference, 0 to 1.
    pub similar: f64,
    /// How spread its hits are around where they belong, its feel taken out.
    pub spread_ms: f64,
    /// Its own feel: how far ahead or behind it sits throughout.
    pub feel_ms: f64,
    /// How much of the part as written it plays (reported, not scored).
    pub coverage: f64,
    pub hits: u32,
    /// Its hits there, in time order.
    #[serde(default)]
    pub played: Vec<Hit>,
    /// No hits there.
    #[serde(default)]
    pub empty: bool,
    /// Its lanes hold no audio over all of the stretch: ranked last, never
    /// comped from.
    #[serde(default)]
    pub unplayable: bool,
    /// Its hits were never found: not judged.
    #[serde(default)]
    pub undetected: bool,
    /// The comp plays it there now.
    #[serde(default)]
    pub current: bool,
    /// The stretch is kept comped from it.
    #[serde(default)]
    pub kept: bool,
    /// It's the group's main take.
    #[serde(default)]
    pub main: bool,
    /// Its rank by hand there: 1 to 3 up, −1 down, 0 none.
    #[serde(default)]
    pub rating: i8,
}

/// A stretch's ranking.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StretchRanking {
    pub stretch: Stretch,
    /// The part as the takes play it there: the hits of the take most
    /// alike to all the others.
    #[serde(default)]
    pub part: Vec<Hit>,
    /// Best first.
    pub takes: Vec<TakeRank>,
    /// What to do before every take can be judged, if anything.
    #[serde(default)]
    pub note: String,
}

/// One seam of a comp, where the group switches from one take to another,
/// and where it's heard least.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SeamSurvey {
    pub at: f64,
    pub before: Take,
    pub after: Take,
    /// How much the cut where it is is heard (about 1: as loud as what
    /// covers it).
    pub heard: f64,
    pub best_at: f64,
    pub heard_best: f64,
    /// Whether it's enough better there to move (`comping_dsp::moves`).
    pub moves: bool,
}

/// A phrase and the take to comp it from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BestCompChoice {
    pub stretch: Stretch,
    pub take: Take,
    pub score: f64,
}

/// How many bars a phrase spans unless a request says (the old
/// `comp_song::PHRASE_BARS`).
pub const PHRASE_BARS: f64 = 4.0;

fn phrase_bars() -> f64 {
    PHRASE_BARS
}

/// The comp analyses anyone can ask for. Each changes nothing. As JSON
/// `{"action": "rank_takes", "stretches": [{"start": 12, "end": 14}]}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum CompAnalysisAction {
    /// Every take of the group ranked for each stretch (`COMP_CANDIDATES`).
    RankTakes { stretches: Vec<Stretch> },
    /// Every seam of the comp within `start..end` (none: all), with where
    /// each is heard least (`COMP_SEAMS`'s survey; a dry run).
    SurveySeams {
        #[serde(default)]
        start: Option<f64>,
        #[serde(default)]
        end: Option<f64>,
    },
    /// The best take for every phrase of `phrase_bars` bars over the
    /// stretches (none: the whole song), kept stretches left out, the main
    /// take held to: only the phrases whose best take isn't playing
    /// (`COMP_BEST`'s plan; a dry run). Proposed into the comp that plays;
    /// with `auto`, into a new comp named [`AUTO_COMP`], a copy of the one
    /// that plays, which is chosen, so the comp that played is left as it
    /// was to go back to.
    ProposeBestComp {
        #[serde(default)]
        stretches: Vec<Stretch>,
        #[serde(default = "phrase_bars")]
        phrase_bars: f64,
        #[serde(default)]
        auto: bool,
    },
    /// The comp's seam nearest `at` trimmed: the take before ends, and the
    /// take after starts, `before_ms` ahead of the first attack there (of
    /// either take), with crossfades that long, so the downbeat sounds once
    /// (`COMP_SEAM_TRIM`; the double kick at a take switch). Nothing else of
    /// the comp moves. Proposed, as ordinary comping actions.
    TrimSeam {
        at: f64,
        #[serde(default = "trim_before_ms")]
        before_ms: f64,
    },
}

/// The name of the comp an automatic best comp is made in (a second one is
/// `Auto 2`, and so on).
pub const AUTO_COMP: &str = "Auto";

/// How far ahead of the attack a trimmed seam is, by default, ms.
pub const TRIM_BEFORE_MS: f64 = 3.0;

fn trim_before_ms() -> f64 {
    TRIM_BEFORE_MS
}

/// What an analysis answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "answer", rename_all = "snake_case")]
pub enum CompAnalysisAnswer {
    Ranking {
        stretches: Vec<StretchRanking>,
    },
    Seams {
        seams: Vec<SeamSurvey>,
    },
    Best {
        phrases: u32,
        choices: Vec<BestCompChoice>,
    },
    /// A seam trimmed: where it was, where it goes, the attack it's put
    /// ahead of, and the takes either side. None found: `seam` is `None`.
    Trimmed {
        seam: Option<SeamTrim>,
    },
}

/// A seam's trim ([`CompAnalysisAction::TrimSeam`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SeamTrim {
    pub at: f64,
    pub to: f64,
    pub attack: f64,
    pub before: Take,
    pub after: Take,
}

impl CompAnalysisAction {
    /// Whether it can be asked: every stretch a time with length, at least
    /// one stretch to rank, a phrase of a bar or more.
    pub fn check(&self) -> Result<(), CompAnalysisError> {
        let stretch = |stretch: &Stretch| {
            if !stretch.start.is_finite() || !stretch.end.is_finite() {
                Err(CompAnalysisError::NotATime)
            } else if stretch.end <= stretch.start {
                Err(CompAnalysisError::EmptyStretch {
                    start: stretch.start,
                    end: stretch.end,
                })
            } else {
                Ok(())
            }
        };
        match self {
            CompAnalysisAction::RankTakes { stretches } => {
                if stretches.is_empty() {
                    return Err(CompAnalysisError::NoStretch);
                }
                stretches.iter().try_for_each(stretch)
            }
            CompAnalysisAction::SurveySeams { start, end } => {
                if start.is_some_and(|at| !at.is_finite()) || end.is_some_and(|at| !at.is_finite()) {
                    return Err(CompAnalysisError::NotATime);
                }
                match (start, end) {
                    (Some(start), Some(end)) => stretch(&Stretch { start: *start, end: *end }),
                    _ => Ok(()),
                }
            }
            CompAnalysisAction::ProposeBestComp {
                stretches, phrase_bars, ..
            } => {
                if !phrase_bars.is_finite() || *phrase_bars < 1.0 {
                    return Err(CompAnalysisError::PhraseTooShort { bars: *phrase_bars });
                }
                stretches.iter().try_for_each(stretch)
            }
            CompAnalysisAction::TrimSeam { at, before_ms } => {
                if !at.is_finite() || !before_ms.is_finite() || *before_ms < 0.0 {
                    return Err(CompAnalysisError::NotATime);
                }
                Ok(())
            }
        }
    }
}

/// Why an analysis can't be asked.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum CompAnalysisError {
    #[error("that isn't a time")]
    NotATime,
    #[error("a stretch from {start} to {end} has no length")]
    EmptyStretch { start: f64, end: f64 },
    #[error("say which stretch to rank")]
    NoStretch,
    #[error("a phrase of {bars} bars: a bar at least")]
    PhraseTooShort { bars: f64 },
}

/// The JSON Schema of [`CompAnalysisAction`].
pub fn analysis_action_schema() -> schemars::Schema {
    schemars::schema_for!(CompAnalysisAction)
}
