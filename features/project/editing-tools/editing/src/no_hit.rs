//! Markers with no hit under them: what a detector took for a stroke and
//! isn't, a marker put beside its stroke, or one left where a take without
//! the stroke plays now.

use alloc::{string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{ClassLabel, EventId, TrackId};

/// A marker where none of its class's mics hears a stroke begin.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NoHit {
    pub event: EventId,
    pub class: ClassLabel,
    /// The mic listened to first: where the marker is shown.
    pub track: TrackId,
    /// Where it is marked, recorded time.
    pub at: f64,
    /// Where it plays, project seconds.
    pub plays: f64,
    /// The same, as bar, beat and hundredths: `118.4.25`.
    pub count: String,
    /// The stroke it was probably meant for: how far from the marker it
    /// begins, ms (before: negative). None: no stroke without a marker of its
    /// own is near.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nearest_ms: Option<f64>,
}

/// The markers of a group with no hit under them, in the order they play.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NoHits {
    pub markers: Vec<NoHit>,
    /// How many there are in all, listed or not.
    pub count: u32,
    /// How many markers were listened to.
    pub heard: u32,
}
