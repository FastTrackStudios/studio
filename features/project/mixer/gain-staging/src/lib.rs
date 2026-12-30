//! Gain staging: tracks brought to a loudness, by the gain each one needs.
//!
//! What was measured of a track ([`Heard`]) and what's wanted ([`Target`])
//! give one [`Move`] a track by one rule ([`moves`]): up or down by the
//! difference, held back where its true peak or its control's range would be
//! passed. The control ([`Where`]) is the trim, before the effects, or the
//! fader, after them. Measuring and doing the moves is the engine's.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{collections::BTreeSet, vec::Vec};

use render::Span;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

/// What a track is brought to.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Target {
    /// Integrated loudness, LUFS.
    #[serde(default = "staged")]
    pub lufs: f64,
    /// The true peak a move up may reach, dBTP.
    #[serde(default = "headroom")]
    pub max_true_peak: f64,
}

fn staged() -> f64 {
    -23.0
}

fn headroom() -> f64 {
    -6.0
}

impl Default for Target {
    fn default() -> Target {
        Target {
            lufs: staged(),
            max_true_peak: headroom(),
        }
    }
}

/// The gain that's moved.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Where {
    /// The trim: measured, and moved, before the effects, so each of them
    /// is fed the level it expects.
    #[default]
    Trim,
    /// The fader: measured and moved after them.
    Fader,
    /// Match one post-fader maximum (three seconds), then lock its fader.
    LockShortTerm,
}

impl Where {
    /// As far as the control goes, dB: the lowest and the highest.
    #[must_use]
    pub fn range(self) -> (f64, f64) {
        match self {
            Where::Trim => (mixer::MIN_TRIM, mixer::MAX_TRIM),
            Where::Fader | Where::LockShortTerm => (-150.0, 12.0),
        }
    }
}

/// What was measured of one track, where its control is, and what the
/// control stands at.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Heard {
    pub track: TrackId,
    pub integrated_lufs: f64,
    #[serde(default)]
    pub short_term_max_lufs: f64,
    pub true_peak_dbtp: f64,
    /// The trim or the fader now, dB.
    pub set_db: f64,
    /// It plays what other tracks send it (a folder, a bus), which its
    /// trim isn't on.
    #[serde(default)]
    pub received: bool,
    /// It would go twice: asked for with the folder it's in, moved with it
    /// (`together`), or with what's inside it, which moves it.
    #[serde(default)]
    pub nested: bool,
}

/// Why a track isn't brought all the way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Held {
    /// Nothing is heard of it there: it's left as it is.
    Silent,
    /// Its true peak would pass the target's.
    Peak,
    /// Its control goes no further.
    Range,
    /// What it plays comes from other tracks, and a trim is only on what
    /// is its own: its fader is the one to move.
    Received,
    /// Its folder's fader moves it, or what's inside it does: both would
    /// move it twice.
    Nested,
}

/// One track's move.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Move {
    pub track: TrackId,
    pub integrated_lufs: f64,
    #[serde(default)]
    pub short_term_max_lufs: f64,
    pub true_peak_dbtp: f64,
    /// Where its control goes, dB.
    pub to_db: f64,
    /// By how much, dB.
    pub by_db: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<Held>,
}

/// Quieter than this, LUFS, nothing is there to stage (the meter's own gate).
pub const GATE: f64 = -70.0;

/// Each track of `heard` brought to `target` on `control`. `together`: all
/// by one amount, so their balance stays: the loudest reaches the target,
/// held back for any one's peak or range.
#[must_use]
pub fn moves(heard: &[Heard], target: Target, control: Where, together: bool) -> Vec<Move> {
    let (low, high) = control.range();
    let out_of_reach = |of: &Heard| control == Where::Trim && of.received;
    let level = |of: &Heard| match control {
        Where::LockShortTerm => of.short_term_max_lufs,
        _ => of.integrated_lufs,
    };
    let moved = |of: &&Heard| level(of) > GATE && !out_of_reach(of) && !of.nested;
    // How far one may go, and what stops it there.
    let wanted = |of: &Heard| -> (f64, Option<Held>) {
        if level(of) <= GATE {
            return (0.0, Some(Held::Silent));
        }
        if out_of_reach(of) {
            return (0.0, Some(Held::Received));
        }
        if of.nested {
            return (0.0, Some(Held::Nested));
        }
        let mut by = target.lufs - level(of);
        let mut held = None;
        let room = target.max_true_peak - of.true_peak_dbtp;
        // Peaks hold back a move up; they never ask for one down.
        if by > 0.0 && by > room {
            (by, held) = (room.max(0.0), Some(Held::Peak));
        }
        let within = (of.set_db + by).clamp(low, high) - of.set_db;
        if (within - by).abs() > 1e-9 {
            (by, held) = (within, Some(Held::Range));
        }
        (by, held)
    };
    let one = together.then(|| {
        let sounding = heard.iter().filter(moved);
        let least = sounding.map(|of| wanted(of).0).min_by(f64::total_cmp).unwrap_or(0.0);
        heard.iter().filter(moved).fold(least, |by, of| by.max(low - of.set_db))
    });
    heard
        .iter()
        .map(|of| {
            let (alone, held) = wanted(of);
            let by = match one {
                Some(by) if moved(&of) => by,
                _ => alone,
            };
            Move {
                track: of.track,
                integrated_lufs: of.integrated_lufs,
                short_term_max_lufs: of.short_term_max_lufs,
                true_peak_dbtp: of.true_peak_dbtp,
                to_db: of.set_db + by,
                by_db: by,
                held: held.filter(|_| one.is_none() || alone <= by),
            }
        })
        .collect()
}

