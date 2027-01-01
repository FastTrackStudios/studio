//! Launching the grid's clips, and what plays from it now. None of it is
//! kept with the song.

use alloc::{string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

use crate::SceneId;

/// Everything anyone can launch. Each waits for the grid's beat
/// (`clip_grid.set_quantize`); while the song is stopped, launching starts
/// it, from the playhead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ClipLaunchAction {
    /// Play a clip round and round in place of what its track plays.
    LaunchClip { track: TrackId, scene: SceneId },
    /// Launch every clip of a scene together. A track playing another clip
    /// and with none here stops; one that plays the arrangement plays on.
    LaunchScene { scene: SceneId },
    /// A track's clip stops, and the track is silent.
    StopTrack { track: TrackId },
    /// Every clip stops.
    StopClips,
    /// A track plays its items on the timeline again; every track, when none
    /// is named.
    BackToArrangement {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        track: Option<TrackId>,
    },
    /// Record on a track into an empty slot: an ordinary recording, from the
    /// playhead on, whose take fills the slot in whole bars when it's
    /// stopped. The track must be armed.
    RecordClip { track: TrackId, scene: SceneId },
}

/// Why nothing was launched.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum ClipLaunchError {
    #[error("that slot is empty")]
    NoClip { track: TrackId, scene: SceneId },
    #[error("there's no scene {}", id.0)]
    NoScene { id: SceneId },
    #[error("that slot is filled: empty it first")]
    SlotFilled { track: TrackId, scene: SceneId },
    #[error("track {} isn't armed", track.0)]
    NotArmed { track: TrackId },
    #[error("it didn't record: {why}")]
    NotRecorded { why: String },
    #[error("the song plays on another computer: launch it there")]
    Elsewhere,
}

/// What a track plays.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "plays", rename_all = "snake_case")]
pub enum Plays {
    #[default]
    Arrangement,
    /// Its clip was stopped.
    Nothing,
    Clip {
        scene: SceneId,
    },
}

/// What a track goes on to.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Coming {
    #[serde(flatten)]
    pub to: Plays,
    /// Quarter notes until then.
    pub beats: f64,
    /// The clip goes on by itself; nobody launched it.
    #[serde(default)]
    pub by_itself: bool,
}

/// One track that isn't, or won't be, with the arrangement.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TrackNow {
    pub track: TrackId,
    #[serde(flatten)]
    pub now: Plays,
    /// How far through its clip it is, 0 to 1.
    #[serde(default)]
    pub through: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<Coming>,
}

/// What plays from the grid now. A track not named here plays the
/// arrangement.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ClipsNow {
    pub tracks: Vec<TrackNow>,
    /// The slot being recorded into.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recording: Option<(TrackId, SceneId)>,
}

impl ClipsNow {
    #[must_use]
    pub fn track(&self, track: TrackId) -> Option<&TrackNow> {
        self.tracks.iter().find(|now| now.track == track)
    }
}
