//! The project: everything a song's document holds that step 2 plays, and
//! the one way to change it.
//!
//! - [`ProjectState`]: the tracks and the items on them, as plain values.
//!   As JSON it's also the **neutral description** a project is opened
//!   from (`engine open song.json`, and every test fixture):
//!   `{"tracks": [...], "items": [...]}`.
//! - [`ProjectAction`]: a track action, an item action, or undo/redo, and
//!   [`ProjectState::apply`]: what each does, and when it's refused.
//! - [`Project`]: the service whoever holds the document implements.
//!
//! **An importer's seam**: whatever reads another format (REAPER's, in
//! `project-import`) builds a [`ProjectState`] from the tracks, items and
//! media paths it finds, and runs [`ProjectState::building_actions`] as one
//! step. Nothing else about the document needs to be known.
//!
//! **Not here yet** (today's document has them; each has a home):
//! tempo and markers (`tempo-map`, `marker`), routing, the fx chain and
//! automation (step 4), ext state, checkpoints and branches, autosave and
//! the journal, the old `.session` formats and their migration, the
//! drift check against the engine, presence.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{string::String, vec::Vec};

use item::{Item, ItemAction, ItemError, Items};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::{Track, TrackAction, TrackError, TrackId, Tracks};

/// The project, as values: what's shown and played.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "Description", into = "Description")]
pub struct ProjectState {
    pub tracks: Tracks,
    pub items: Items,
}

/// A project as JSON: the tracks in order, and the items.
#[derive(Serialize, Deserialize)]
struct Description {
    #[serde(default)]
    tracks: Vec<Track>,
    #[serde(default)]
    items: Vec<Item>,
}

impl From<Description> for ProjectState {
    fn from(description: Description) -> ProjectState {
        ProjectState::from_parts(description.tracks, description.items)
    }
}

impl From<ProjectState> for Description {
    fn from(project: ProjectState) -> Description {
        Description {
            tracks: project.tracks.all().to_vec(),
            items: project.items.all().to_vec(),
        }
    }
}

impl ProjectState {
    /// The project to show and play from whatever a merged document holds:
    /// each part made valid by its own rule. An item whose track is gone is
    /// kept, and plays nowhere until it's moved.
    pub fn from_parts(tracks: impl IntoIterator<Item = Track>, items: impl IntoIterator<Item = Item>) -> ProjectState {
        ProjectState {
            tracks: Tracks::from_tracks(tracks),
            items: Items::from_items(items),
        }
    }

    /// The project after `action`, or why it's refused. Undo and redo
    /// change nothing here: they're the document's (it keeps the history).
    pub fn apply(&self, action: &ProjectAction) -> Result<ProjectState, ProjectError> {
        match action {
            ProjectAction::Track(action) => {
                let tracks = self.tracks.apply(action)?;
                // A removed track takes its items with it.
                let items = Items::from_items(self.items.all().iter().filter(|item| tracks.get(item.track).is_some()).cloned());
                Ok(ProjectState { tracks, items })
            }
            ProjectAction::Item(action) => {
                let onto = match action {
                    ItemAction::AddItem { item } => Some(item.track),
                    ItemAction::MoveItem { track, .. } => Some(*track),
                    ItemAction::RemoveItem { .. }
                    | ItemAction::TrimItem { .. }
                    | ItemAction::SplitItem { .. }
                    | ItemAction::SetRate { .. }
                    | ItemAction::SetFades { .. }
                    | ItemAction::SetItemMute { .. }
                    | ItemAction::SetItemData { .. } => None,
                };
                if let Some(track) = onto.filter(|track| self.tracks.get(*track).is_none()) {
                    return Err(ProjectRefusal::NoTrackForItem { track }.into());
                }
                Ok(ProjectState {
                    tracks: self.tracks.clone(),
                    items: self.items.apply(action)?,
                })
            }
            ProjectAction::History(_) => Ok(self.clone()),
        }
    }

    /// Every action in turn, as one step: all of them, or the first refusal.
    pub fn apply_all(&self, actions: &[ProjectAction]) -> Result<ProjectState, ProjectError> {
        actions.iter().try_fold(self.clone(), |project, action| project.apply(action))
    }

    /// The actions that build this project from an empty one: every track
    /// at the top level, in order, then each into its folder, then every
    /// item. Run as one step, it's one undo.
    pub fn building_actions(&self) -> Vec<ProjectAction> {
        let tracks = self.tracks.all();
        let added = tracks.iter().map(|track| TrackAction::AddTrack {
            track: Track {
                parent: None,
                ..track.clone()
            },
        });
        let foldered = tracks
            .iter()
            .enumerate()
            .filter(|(_, track)| track.parent.is_some())
            .map(|(n, track)| TrackAction::MoveTrack {
                id: track.id,
                to: n as u32,
                parent: track.parent,
            });
        let items = self.items.all().iter().map(|item| ItemAction::AddItem { item: item.clone() });
        added
            .chain(foldered)
            .map(ProjectAction::Track)
            .chain(items.map(ProjectAction::Item))
            .collect()
    }
}

impl ProjectState {
    /// Where the song ends, in seconds: where its last item ends, muted
    /// ones too; 0 with no items. A whole-song render runs from 0 to here.
    /// The old engine's rule (`engine-listen/src/mix_measure.rs:954`,
    /// `song_end`, at `6985ad98f`).
    pub fn end(&self) -> f64 {
        self.items.all().iter().map(Item::end).fold(0.0, f64::max)
    }

