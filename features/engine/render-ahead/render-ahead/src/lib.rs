//! The render ahead: the engine renders the tracks nobody plays live ahead
//! of the playhead, on a thread of their own, and the live ones in the
//! audio callback, so a busy machine eats into the time rendered ahead
//! rather than into the callback's deadline.
//!
//! Two pieces of state, kept in two places (old
//! `engine-core/src/render_ahead.rs` at `6985ad98f`):
//!
//! - [`RenderAhead`]: whether it renders ahead and how far. **This
//!   device's setting**, not the song's: kept with the engine's settings
//!   (old `~/.config/fts/render-ahead.json`), never in the project
//!   document or synced. [`RenderAheadAction`] changes it.
//! - [`LiveTracks`]: the tracks the song keeps live always (REAPER's
//!   "prevent anticipative FX", its `PERF` line). **Document state**: saved
//!   and synced with the song. [`LiveTrackAction`] changes it.
//!
//! An armed, monitored or MIDI-played track, or one with a plugin's window
//! open, is live anyway: that is the engine's choice at the moment, not
//! state here.
//!
//! How the render ahead went (how far ahead it is, its underruns and
//! rewinds) is a reading: `performance-meter`'s `AudioHealth`.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::collections::BTreeSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

/// The deepest render ahead taken, ms.
pub const MOST_MS: u32 = 2_000;

/// The depths the Settings page offers, ms, REAPER's default among them.
pub const DEPTHS: [u32; 4] = [50, 100, 200, 400];

/// The guard blocks taken, frames (Buffer Guard: the tracks ahead are
/// processed in blocks of this size, whatever the device's).
pub const FEWEST_BLOCK: u32 = 64;
pub const MOST_BLOCK: u32 = 8_192;

/// The guard blocks the Settings page offers, frames (Logic's and Studio
/// One's process buffers among them).
pub const BLOCKS: [u32; 4] = [256, 512, 1_024, 2_048];

/// The guard block a setting saved before it existed takes.
const fn default_block() -> u32 {
    1_024
}

/// Whether the engine renders ahead, and how far.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct RenderAhead {
    pub on: bool,
    /// How far ahead of the playhead, ms: 1 to [`MOST_MS`].
    pub depth_ms: u32,
    /// The guard block: what the tracks ahead are processed in, frames,
    /// [`FEWEST_BLOCK`] to [`MOST_BLOCK`] (a setting saved before it
    /// existed: 1,024).
    #[serde(default = "default_block")]
    pub block_frames: u32,
}

impl Default for RenderAhead {
    /// A new device renders 200 ms ahead in blocks of 1,024 frames.
    fn default() -> Self {
        RenderAhead {
            on: true,
            depth_ms: 200,
            block_frames: default_block(),
        }
    }
}

impl RenderAhead {
    /// The setting after `action`. Nothing is refused: a depth outside 1 to
    /// [`MOST_MS`] is held to it, as the old engine did (`set`'s
    /// `clamp(1, MOST_MS)`). Taking it up opens the audio device again,
    /// which is the engine's to do when the setting changed.
    pub fn apply(&self, action: &RenderAheadAction) -> RenderAhead {
        match action {
            RenderAheadAction::SetRenderAhead {
                on,
                depth_ms,
                block_frames,
            } => RenderAhead {
                on: on.unwrap_or(self.on),
                depth_ms: depth_ms.unwrap_or(self.depth_ms).clamp(1, MOST_MS),
                block_frames: block_frames.unwrap_or(self.block_frames).clamp(FEWEST_BLOCK, MOST_BLOCK),
            },
        }
    }
}

/// Changing the render ahead. As JSON
/// `{"action": "set_render_ahead", "depth_ms": 400}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum RenderAheadAction {
    /// Render ahead or not, how far, and in what blocks; any left out
    /// stays. Old `SESSION_RENDER_AHEAD` (which had no block).
    SetRenderAhead {
        #[serde(default)]
        on: Option<bool>,
        #[serde(default)]
        depth_ms: Option<u32>,
        #[serde(default)]
        block_frames: Option<u32>,
    },
}

