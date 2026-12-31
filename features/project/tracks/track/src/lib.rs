//! Tracks: what they're called, their order and their folders. Values and
//! pure functions, so the engine, the screens and every test share one set
//! of rules.
//!
//! - [`Track`] and [`Tracks`]: the tracks in order. A track in a folder
//!   names its folder track as its `parent`.
//! - [`TrackAction`]: everything anyone can do to tracks, and
//!   [`Tracks::apply`]: what each does, and when it's refused.
//! - [`TrackList`]: the service whoever holds the tracks implements.
//!
//! A track knows nothing about what's on it: items name their track.
//!
//! A track's volume, pan, mute, solo, polarity, record arm, input and
//! monitoring are its channel strip's (`mixer`); its sends and parent send
//! are `routing`'s; selection and folding are the `timeline`'s. Its height
//! is saved with the song, as REAPER's is: each window draws it times its
//! rows' zoom.
//!
//! **Not here yet** (today's Tracks service has them): colour, channel
//! count, groups and VCAs (`mixer`), lanes and comping (`take`),
//! render-live (`engine/graph`), ext state (`project`).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{borrow::ToOwned as _, format, string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A track. Chosen by whoever adds it (at random, or by an importer), so
/// two people adding tracks at once never pick the same one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct TrackId(pub u64);

/// A saved layout lists the tracks it knew. Tracks added later keep their
/// own visibility on each surface.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TrackView {
    pub name: String,
    pub tracks: Vec<TrackId>,
    pub arrangement: Vec<TrackId>,
    pub mixer: Vec<TrackId>,
    pub folded: Vec<TrackId>,
}

/// The name a new track called `name` takes: itself, or numbered past the
/// ones `taken` (`Kick 2`).
pub fn free_name(name: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(name) {
        return name.to_owned();
    }
    (2_u32..)
        .map(|n| format!("{name} {n}"))
        .find(|numbered| !taken(numbered))
        .expect("some number is free")
}

/// One track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Track {
    pub id: TrackId,
    pub name: String,
    /// The folder track it's in, if it's in one.
    #[serde(default)]
    pub parent: Option<TrackId>,
    /// How tall it's drawn, pixels at a rows' zoom of 1; none: the look's
    /// track height. Saved with the song (REAPER's `TRACKHEIGHT`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// Protect the track from deletion and its items from editing. Mixing stays available.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub edit_locked: bool,
    /// What it's for, when someone said so. A hint, never a rule: any track
    /// can hold any item. None: told from what it holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<TrackKind>,
}

/// What a track is for: what its icon shows, and how its lanes are laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TrackKind {
    Audio,
    Midi,
    Lighting,
    Video,
    Folder,
    Bus,
    /// Several kinds of item, each kind on a lane of its own.
    Mixed,
}

impl TrackKind {
    pub const ALL: [TrackKind; 7] = [
        TrackKind::Audio,
        TrackKind::Midi,
        TrackKind::Lighting,
        TrackKind::Video,
        TrackKind::Folder,
        TrackKind::Bus,
        TrackKind::Mixed,
    ];

    /// The word it's saved as.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            TrackKind::Audio => "audio",
            TrackKind::Midi => "midi",
            TrackKind::Lighting => "lighting",
            TrackKind::Video => "video",
            TrackKind::Folder => "folder",
            TrackKind::Bus => "bus",
            TrackKind::Mixed => "mixed",
        }
    }

    /// The kind saved as `word`. None for a word a newer Studio wrote.
    #[must_use]
    pub fn from_word(word: &str) -> Option<TrackKind> {
        TrackKind::ALL.into_iter().find(|kind| kind.word() == word)
    }
}

/// The tallest a track can be drawn, pixels.
pub const MAX_HEIGHT: u32 = 2000;

impl Track {
    /// A track in no folder.
    pub fn new(id: TrackId, name: impl Into<String>) -> Track {
        Track {
            id,
            name: name.into(),
            parent: None,
            height: None,
            edit_locked: false,
            kind: None,
        }
    }
}

