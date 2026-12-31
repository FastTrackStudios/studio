//! The song's clips in a grid: a row for each scene, a column for each
//! track, and in a slot one of that track's items, to be launched on the
//! beat whatever the arrangement plays there.
//!
//! - **A clip is an item of the song** ([`Clip::item`]), wherever it lies on
//!   its track: edited, comped, saved and packed as every other. The grid
//!   only says which items can be launched from it. One that should be heard
//!   from the grid alone is muted where it lies: its clip plays all the same.
//! - **The grid is the song's** ([`ClipGrid`]): saved, undone and shared.
//!   What plays from it now ([`ClipsNow`]) is the engine's, and never saved.
//! - **A launch waits for the beat** ([`Quantize`]), and goes round until
//!   something else is launched, it's stopped, or it goes on by itself
//!   ([`Follow`]).
//! - **A launched track leaves the arrangement**: its items there are silent
//!   until it goes back ([`ClipLaunchAction::BackToArrangement`]).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod launch;

use alloc::{collections::BTreeMap, string::String, vec::Vec};

use item::ItemId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

pub use launch::{ClipLaunchAction, ClipLaunchError, ClipsNow, Coming, Plays, TrackNow};

/// The longest a clip plays before it goes on by itself, in bars.
pub const MOST_BARS: u32 = 1_024;

/// A scene. Chosen by whoever adds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct SceneId(pub u64);

/// A row of the grid.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Scene {
    pub id: SceneId,
    #[serde(default)]
    pub name: String,
}

/// Which beat a launch waits for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Quantize {
    /// None: at once.
    Off,
    Quarter,
    Half,
    #[default]
    Bar,
    TwoBars,
    FourBars,
    EightBars,
}

impl Quantize {
    pub const ALL: [Quantize; 7] = [
        Quantize::Off,
        Quantize::Quarter,
        Quantize::Half,
        Quantize::Bar,
        Quantize::TwoBars,
        Quantize::FourBars,
        Quantize::EightBars,
    ];

    #[must_use]
    pub const fn words(self) -> &'static str {
        match self {
            Quantize::Off => "At once",
            Quantize::Quarter => "1/4",
            Quantize::Half => "1/2",
            Quantize::Bar => "1 bar",
            Quantize::TwoBars => "2 bars",
            Quantize::FourBars => "4 bars",
            Quantize::EightBars => "8 bars",
        }
    }
}

/// Where a clip goes on to by itself. The clips above and below it are its
/// neighbours: those of its track with no empty slot between.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FollowTo {
    Stop,
    /// The same, from its start.
    Again,
    /// The next down; after the last, the first.
    Next,
    Previous,
    First,
    Last,
    /// Any but this one.
    Other,
    /// The track goes back to the arrangement.
    Arrangement,
}

impl FollowTo {
    pub const ALL: [FollowTo; 8] = [
        FollowTo::Stop,
        FollowTo::Again,
        FollowTo::Next,
        FollowTo::Previous,
        FollowTo::First,
        FollowTo::Last,
        FollowTo::Other,
        FollowTo::Arrangement,
    ];

    #[must_use]
    pub const fn words(self) -> &'static str {
        match self {
            FollowTo::Stop => "Stop",
            FollowTo::Again => "Again",
            FollowTo::Next => "Next",
            FollowTo::Previous => "Previous",
            FollowTo::First => "First",
            FollowTo::Last => "Last",
            FollowTo::Other => "Any other",
            FollowTo::Arrangement => "Arrangement",
        }
    }
}

/// What a clip does by itself once it has played a while.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Follow {
    /// After how many bars, 1 to [`MOST_BARS`]; none is once through.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_bars: Option<u32>,
    pub to: FollowTo,
}

/// One slot filled.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Clip {
    pub track: TrackId,
    pub scene: SceneId,
    /// The item it plays: one on `track`.
    pub item: ItemId,
    /// Where in the item it starts, in quarter notes from the item's start.
    #[serde(default)]
    pub start: f64,
    /// How long it is before it goes round, in quarter notes; none is to
    /// the item's end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow: Option<Follow>,
}