/// Gain staging, asked for by name (`gain_staging.match_loudness`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum GainStagingAction {
    /// Measure `tracks` over `span` and bring each to `target` on
    /// `control`, as one undo step; `dry_run` answers the moves and makes
    /// none. Answers [`Staged`].
    MatchLoudness(MatchLoudness),
}

/// What to bring where.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct MatchLoudness {
    pub tracks: BTreeSet<TrackId>,
    /// The stretch measured; none: the whole song.
    #[serde(default)]
    pub span: Option<Span>,
    #[serde(default)]
    pub target: Target,
    #[serde(default)]
    pub control: Where,
    /// All by one amount, their balance kept.
    #[serde(default)]
    pub together: bool,
    #[serde(default)]
    pub dry_run: bool,
}

impl MatchLoudness {
    /// Refused before anything is measured.
    ///
    /// # Errors
    /// No tracks, an empty stretch, or a target no level can be.
    pub fn check(&self) -> Result<(), Refused> {
        if self.tracks.is_empty() {
            return Err(Refused::NoTracks);
        }
        if self.control == Where::LockShortTerm && self.tracks.len() != 1 {
            return Err(Refused::OneFader);
        }
        if let Some(span) = self.span
            && span.check().is_err()
        {
            return Err(Refused::EmptySpan);
        }
        if !(GATE..=0.0).contains(&self.target.lufs) || !(GATE..=0.0).contains(&self.target.max_true_peak) {
            return Err(Refused::NoSuchLevel);
        }
        Ok(())
    }
}

/// What was moved, or would be.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Staged {
    pub control: Where,
    pub target: Target,
    pub moves: Vec<Move>,
    /// Whether they were made.
    pub done: bool,
}

impl Staged {
    /// Where every track was left as it is, held there by its peak: the
    /// highest of them, dBTP. Someone who asked for a move is told why
    /// there wasn't one.
    #[must_use]
    pub fn peak_that_held_all(&self) -> Option<f64> {
        let left = |moved: &Move| moved.by_db == 0.0 && moved.held == Some(Held::Peak);
        let peaks = self.moves.iter().map(|moved| moved.true_peak_dbtp);
        self.moves.iter().all(left).then(|| peaks.reduce(f64::max)).flatten()
    }

    /// Whether every track was left as it is because a trim isn't on what
    /// it plays ([`Held::Received`]).
    #[must_use]
    pub fn none_in_reach(&self) -> bool {
        !self.moves.is_empty() && self.moves.iter().all(|moved| moved.held == Some(Held::Received))
    }
}

/// Why nothing was staged.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum Refused {
    #[error("no tracks to bring to a level")]
    NoTracks,
    #[error("Choose one track or bus to level and lock")]
    OneFader,
    #[error("Unlock the fader before matching its level")]
    Locked,
    #[error("The target exceeds the peak limit or fader range. The fader was left unchanged")]
    Unreachable,
    #[error("no track {}", track.0)]
    NoSuchTrack { track: TrackId },
    #[error("that stretch of the song is empty")]
    EmptySpan,
    #[error("a target is a level from -70 to 0")]
    NoSuchLevel,
    #[error("nothing is heard on those tracks there")]
    Silent,
    #[error("couldn't measure: {why}")]
    NotMeasured { why: alloc::string::String },
    #[error("asked to stop")]
    Stopped,
}

#[cfg(test)]
mod tests;