/// Every track, in order from the top.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tracks {
    list: Vec<Track>,
}

impl Tracks {
    /// The tracks to show and play, from whatever a merged document holds:
    /// a repeated id keeps its first, and a parent that's missing or would
    /// make a loop is dropped (the track shows at the top level).
    pub fn from_tracks(tracks: impl IntoIterator<Item = Track>) -> Tracks {
        let mut list: Vec<Track> = Vec::new();
        for track in tracks {
            if !list.iter().any(|kept| kept.id == track.id) {
                list.push(track);
            }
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

    /// What `track` is called, then the folders it is in, from the inside
    /// out: what says the instrument on it.
    pub fn names(&self, track: TrackId) -> Vec<&str> {
        let mut names = Vec::new();
        let mut at = self.get(track);
        // (A loop is stopped instead of gone round.)
        while let Some(track) = at.filter(|_| names.len() < self.list.len()) {
            names.push(track.name.as_str());
            at = track.parent.and_then(|folder| self.get(folder));
        }
        names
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
                // A new track has nothing inside it, so a parent can't make a loop.
                if let Some(parent) = track.parent.filter(|parent| self.get(*parent).is_none()) {
                    return Err(TrackError::NoSuchTrack { id: parent });
                }
                next.list.push(track.clone());
            }
            TrackAction::RemoveTrack { id } => {
                let at = self.index_of(*id).ok_or(TrackError::NoSuchTrack { id: *id })?;
                if self.list[at].edit_locked {
                    return Err(TrackError::EditLocked { id: *id });
                }
                if self.list.iter().any(|track| track.parent == Some(*id)) {
                    return Err(TrackError::FolderNotEmpty { id: *id });
                }
                next.list.remove(at);
            }
            TrackAction::SetTrackEditLock { id, locked } => next.track_mut(*id)?.edit_locked = *locked,
            TrackAction::SetTrackType { id, kind } => next.track_mut(*id)?.kind = *kind,
            TrackAction::RenameTrack { id, name } => next.track_mut(*id)?.name.clone_from(name),
            TrackAction::SetHeight { id, height } => {
                if let Some(height) = height.filter(|height| !(1..=MAX_HEIGHT).contains(height)) {
                    return Err(TrackError::BadHeight { height });
                }
                next.track_mut(*id)?.height = *height;
            }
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
        }
        Ok(next)
    }
}

/// Everything anyone can do to tracks. As JSON an action is
/// `{"action": "rename_track", "id": 3, "name": "Bass"}`; the doc comments are
/// the descriptions the command line and MCP show.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum TrackAction {
    /// Add a track at the bottom (in its folder, if it names one).
    AddTrack { track: Track },
    /// Remove a track. A folder must be emptied first.
    RemoveTrack { id: TrackId },
    /// Protect all items on this track, independently of the volume lock.
    SetTrackEditLock { id: TrackId, locked: bool },
    /// Say what a track is for, or leave it to what it holds (none).
    SetTrackType {
        id: TrackId,
        #[serde(default)]
        kind: Option<TrackKind>,
    },
    /// Rename a track.
    RenameTrack { id: TrackId, name: String },
    /// Draw a track `height` pixels tall (at a rows' zoom of 1), or the
    /// look's height (none). Saved with the song.
    SetHeight {
        id: TrackId,
        #[serde(default)]
        height: Option<u32>,
    },
    /// Move a track to position `to` from the top (0 is first), in a folder or none.
    MoveTrack {
        id: TrackId,
        to: u32,
        #[serde(default)]
        parent: Option<TrackId>,
    },
}

/// Why a track action was refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum TrackError {
    #[error("Track {} is locked. Unlock edits in the track menu first.",id.0)]
    EditLocked { id: TrackId },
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
    #[error("a track can't be {height} pixels tall: 1 to {MAX_HEIGHT}")]
    BadHeight { height: u32 },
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
