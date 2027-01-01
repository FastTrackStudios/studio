//! What the grid shows, and what each press on it asks for.

use clip_grid::{Clip, ClipGridAction, ClipLaunchAction, ClipsNow, Coming, Follow, Plays, Quantize, Scene, SceneId};
use item::{Item, ItemId};
use project::ProjectState;
use track::TrackId;

/// The colour of a clip whose item and track have none.
const PLAIN: u32 = 0x4a_74_a8;

/// What a press asks for: the song changed, all of it one step, or
/// something launched.
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    Edit(Vec<ClipGridAction>),
    Launch(ClipLaunchAction),
}

/// What's chosen, for the row of its settings under the grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chosen {
    Slot(TrackId, SceneId),
    Scene(SceneId),
}

/// How a slot is now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Doing {
    Still,
    /// How far through it is, in hundredths: a finer count draws nothing
    /// more.
    Playing {
        percent: u8,
    },
    /// It plays when the beat comes.
    Queued,
    Recording,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Filled {
    pub name: String,
    /// `#rrggbb`.
    pub colour: String,
    pub clip: Clip,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Slot {
    pub track: TrackId,
    pub scene: SceneId,
    pub filled: Option<Filled>,
    pub doing: Doing,
    /// An empty one that can be recorded into.
    pub records: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    pub track: TrackId,
    pub name: String,
    /// It plays a clip, or is silent since one was stopped.
    pub is_out: bool,
    /// Its clip stops, or it goes back to the arrangement, on the beat.
    pub leaves: bool,
    /// A clip of it plays or is about to.
    pub stops: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub scene: Scene,
    /// One for each column.
    pub slots: Vec<Slot>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shown {
    pub columns: Vec<Column>,
    pub rows: Vec<Row>,
    pub quantize: Quantize,
}

impl Shown {
    #[must_use]
    pub fn is_out(&self) -> bool {
        self.columns.iter().any(|column| column.is_out || column.stops)
    }

    #[must_use]
    pub fn slot(&self, track: TrackId, scene: SceneId) -> Option<&Slot> {
        let row = self.rows.iter().find(|row| row.scene.id == scene)?;
        row.slots.iter().find(|slot| slot.track == track)
    }

    #[must_use]
    pub fn scene(&self, scene: SceneId) -> Option<&Scene> {
        self.rows.iter().map(|row| &row.scene).find(|one| one.id == scene)
    }
}

/// The song's grid with what plays now. A column for each track that has
/// something to launch: items, or an input armed.
#[must_use]
pub fn shown(project: &ProjectState, now: &ClipsNow) -> Shown {
    let grid = &project.clip_grid;
    let tracks: Vec<(TrackId, &str, bool)> = project
        .tracks
        .all()
        .iter()
        .map(|track| (track.id, track.name.as_str(), project.mixer.strip(track.id).records()))
        .filter(|(track, _, records)| *records || project.items.on(*track).next().is_some())
        .collect();
    let columns = tracks.iter().map(|(track, name, _)| column(*track, name, now)).collect();
    let rows = grid.scenes().iter().map(|scene| Row {
        scene: scene.clone(),
        slots: tracks
            .iter()
            .map(|(track, _, records)| {
                let filled = grid.clip(*track, scene.id).and_then(|clip| filled(project, clip));
                Slot {
                    records: *records && filled.is_none(),
                    filled,
                    doing: doing(now, *track, scene.id),
                    track: *track,
                    scene: scene.id,
                }
            })
            .collect(),
    });
    Shown {
        columns,
        rows: rows.collect(),
        quantize: grid.quantize(),
    }
}

fn column(track: TrackId, name: &str, now: &ClipsNow) -> Column {
    let playing = now.track(track);
    let plays = playing.map(|now| now.now).unwrap_or_default();
    // What it does by itself isn't on its way until it's there.
    let asked: Option<Coming> = playing.and_then(|now| now.next).filter(|next| !next.by_itself);
    let is_clip = |plays| matches!(plays, Plays::Clip { .. });
    Column {
        track,
        name: name.to_owned(),
        is_out: plays != Plays::Arrangement,
        leaves: asked.is_some_and(|next| !is_clip(next.to)),
        stops: is_clip(plays) || asked.is_some_and(|next| is_clip(next.to)),
    }
}

fn filled(project: &ProjectState, clip: &Clip) -> Option<Filled> {
    let item = project.items.get(clip.item)?;
    let colour = item.color.or(project.mixer.look(clip.track).color).unwrap_or(PLAIN);
    Some(Filled {
        name: said(item),
        colour: format!("#{colour:06x}"),
        clip: *clip,
    })
}

/// An item in words: its name, or the kind it is.
fn said(item: &Item) -> String {
    if item.name.is_empty() {
        item.kind.clone()
    } else {
        item.name.clone()
    }
}

fn doing(now: &ClipsNow, track: TrackId, scene: SceneId) -> Doing {
    if now.recording == Some((track, scene)) {
        return Doing::Recording;
    }
    let Some(now) = now.track(track) else { return Doing::Still };
    let this = Plays::Clip { scene };
    if now.next.is_some_and(|next| next.to == this && !next.by_itself) {
        Doing::Queued
    } else if now.now == this {
        Doing::Playing {
            percent: (now.through * 100.0) as u8,
        }
    } else {
        Doing::Still
    }
}

/// The slot's own button: its clip launched, an armed one recorded into,
/// and an empty one the track's stop.
#[must_use]
pub fn pressed(slot: &Slot) -> Ask {
    let (track, scene) = (slot.track, slot.scene);
    Ask::Launch(match slot.filled {
        Some(_) => ClipLaunchAction::LaunchClip { track, scene },
        None if slot.records => ClipLaunchAction::RecordClip { track, scene },
        None => ClipLaunchAction::StopTrack { track },
    })
}

/// A scene no one has: past the last.
fn new_scene(project: &ProjectState) -> SceneId {
    let last = project.clip_grid.scenes().iter().map(|scene| scene.id.0).max();
    SceneId(last.map_or(1, |last| last + 1))
}

/// An empty scene at the bottom.
#[must_use]
pub fn add_scene(project: &ProjectState) -> Ask {
    Ask::Edit(vec![ClipGridAction::AddScene {
        id: new_scene(project),
        name: String::new(),
        at: None,
    }])
}

/// A scene of what the song plays at `at`, in seconds: each track's item
/// there. None when nothing plays.
#[must_use]
pub fn scene_from(project: &ProjectState, at: f64) -> Option<Ask> {
    let id = new_scene(project);
    let here = |item: &&Item| {
        let until = project.heard_until(item);
        !item.muted && item.position <= at && until.is_some_and(|until| at < until)
    };
    let heard = project.tracks.all().iter().filter_map(|track| {
        // Of two over each other, the later is on top.
        let items = project.items.on(track.id).filter(here);
        items.max_by(|a, b| a.position.total_cmp(&b.position))
    });
    let clips: Vec<ClipGridAction> = heard
        .map(|item| ClipGridAction::SetClip {
            clip: Clip::new(item.track, id, item.id),
        })
        .collect();
    if clips.is_empty() {
        return None;
    }
    let name = section_at(project, at).unwrap_or_default();
    let mut actions = vec![ClipGridAction::AddScene { id, name, at: None }];
    actions.extend(clips);
    Some(Ask::Edit(actions))
}

/// The region `at` is in, by name: the innermost.
fn section_at(project: &ProjectState, at: f64) -> Option<String> {
    let regions = project.marks.regions_at(at);
    let innermost = regions.min_by(|a, b| a.length().total_cmp(&b.length()))?;
    Some(innermost.name.clone())
}

/// The slot filled with the item picked on its track, the first of `picked`.
#[must_use]
pub fn fill(project: &ProjectState, slot: &Slot, picked: &[ItemId]) -> Option<Ask> {
    let on_it = |item: &&ItemId| project.items.get(**item).is_some_and(|item| item.track == slot.track);
    let item = *picked.iter().find(on_it)?;
    Some(Ask::Edit(vec![ClipGridAction::SetClip {
        clip: Clip::new(slot.track, slot.scene, item),
    }]))
}

#[must_use]
pub fn empty(slot: &Slot) -> Ask {
    Ask::Edit(vec![ClipGridAction::RemoveClip {
        track: slot.track,
        scene: slot.scene,
    }])
}

/// What a clip does by itself.
#[must_use]
pub fn follow(slot: &Slot, follow: Option<Follow>) -> Ask {
    Ask::Edit(vec![ClipGridAction::SetClipFollow {
        track: slot.track,
        scene: slot.scene,
        follow,
    }])
}

/// After how many bars a clip can go on, as it's offered: none is once
/// through.
pub const AFTER: [Option<u32>; 7] = [None, Some(1), Some(2), Some(4), Some(8), Some(16), Some(32)];

#[must_use]
pub fn after_words(bars: Option<u32>) -> String {
    match bars {
        None => "Once through".into(),
        Some(1) => "1 bar".into(),
        Some(bars) => format!("{bars} bars"),
    }
}

/// The scene moved one row up or down; none at the end it's at.
#[must_use]
pub fn moved(shown: &Shown, scene: SceneId, down: bool) -> Option<Ask> {
    let row = shown.rows.iter().position(|row| row.scene.id == scene)?;
    let to = if down { row + 1 } else { row.checked_sub(1)? };
    (to < shown.rows.len()).then(|| Ask::Edit(vec![ClipGridAction::MoveScene { id: scene, to }]))
}

/// The scene's name, or its row when it has none.
#[must_use]
pub fn scene_words(row: usize, scene: &Scene) -> String {
    if scene.name.is_empty() {
        format!("Scene {}", row + 1)
    } else {
        scene.name.clone()
    }
}