impl Clip {
    /// The whole of `item`, round and round.
    #[must_use]
    pub const fn new(track: TrackId, scene: SceneId, item: ItemId) -> Clip {
        Clip {
            track,
            scene,
            item,
            start: 0.0,
            length: None,
            follow: None,
        }
    }

    fn slot(&self) -> Slot {
        (self.track, self.scene)
    }

    fn checked(&self) -> Result<(), ClipGridError> {
        let starts = self.start.is_finite() && self.start >= 0.0;
        // A 64th note: shorter is a tone, not a clip.
        let lasts = self.length.is_none_or(|length| length.is_finite() && length >= 1.0 / 16.0);
        if !starts || !lasts {
            return Err(ClipGridError::NotALength);
        }
        followable(self.follow)
    }
}

fn followable(follow: Option<Follow>) -> Result<(), ClipGridError> {
    let bars = follow.and_then(|follow| follow.after_bars);
    match bars {
        Some(bars) if !(1..=MOST_BARS).contains(&bars) => Err(ClipGridError::NotABarCount { most: MOST_BARS }),
        _ => Ok(()),
    }
}

/// One part of the grid as it's kept: each in a record of its own, so two
/// people filling different slots keep both.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum Entry {
    Scene {
        /// Which row, from the top.
        row: u32,
        #[serde(flatten)]
        scene: Scene,
    },
    Clip(Clip),
    Quantize {
        to: Quantize,
    },
}

impl Entry {
    /// What tells it from every other.
    #[must_use]
    pub fn key(&self) -> String {
        match self {
            Entry::Scene { scene, .. } => alloc::format!("scene:{}", scene.id.0),
            Entry::Clip(clip) => alloc::format!("clip:{}:{}", clip.track.0, clip.scene.0),
            Entry::Quantize { .. } => String::from("quantize"),
        }
    }
}

type Slot = (TrackId, SceneId);

/// The grid: its scenes from the top, and the slots filled.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "Vec<Entry>", into = "Vec<Entry>")]
pub struct ClipGrid {
    scenes: Vec<Scene>,
    clips: BTreeMap<Slot, Clip>,
    quantize: Quantize,
}

impl From<Vec<Entry>> for ClipGrid {
    /// A clip in no scene, a scene twice, and what nothing could have set
    /// are left out.
    fn from(entries: Vec<Entry>) -> ClipGrid {
        let mut grid = ClipGrid::default();
        let mut rows: Vec<(u32, Scene)> = Vec::new();
        let mut clips = Vec::new();
        for entry in entries {
            match entry {
                Entry::Scene { row, scene } => rows.push((row, scene)),
                Entry::Clip(clip) => clips.push(clip),
                Entry::Quantize { to } => grid.quantize = to,
            }
        }
        // Two people can each have added one at the same row.
        rows.sort_by_key(|(row, scene)| (*row, scene.id));
        for (_, scene) in rows {
            if grid.scene(scene.id).is_none() {
                grid.scenes.push(scene);
            }
        }
        for clip in clips {
            if grid.scene(clip.scene).is_some() && clip.checked().is_ok() {
                grid.clips.insert(clip.slot(), clip);
            }
        }
        grid
    }
}

impl From<ClipGrid> for Vec<Entry> {
    fn from(grid: ClipGrid) -> Vec<Entry> {
        grid.entries().collect()
    }
}

/// Everything anyone can do to the grid. As JSON `{"action": "set_clip",
/// "track": 3, "scene": 1, "item": 12}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ClipGridAction {
    /// A new scene, above the row `at` (0 is the top); at the bottom when
    /// there's none.
    AddScene {
        id: SceneId,
        #[serde(default)]
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<usize>,
    },
    RenameScene {
        id: SceneId,
        name: String,
    },
    /// Move a scene to the row `to`, 0 being the top.
    MoveScene {
        id: SceneId,
        to: usize,
    },
    /// Take a scene away, and its clips with it. The items stay.
    RemoveScene {
        id: SceneId,
    },
    /// Fill a slot with one of its track's items: the whole of it, or
    /// `length` quarter notes from `start`. It replaces what was there.
    SetClip {
        #[serde(flatten)]
        clip: Clip,
    },
    /// Empty a slot. The item stays.
    RemoveClip {
        track: TrackId,
        scene: SceneId,
    },
    /// What a clip does by itself after a while; none goes round for ever.
    SetFollow {
        track: TrackId,
        scene: SceneId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        follow: Option<Follow>,
    },
    /// Which beat launches wait for.
    SetQuantize {
        quantize: Quantize,
    },
}

