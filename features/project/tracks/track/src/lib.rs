//! Tracks: what they're called, their order and folders, and how loud each
//! one is in the mix. Values and pure functions, so the engine, the screens
//! and every test share one set of rules.
//!
//! - [`Track`] and [`Tracks`]: the tracks in order. A track in a folder
//!   names its folder track as its `parent`.
//! - [`TrackAction`]: everything anyone can do to tracks, and
//!   [`Tracks::apply`]: what each does, and when it's refused.
//! - [`Mix`]: what a track's volume, pan, mute and solo come to, per side.
//! - [`TrackList`]: the service whoever holds the tracks implements.
//!
//! A track knows nothing about what's on it: items name their track.
//!
//! **Not here yet** (today's Tracks service has them; each has a home):
//! colour, visibility and height (here, when a screen needs them); record
//! arm, input, monitoring (`recording`); polarity, automation mode,
//! channel count, groups and VCAs, folder summing (`mixer`, step 4); lanes,
//! comping (`take`); render-live (`engine/graph`); ext state
//! (`project`); selection (presence, never the document).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A track. Chosen by whoever adds it (at random, or by an importer), so
/// two people adding tracks at once never pick the same one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct TrackId(pub u64);

/// The loudest a track's volume goes: 4 is about +12 dB.
pub const MAX_GAIN: f64 = 4.0;

/// One track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Track {
    pub id: TrackId,
    pub name: String,
    /// The folder track it's in, if it's in one.
    #[serde(default)]
    pub parent: Option<TrackId>,
    /// Volume as a gain: 1 is unchanged, 0 is silent, up to [`MAX_GAIN`].
    #[serde(default = "unity")]
    pub gain: f64,
    /// −1 is hard left, 0 the middle, 1 hard right.
    #[serde(default)]
    pub pan: f64,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub soloed: bool,
}

fn unity() -> f64 {
    1.0
}

impl Track {
    /// A track at unity gain, in the middle, in no folder.
    pub fn new(id: TrackId, name: impl Into<String>) -> Track {
        Track {
            id,
            name: name.into(),
            parent: None,
            gain: 1.0,
            pan: 0.0,
            muted: false,
            soloed: false,
        }
    }

    fn gain_ok(gain: f64) -> bool {
        (0.0..=MAX_GAIN).contains(&gain)
    }

    fn pan_ok(pan: f64) -> bool {
        (-1.0..=1.0).contains(&pan)
    }
}

/// What a track's volume, pan, mute and solo come to: a gain for each side.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Mix {
    pub left: f32,
    pub right: f32,
}

impl Mix {
    /// Silent: a muted track, or one not soloed while another is.
    pub const SILENT: Mix = Mix { left: 0.0, right: 0.0 };
    /// Unchanged.
    pub const UNITY: Mix = Mix { left: 1.0, right: 1.0 };
}

/// Every track, in order from the top.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tracks {
    list: Vec<Track>,
}

impl Tracks {
    /// The tracks to show and play, from whatever a merged document holds:
    /// a repeated id keeps its first, a gain or pan out of range is
    /// brought into it, and a parent that's missing or would make a loop
    /// is dropped (the track shows at the top level). Nothing is lost.
    pub fn from_tracks(tracks: impl IntoIterator<Item = Track>) -> Tracks {
        let mut list: Vec<Track> = Vec::new();
        for mut track in tracks {
            if list.iter().any(|kept| kept.id == track.id) {
                continue;
            }
            track.gain = if track.gain.is_nan() {
                1.0
            } else {
                track.gain.clamp(0.0, MAX_GAIN)
            };
            track.pan = if track.pan.is_nan() { 0.0 } else { track.pan.clamp(-1.0, 1.0) };
            list.push(track);
        }
        let mut tracks = Tracks { list };
        for n in 0..tracks.list.len() {
            let (id, parent) = (tracks.list[n].id, tracks.list[n].parent);
            if parent.is_some_and(|parent| tracks.get(parent).is_none() || tracks.is_within(parent, id)) {
                tracks.list[n].parent = None;
            }
        }
        tracks
    }