/// The tracks the song keeps live always.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct LiveTracks {
    tracks: BTreeSet<TrackId>,
}

impl LiveTracks {
    pub fn from_tracks(tracks: impl IntoIterator<Item = TrackId>) -> LiveTracks {
        LiveTracks {
            tracks: tracks.into_iter().collect(),
        }
    }

    /// Whether `track` is kept live always.
    pub fn is_live(&self, track: TrackId) -> bool {
        self.tracks.contains(&track)
    }

    pub fn tracks(&self) -> impl Iterator<Item = TrackId> + '_ {
        self.tracks.iter().copied()
    }

    /// Without the tracks that are gone (a removed track's flag goes with it).
    pub fn retain(&self, keep: impl Fn(TrackId) -> bool) -> LiveTracks {
        LiveTracks::from_tracks(self.tracks().filter(|track| keep(*track)))
    }

    /// The live tracks after `action`. Nothing is refused: whether the
    /// track exists is the project's rule, checked where tracks are known.
    pub fn apply(&self, action: &LiveTrackAction) -> LiveTracks {
        let mut next = self.clone();
        match action {
            LiveTrackAction::SetTrackRenderLive { track, live: true } => {
                next.tracks.insert(*track);
            }
            LiveTrackAction::SetTrackRenderLive { track, live: false } => {
                next.tracks.remove(track);
            }
        }
        next
    }
}

/// Changing which tracks are live always. As JSON
/// `{"action": "set_track_render_live", "track": 4, "live": true}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum LiveTrackAction {
    /// Keep `track` rendered live always, or let it render ahead when
    /// nothing plays it. Old `TRACK_RENDER_LIVE` (whose toggle, `on` left
    /// out, is the caller's: it reads [`LiveTracks::is_live`] first).
    SetTrackRenderLive { track: TrackId, live: bool },
}

/// The JSON Schema of [`RenderAheadAction`].
pub fn render_ahead_schema() -> schemars::Schema {
    schemars::schema_for!(RenderAheadAction)
}