/// Why it was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum ClipGridError {
    #[error("there's no scene {}", id.0)]
    NoSuchScene { id: SceneId },
    #[error("there's a scene {} already", id.0)]
    SceneExists { id: SceneId },
    #[error("that slot is empty")]
    EmptySlot { track: TrackId, scene: SceneId },
    #[error("item {} isn't on track {}", item.0, track.0)]
    NotOnTrack { item: ItemId, track: TrackId },
    #[error("a clip starts at or after its item's start, and lasts a 64th note or more")]
    NotALength,
    #[error("a clip goes on after 1 to {most} bars")]
    NotABarCount { most: u32 },
}

impl ClipGrid {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == ClipGrid::default()
    }

    /// From the top.
    #[must_use]
    pub fn scenes(&self) -> &[Scene] {
        &self.scenes
    }

    #[must_use]
    pub fn scene(&self, id: SceneId) -> Option<&Scene> {
        self.scenes.iter().find(|scene| scene.id == id)
    }

    fn row(&self, id: SceneId) -> Result<usize, ClipGridError> {
        let row = self.scenes.iter().position(|scene| scene.id == id);
        row.ok_or(ClipGridError::NoSuchScene { id })
    }

    pub fn clips(&self) -> impl Iterator<Item = &Clip> {
        self.clips.values()
    }

    #[must_use]
    pub fn clip(&self, track: TrackId, scene: SceneId) -> Option<&Clip> {
        self.clips.get(&(track, scene))
    }

    #[must_use]
    pub const fn quantize(&self) -> Quantize {
        self.quantize
    }

    /// The scenes of `scene`'s neighbours on `track`, it among them, from
    /// the top: those with no empty slot between.
    #[must_use]
    pub fn neighbours(&self, track: TrackId, scene: SceneId) -> Vec<SceneId> {
        let filled = |scene: &Scene| self.clips.contains_key(&(track, scene.id));
        let runs = self.scenes.split(|scene| !filled(scene));
        let mut own = runs.filter(|run| run.iter().any(|one| one.id == scene));
        own.next().unwrap_or_default().iter().map(|scene| scene.id).collect()
    }

    pub fn entries(&self) -> impl Iterator<Item = Entry> {
        let scenes = (0..).zip(&self.scenes).map(|(row, scene)| Entry::Scene {
            row,
            scene: scene.clone(),
        });
        let clips = self.clips.values().copied().map(Entry::Clip);
        let quantize = (self.quantize != Quantize::default()).then_some(Entry::Quantize { to: self.quantize });
        scenes.chain(clips).chain(quantize)
    }

    /// With each clip where its item is now (`on`: the track it's on): in
    /// its new track's slot of the scene when that is free, else gone, as
    /// it is with its item.
    #[must_use]
    pub fn following(self, on: impl Fn(ItemId) -> Option<TrackId>) -> ClipGrid {
        if self.clips.values().all(|clip| on(clip.item) == Some(clip.track)) {
            return self;
        }
        let (stay, go): (Vec<Clip>, Vec<Clip>) = self.clips.values().copied().partition(|clip| on(clip.item) == Some(clip.track));
        let mut clips: BTreeMap<Slot, Clip> = stay.into_iter().map(|clip| (clip.slot(), clip)).collect();
        for clip in go {
            if let Some(track) = on(clip.item) {
                let moved = Clip { track, ..clip };
                clips.entry(moved.slot()).or_insert(moved);
            }
        }
        ClipGrid { clips, ..self }
    }

    /// `on` says which track an item is on.
    ///
    /// # Errors
    /// A scene or a clip that isn't there, or can't be so.
    pub fn apply(&self, action: &ClipGridAction, on: impl Fn(ItemId) -> Option<TrackId>) -> Result<ClipGrid, ClipGridError> {
        let mut next = self.clone();
        match action {
            ClipGridAction::AddScene { id, name, at } => {
                if self.scene(*id).is_some() {
                    return Err(ClipGridError::SceneExists { id: *id });
                }
                let at = at.unwrap_or(self.scenes.len()).min(self.scenes.len());
                next.scenes.insert(
                    at,
                    Scene {
                        id: *id,
                        name: name.clone(),
                    },
                );
            }
            ClipGridAction::RenameScene { id, name } => next.scenes[self.row(*id)?].name.clone_from(name),
            ClipGridAction::MoveScene { id, to } => {
                let scene = next.scenes.remove(self.row(*id)?);
                next.scenes.insert((*to).min(next.scenes.len()), scene);
            }
            ClipGridAction::RemoveScene { id } => {
                next.scenes.remove(self.row(*id)?);
                next.clips.retain(|(_, scene), _| scene != id);
            }
            ClipGridAction::SetClip { clip } => {
                self.row(clip.scene)?;
                clip.checked()?;
                if on(clip.item) != Some(clip.track) {
                    return Err(ClipGridError::NotOnTrack {
                        item: clip.item,
                        track: clip.track,
                    });
                }
                next.clips.insert(clip.slot(), *clip);
            }
            ClipGridAction::RemoveClip { track, scene } => {
                next.clips.remove(&(*track, *scene)).ok_or(ClipGridError::EmptySlot {
                    track: *track,
                    scene: *scene,
                })?;
            }
            ClipGridAction::SetFollow { track, scene, follow } => {
                followable(*follow)?;
                let clip = next.clips.get_mut(&(*track, *scene)).ok_or(ClipGridError::EmptySlot {
                    track: *track,
                    scene: *scene,
                })?;
                clip.follow = *follow;
            }
            ClipGridAction::SetQuantize { quantize } => next.quantize = *quantize,
        }
        Ok(next)
    }

    /// What makes this `to`, whose items are there by then.
    #[must_use]
    pub fn actions_to(&self, to: &ClipGrid) -> Vec<ClipGridAction> {
        let mut actions = Vec::new();
        let mut rows: Vec<&Scene> = Vec::new();
        for scene in &self.scenes {
            if to.scene(scene.id).is_some() {
                rows.push(scene);
            } else {
                actions.push(ClipGridAction::RemoveScene { id: scene.id });
            }
        }
        for (at, scene) in to.scenes.iter().enumerate() {
            match rows.iter().position(|one| one.id == scene.id) {
                None => actions.push(ClipGridAction::AddScene {
                    id: scene.id,
                    name: scene.name.clone(),
                    at: Some(at),
                }),
                Some(was) => {
                    let there = rows.remove(was);
                    if was != at {
                        actions.push(ClipGridAction::MoveScene { id: scene.id, to: at });
                    }
                    if there.name != scene.name {
                        actions.push(ClipGridAction::RenameScene {
                            id: scene.id,
                            name: scene.name.clone(),
                        });
                    }
                }
            }
            rows.insert(at, scene);
        }
        let gone = self.clips.values().filter(|clip| {
            // One in a scene that goes, goes with it.
            to.scene(clip.scene).is_some() && !to.clips.contains_key(&clip.slot())
        });
        actions.extend(gone.map(|clip| ClipGridAction::RemoveClip {
            track: clip.track,
            scene: clip.scene,
        }));
        let set = to.clips.values().filter(|clip| self.clips.get(&clip.slot()) != Some(*clip));
        actions.extend(set.map(|clip| ClipGridAction::SetClip { clip: *clip }));
        if self.quantize != to.quantize {
            actions.push(ClipGridAction::SetQuantize { quantize: to.quantize });
        }
        actions
    }
}

#[cfg(test)]
mod tests;