    pub fn all(&self) -> &[Track] {
        &self.list
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn get(&self, id: TrackId) -> Option<&Track> {
        self.list.iter().find(|track| track.id == id)
    }

    /// Where a track is, from the top.
    pub fn index_of(&self, id: TrackId) -> Option<usize> {
        self.list.iter().position(|track| track.id == id)
    }

    /// Whether `track` is `folder` or inside it, however deep. Stops on a
    /// loop instead of going round it.
    pub fn is_within(&self, track: TrackId, folder: TrackId) -> bool {
        let mut at = Some(track);
        for _ in 0..=self.list.len() {
            match at {
                Some(id) if id == folder => return true,
                Some(id) => at = self.get(id).and_then(|track| track.parent),
                None => return false,
            }
        }
        false
    }

    /// What `id` sounds like in the mix: muted is silent; while any track
    /// is soloed, a track that isn't is silent; otherwise its gain, panned
    /// by balance (the far side turned down, the near side left alone).
    /// Folders don't sum yet, so a folder's own settings reach only itself.
    pub fn mix(&self, id: TrackId) -> Mix {
        let Some(track) = self.get(id) else { return Mix::SILENT };
        let soloing = self.list.iter().any(|track| track.soloed);
        if track.muted || (soloing && !track.soloed) {
            return Mix::SILENT;
        }
        Mix {
            left: (track.gain * (1.0 - track.pan).min(1.0)) as f32,
            right: (track.gain * (1.0 + track.pan).min(1.0)) as f32,
        }
    }

    fn track_mut(&mut self, id: TrackId) -> Result<&mut Track, TrackError> {
        self.list
            .iter_mut()
            .find(|track| track.id == id)
            .ok_or(TrackError::NoSuchTrack { id })
    }

    fn check_parent(&self, id: TrackId, parent: Option<TrackId>) -> Result<(), TrackError> {
        let Some(parent) = parent else { return Ok(()) };
        if self.get(parent).is_none() {
            return Err(TrackError::NoSuchTrack { id: parent });
        }
        if self.is_within(parent, id) {
            return Err(TrackError::FolderLoop { id, parent });
        }
        Ok(())
    }

    /// The tracks after `action`, or why it's refused. The one rule: the
    /// document applies an action with it, and a screen asks it whether a
    /// control is enabled.
    pub fn apply(&self, action: &TrackAction) -> Result<Tracks, TrackError> {
        let mut next = self.clone();
        match action {
            TrackAction::AddTrack { track } => {
                if self.get(track.id).is_some() {
                    return Err(TrackError::TrackExists { id: track.id });
                }
                check_levels(track.gain, track.pan)?;
                // A new track has nothing inside it, so a parent can't make a loop.
                if let Some(parent) = track.parent.filter(|parent| self.get(*parent).is_none()) {
                    return Err(TrackError::NoSuchTrack { id: parent });
                }
                next.list.push(track.clone());
            }
            TrackAction::RemoveTrack { id } => {
                let at = self.index_of(*id).ok_or(TrackError::NoSuchTrack { id: *id })?;
                if self.list.iter().any(|track| track.parent == Some(*id)) {
                    return Err(TrackError::FolderNotEmpty { id: *id });
                }
                next.list.remove(at);
            }
            TrackAction::RenameTrack { id, name } => next.track_mut(*id)?.name.clone_from(name),
            TrackAction::MoveTrack { id, to, parent } => {
                let from = self.index_of(*id).ok_or(TrackError::NoSuchTrack { id: *id })?;
                let to = *to as usize;
                if to >= self.list.len() {
                    return Err(TrackError::OutOfRange {
                        to: to as u32,
                        count: self.list.len() as u32,
                    });
                }
                self.check_parent(*id, *parent)?;
                let mut track = next.list.remove(from);
                track.parent = *parent;
                next.list.insert(to, track);
            }
            TrackAction::SetVolume { id, gain } => {
                check_levels(*gain, 0.0)?;
                next.track_mut(*id)?.gain = *gain;
            }
            TrackAction::SetPan { id, pan } => {
                check_levels(1.0, *pan)?;
                next.track_mut(*id)?.pan = *pan;
            }
            TrackAction::SetMute { id, muted } => next.track_mut(*id)?.muted = *muted,
            TrackAction::SetSolo { id, soloed } => next.track_mut(*id)?.soloed = *soloed,
        }
        Ok(next)
    }
}

fn check_levels(gain: f64, pan: f64) -> Result<(), TrackError> {
    if !Track::gain_ok(gain) {
        return Err(TrackError::GainOutOfRange { gain });
    }
    if !Track::pan_ok(pan) {
        return Err(TrackError::PanOutOfRange { pan });
    }
    Ok(())
}

/// Everything anyone can do to tracks. As JSON an action is
/// `{"action": "set_volume", "id": 3, "gain": 0.5}`; the doc comments are
/// the descriptions the command line and MCP show.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum TrackAction {
    /// Add a track at the bottom (in its folder, if it names one).
    AddTrack { track: Track },
    /// Remove a track. A folder must be emptied first.
    RemoveTrack { id: TrackId },
    /// Rename a track.
    RenameTrack { id: TrackId, name: String },
    /// Move a track to position `to` from the top (0 is first), in a folder or none.
    MoveTrack {
        id: TrackId,
        to: u32,
        #[serde(default)]
        parent: Option<TrackId>,
    },
    /// Set a track's volume as a gain: 1 unchanged, 0 silent, at most 4.
    SetVolume { id: TrackId, gain: f64 },
    /// Set a track's pan: −1 hard left, 0 middle, 1 hard right.
    SetPan { id: TrackId, pan: f64 },
    /// Mute or unmute a track.
    SetMute { id: TrackId, muted: bool },
    /// Solo or unsolo a track. While any track is soloed, only soloed tracks sound.
    SetSolo { id: TrackId, soloed: bool },
}

/// Why a track action was refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum TrackError {
    #[error("there's no track {}", id.0)]
    NoSuchTrack { id: TrackId },
    #[error("track {} already exists", id.0)]
    TrackExists { id: TrackId },
    #[error("track {} is a folder with tracks in it: move or remove them first", id.0)]
    FolderNotEmpty { id: TrackId },
    #[error("track {} can't go inside track {}, which is inside it", id.0, parent.0)]
    FolderLoop { id: TrackId, parent: TrackId },
    #[error("position {to} is past the last of {count} tracks")]
    OutOfRange { to: u32, count: u32 },
    #[error("a gain of {gain} is outside 0 to {MAX_GAIN}")]
    GainOutOfRange { gain: f64 },
    #[error("a pan of {pan} is outside −1 to 1")]
    PanOutOfRange { pan: f64 },
}

/// The tracks, as everything outside the document sees them. Whatever
/// holds the project implements it (`project-document`); a test hands over
/// the generated `FakeTrackList`.
#[architect::service(fake)]
pub trait TrackList {
    /// Run a track action. `Err` is why it was refused, and nothing changed.
    #[traced(name = "action", record(action))]
    fn execute(&self, action: TrackAction) -> Result<(), TrackError>;

    /// Every track, in order.
    #[traced(skip)]
    fn tracks(&self) -> Tracks;
}

/// The JSON Schema of [`TrackAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(TrackAction)
}

#[cfg(test)]
mod tests;
