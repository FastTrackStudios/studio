//! What the mixer shows, by name: where its strips are scrolled. A
//! window's own (not the document's), so the wheel over the strips,
//! `session do mixer_view.…` and MCP move the same view the same way.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A mixer view action, as JSON `{"action": "scroll_mixer", "by": 48}`.
/// Distances are the strips' own pixels, left to right.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum MixerViewAction {
    /// The strips scrolled `by` pixels (left below zero): the wheel.
    ScrollMixer { by: f64 },
    /// The strips scrolled so `x` is at the left edge.
    ScrollMixerTo { x: f64 },
    /// The master's loudness (integrated, true peak, its history) measured
    /// afresh from now on.
    ResetLoudness,
    /// Inspect the downstream prints or switch them in one document step.
    PrintPath {
        track: track::TrackId,
        #[serde(default)]
        operation: PrintOperation,
    },
    /// The named mix versions window and its level-matched previews.
    MixVersions {
        #[serde(default)]
        operation: VersionOperation,
        #[serde(default)]
        id: Option<u64>,
    },
    /// Inspect, store or compare a strip. Without a track use the master.
    CompareInserts {
        track: Option<track::TrackId>,
        #[serde(default)]
        operation: InsertOperation,
    },
    /// Show the VCA followers or folder/bus inputs. Omit track for all.
    ShowOnly {
        track: Option<track::TrackId>,
        #[serde(default)]
        vca: bool,
    },
}

impl MixerViewAction {
    /// Where the strips are scrolled to after it, from `at`, with
    /// `room` pixels past the left edge to scroll through (the strips'
    /// length less the view's width): always within `0..=room`. One that
    /// isn't a scroll leaves them there.
    ///
    /// # Errors
    ///
    /// A distance that isn't a number.
    pub fn scrolled(self, at: f64, room: f64) -> Result<f64, MixerViewError> {
        let to = match self {
            MixerViewAction::ScrollMixer { by } if by.is_finite() => at + by,
            MixerViewAction::ScrollMixerTo { x } if x.is_finite() => x,
            MixerViewAction::PrintPath { .. }
            | MixerViewAction::MixVersions { .. }
            | MixerViewAction::CompareInserts { .. }
            | MixerViewAction::ShowOnly { .. }
            | MixerViewAction::ResetLoudness => at,
            MixerViewAction::ScrollMixer { .. } | MixerViewAction::ScrollMixerTo { .. } => return Err(MixerViewError::NotADistance),
        };
        Ok(to.clamp(0.0, room.max(0.0)))
    }
}

/// Why a mixer view action was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum MixerViewError {
    #[error("a scroll is a number of pixels")]
    NotADistance,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum InsertOperation {
    #[default]
    Show,
    Store,
    Swap,
    Close,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VersionOperation {
    #[default]
    Show,
    Prepare,
    Status,
    A,
    B,
    Stop,
    Close,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PrintOperation {
    #[default]
    Preview,
    Live,
    Replace,
    Restore,
}