/// The JSON Schema of [`LiveTrackAction`].
pub fn live_track_schema() -> schemars::Schema {
    schemars::schema_for!(LiveTrackAction)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_devices_render_ahead() {
        assert_eq!(
            RenderAhead::default(),
            RenderAhead {
                on: true,
                depth_ms: 200,
                block_frames: 1_024
            }
        );
        assert!(DEPTHS.contains(&RenderAhead::default().depth_ms));
        assert!(BLOCKS.contains(&RenderAhead::default().block_frames));
    }

    #[test]
    fn omitted_fields_take_the_default_and_an_explicit_off_survives() {
        let partial: RenderAhead = serde_json::from_str(r#"{"depth_ms": 400}"#).unwrap();
        assert_eq!(
            partial,
            RenderAhead {
                depth_ms: 400,
                ..RenderAhead::default()
            }
        );
        let off: RenderAhead = serde_json::from_str(r#"{"on": false}"#).unwrap();
        assert!(!off.on);
        assert_eq!(
            serde_json::from_str::<RenderAhead>(&serde_json::to_string(&off).unwrap()).unwrap(),
            off
        );
    }

    #[test]
    fn set_render_ahead_changes_what_it_names() {
        let off = RenderAhead::default().apply(&RenderAheadAction::SetRenderAhead {
            on: Some(false),
            depth_ms: None,
            block_frames: None,
        });
        assert_eq!(
            off,
            RenderAhead {
                on: false,
                depth_ms: 200,
                block_frames: 1_024
            }
        );
        let deeper = off.apply(&RenderAheadAction::SetRenderAhead {
            on: None,
            depth_ms: Some(400),
            block_frames: None,
        });
        assert_eq!(
            deeper,
            RenderAhead {
                on: false,
                depth_ms: 400,
                block_frames: 1_024
            }
        );
        let bigger = deeper.apply(&RenderAheadAction::SetRenderAhead {
            on: None,
            depth_ms: None,
            block_frames: Some(2_048),
        });
        assert_eq!(
            bigger,
            RenderAhead {
                on: false,
                depth_ms: 400,
                block_frames: 2_048
            }
        );
    }

    #[test]
    fn a_depth_out_of_range_is_held_to_it() {
        let set = |ms| {
            RenderAhead::default()
                .apply(&RenderAheadAction::SetRenderAhead {
                    on: None,
                    depth_ms: Some(ms),
                    block_frames: None,
                })
                .depth_ms
        };
        assert_eq!((set(0), set(5_000), set(2_000)), (1, MOST_MS, 2_000));
    }

    #[test]
    fn a_guard_block_out_of_range_is_held_to_it() {
        let set = |frames| {
            RenderAhead::default()
                .apply(&RenderAheadAction::SetRenderAhead {
                    on: None,
                    depth_ms: None,
                    block_frames: Some(frames),
                })
                .block_frames
        };
        assert_eq!((set(0), set(100_000), set(512)), (FEWEST_BLOCK, MOST_BLOCK, 512));
    }

    /// A setting saved before the guard block existed loads, with 1,024.
    #[test]
    fn a_setting_saved_without_a_block_loads_with_the_default() {
        let old: RenderAhead = serde_json::from_str(r#"{"on": false, "depth_ms": 100}"#).unwrap();
        assert_eq!(
            old,
            RenderAhead {
                on: false,
                depth_ms: 100,
                block_frames: 1_024
            }
        );
        let action: RenderAheadAction = serde_json::from_str(r#"{"action": "set_render_ahead", "depth_ms": 50}"#).unwrap();
        assert_eq!(
            action,
            RenderAheadAction::SetRenderAhead {
                on: None,
                depth_ms: Some(50),
                block_frames: None
            }
        );
    }

    #[test]
    fn set_track_render_live_keeps_and_frees_a_track() {
        let live = LiveTracks::default().apply(&LiveTrackAction::SetTrackRenderLive {
            track: TrackId(4),
            live: true,
        });
        assert!(live.is_live(TrackId(4)) && !live.is_live(TrackId(5)));
        let again = live.apply(&LiveTrackAction::SetTrackRenderLive {
            track: TrackId(4),
            live: true,
        });
        assert_eq!(again, live, "keeping a live track live changes nothing");
        let freed = live.apply(&LiveTrackAction::SetTrackRenderLive {
            track: TrackId(4),
            live: false,
        });
        assert_eq!(freed, LiveTracks::default());
    }

    #[test]
    fn a_removed_track_takes_its_flag() {
        let live = LiveTracks::from_tracks([TrackId(1), TrackId(2)]);
        assert_eq!(
            live.retain(|track| track != TrackId(1)).tracks().collect::<alloc::vec::Vec<_>>(),
            [TrackId(2)]
        );
    }

    #[test]
    fn actions_read_as_json() {
        let action: LiveTrackAction = serde_json::from_str(r#"{"action": "set_track_render_live", "track": 4, "live": true}"#).unwrap();
        assert_eq!(
            action,
            LiveTrackAction::SetTrackRenderLive {
                track: TrackId(4),
                live: true
            }
        );
        let action: RenderAheadAction = serde_json::from_str(r#"{"action": "set_render_ahead", "depth_ms": 400}"#).unwrap();
        assert_eq!(
            action,
            RenderAheadAction::SetRenderAhead {
                on: None,
                depth_ms: Some(400),
                block_frames: None
            }
        );
        assert_eq!(serde_json::to_string(&LiveTracks::from_tracks([TrackId(3)])).unwrap(), "[3]");
        assert!(render_ahead_schema().as_object().is_some() && live_track_schema().as_object().is_some());
    }
}