    /// How many frames a whole-song render is at `rate`: [`end`](Self::end)
    /// in frames, rounded to the nearest (`mix_measure.rs:326`).
    pub fn song_frames(&self, rate: u32) -> u64 {
        // `+ 0.5` then truncating rounds a non-negative number to the
        // nearest; `f64::round` isn't in `core`.
        (self.end() * f64::from(rate) + 0.5) as u64
    }

    /// The actions that empty this project: every item, then every track,
    /// tracks inside folders before their folders. Opening a project runs
    /// these and its building actions as one step, so it's one undo.
    pub fn clearing_actions(&self) -> Vec<ProjectAction> {
        let items = self.items.all().iter().map(|item| ItemAction::RemoveItem { id: item.id }.into());
        let mut left: Vec<&Track> = self.tracks.all().iter().collect();
        let mut tracks = Vec::new();
        while !left.is_empty() {
            let (leaves, folders): (Vec<&Track>, Vec<&Track>) = left
                .iter()
                .partition(|track| !left.iter().any(|other| other.parent == Some(track.id)));
            // Folders are a tree (`Tracks` keeps them one), so each round has a leaf.
            assert!(!leaves.is_empty(), "folders form a tree");
            tracks.extend(
                leaves
                    .iter()
                    .map(|track| ProjectAction::from(TrackAction::RemoveTrack { id: track.id })),
            );
            left = folders;
        }
        items.chain(tracks).collect()
    }
}

/// Taking back and doing again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum HistoryAction {
    /// Take back your own last step, leaving everyone else's alone.
    Undo,
    /// Do again the last step you took back.
    Redo,
}

/// Everything anyone can do to the project. As JSON each is the inner
/// action as it is, `{"action": "set_mute", "id": 2, "muted": true}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum ProjectAction {
    Track(TrackAction),
    Item(ItemAction),
    History(HistoryAction),
}

impl From<TrackAction> for ProjectAction {
    fn from(action: TrackAction) -> ProjectAction {
        ProjectAction::Track(action)
    }
}

impl From<ItemAction> for ProjectAction {
    fn from(action: ItemAction) -> ProjectAction {
        ProjectAction::Item(action)
    }
}

/// How an action relates to undo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Undo {
    /// Changes the document: one undo step, with this name.
    Step(&'static str),
    /// Moves through the history itself.
    History,
}

impl ProjectAction {
    /// How this action relates to undo, and what its step is called.
    pub fn undo(&self) -> Undo {
        use {ItemAction as I, TrackAction as T};
        Undo::Step(match self {
            ProjectAction::History(_) => return Undo::History,
            ProjectAction::Track(T::AddTrack { .. }) => "Add track",
            ProjectAction::Track(T::RemoveTrack { .. }) => "Remove track",
            ProjectAction::Track(T::RenameTrack { .. }) => "Rename track",
            ProjectAction::Track(T::MoveTrack { .. }) => "Move track",
            ProjectAction::Track(T::SetVolume { .. }) => "Track volume",
            ProjectAction::Track(T::SetPan { .. }) => "Track pan",
            ProjectAction::Track(T::SetMute { .. }) => "Mute track",
            ProjectAction::Track(T::SetSolo { .. }) => "Solo track",
            ProjectAction::Item(I::AddItem { .. }) => "Add item",
            ProjectAction::Item(I::RemoveItem { .. }) => "Remove item",
            ProjectAction::Item(I::MoveItem { .. }) => "Move item",
            ProjectAction::Item(I::TrimItem { .. }) => "Trim item",
            ProjectAction::Item(I::SplitItem { .. }) => "Split item",
            ProjectAction::Item(I::SetRate { .. }) => "Item rate",
            ProjectAction::Item(I::SetFades { .. }) => "Item fades",
            ProjectAction::Item(I::SetItemMute { .. }) => "Mute item",
            ProjectAction::Item(I::SetItemData { .. }) => "Edit item",
        })
    }
}

/// Why a project action was refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ProjectError {
    #[error(transparent)]
    Track(#[from] TrackError),
    #[error(transparent)]
    Item(#[from] ItemError),
    #[error(transparent)]
    Project(#[from] ProjectRefusal),
}

/// A refusal that's the project's own, not a track's or an item's.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum ProjectRefusal {
    #[error("there's no track {} to put an item on", track.0)]
    NoTrackForItem { track: TrackId },
    #[error("there's nothing of yours to undo")]
    NothingToUndo,
    #[error("there's nothing to redo")]
    NothingToRedo,
    #[error("the project file couldn't be read: {why}")]
    Unreadable { why: String },
}

/// The project, as everything outside the document sees it: the engine's
/// front ends, an importer, a test. Whoever holds the document implements
/// it (`project-document`); a test hands over the generated `FakeProject`.
#[architect::service(fake)]
pub trait Project {
    /// Run an action: one step. `Err` is why it was refused, and nothing changed.
    #[traced(name = "action", record(action))]
    fn execute(&self, action: ProjectAction) -> Result<(), ProjectError>;

    /// Run several actions as one step: all of them or none, one undo.
    fn execute_all(&self, actions: Vec<ProjectAction>) -> Result<(), ProjectError>;

    /// The project as it is now.
    #[traced(skip)]
    fn state(&self) -> ProjectState;
}

/// The JSON Schema of [`ProjectAction`]: every track, item and history action.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(ProjectAction)
}

#[cfg(test)]
mod tests;
