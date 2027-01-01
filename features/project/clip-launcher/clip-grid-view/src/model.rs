//! What the grid shows, and what each press on it asks for.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use clip_grid::{Clip, ClipGridAction, ClipLaunchAction, ClipsNow, Follow, Plays, Quantize, Scene, SceneId};
use item::{Item, ItemId};
use project::ProjectState;
use track::{Track, TrackId};

/// The colour of a clip when neither its track nor a folder round it has one:
/// the arrangement's plain grey.
const PLAIN: u32 = 0x0064_748b;

/// What a press asks for: the song changed, all of it one step, or clips
/// launched together (a shut folder's are several).
#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    Edit(Vec<ClipGridAction>),
    Launch(Vec<ClipLaunchAction>),
    /// A folder shut or opened, in the arrangement too.
    Fold(TrackId, bool),
}

/// What's chosen, for the row of its settings under the grid. A slot by its
/// column's track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Chosen {
    Slot(TrackId, SceneId),
    Scene(SceneId),
}

/// How a slot is now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Doing {
    Still,
    /// How far through it is, in hundredths: a finer count draws nothing
    /// more.
    Playing {
        percent: u8,
    },
    /// It plays when the beat comes: `lit` every other one until then.
    Queued {
        lit: bool,
    },
    Recording,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Filled {
    pub name: String,
    pub colour: u32,
    /// The clip; a shut folder's several.
    pub clips: Vec<Clip>,
    /// Its waveform or its notes, as an SVG path in [`crate::picture`]'s box.
    pub picture: Option<Rc<str>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Slot {
    /// Its column's.
    pub track: TrackId,
    pub scene: SceneId,
    pub filled: Option<Rc<Filled>>,
    pub doing: Doing,
    /// The armed track an empty one records.
    pub records: Option<TrackId>,
    /// The tracks it's for: one, or those in a shut folder.
    pub tracks: Rc<[TrackId]>,
}

/// What the button over a column does now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Over {
    /// Its tracks play the arrangement.
    Nothing,
    /// A clip plays, or only waits to.
    Stop { plays: bool },
    /// Silent since its clip was stopped, or on its way out: only back.
    Back,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    pub track: TrackId,
    pub name: String,
    pub colour: u32,
    /// The tracks it launches: its own, and in a shut folder all there are.
    /// None in an open folder, whose tracks have columns of their own.
    pub tracks: Rc<[TrackId]>,
    /// A folder, and whether it's shut.
    pub shut: Option<bool>,
    /// Click, count, guide or a reference: last, and only when asked for.
    pub is_guide: bool,
    pub over: Over,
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

/// What the arrangement shows, and the grid shows the same way.
pub struct Arranged<'a> {
    /// The folders shut in it.
    pub folded: &'a [TrackId],
    /// The tracks left out of it.
    pub hidden: &'a [TrackId],
    /// An item's waveform or notes, drawn from what it's drawn from there.
    pub picture: &'a dyn Fn(&Item) -> Option<Rc<str>>,
}

impl Arranged<'_> {
    /// Every folder open, nothing hidden and nothing drawn.
    #[must_use]
    pub fn plain() -> Arranged<'static> {
        Arranged {
            folded: &[],
            hidden: &[],
            picture: &|_| None,
        }
    }
}

impl Shown {
    #[must_use]
    pub fn is_out(&self) -> bool {
        self.columns.iter().any(|column| column.over != Over::Nothing)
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

    /// The same with what plays `now`.
    #[must_use]
    pub fn playing(&self, now: &ClipsNow) -> Shown {
        let mut shown = self.clone();
        for column in &mut shown.columns {
            column.over = over(now, &column.tracks);
        }
        for slot in shown.rows.iter_mut().flat_map(|row| &mut row.slots) {
            slot.doing = doing(now, slot, self.quantize);
        }
        shown
    }
}

/// The song's grid, nothing playing. Its columns are the arrangement's
/// tracks that have something to launch (items, or an input armed) in the
/// arrangement's order: a shut folder is one, an open one stands before its
/// tracks. Guides are last.
#[must_use]
pub fn laid(project: &ProjectState, arranged: &Arranged<'_>) -> Shown {
    let tracks = project.tracks.all();
    let parents: HashMap<TrackId, Option<TrackId>> = tracks.iter().map(|track| (track.id, track.parent)).collect();
    // A track's folders, the nearest first. A song never has a ring of them,
    // but one is no reason to hang.
    let folders = |track: TrackId| {
        let up = |at: &TrackId| parents.get(at).copied().flatten();
        std::iter::successors(up(&track), up).take(tracks.len())
    };
    let launches = |track: &&Track| {
        !arranged.hidden.contains(&track.id) && (project.mixer.strip(track.id).records() || project.items.on(track.id).next().is_some())
    };
    let mut inside: HashMap<TrackId, Vec<TrackId>> = HashMap::new();
    let mut has_some: HashSet<TrackId> = HashSet::new();
    for track in tracks.iter().filter(launches) {
        // Its column is the outermost shut folder round it, or its own.
        let column = folders(track.id).filter(|folder| arranged.folded.contains(folder)).last();
        inside.entry(column.unwrap_or(track.id)).or_default().push(track.id);
        has_some.extend(folders(track.id));
    }
    let is_inside_shut = |track: TrackId| folders(track).any(|folder| arranged.folded.contains(&folder));
    let name = |track: TrackId| project.tracks.get(track).map_or("", |track| track.name.as_str());
    let colour = |track: TrackId| {
        let own = |track| project.mixer.look(track).color;
        own(track).or_else(|| folders(track).find_map(own)).unwrap_or(PLAIN)
    };
    let mut columns: Vec<Column> = tracks
        .iter()
        .filter(|track| !arranged.hidden.contains(&track.id) && !is_inside_shut(track.id))
        .filter(|track| inside.contains_key(&track.id) || has_some.contains(&track.id))
        .map(|track| Column {
            track: track.id,
            name: track.name.clone(),
            colour: colour(track.id),
            tracks: inside.get(&track.id).map(Vec::as_slice).unwrap_or_default().into(),
            shut: has_some.contains(&track.id).then(|| arranged.folded.contains(&track.id)),
            is_guide: is_guide(&track.name) || folders(track.id).any(|folder| is_guide(name(folder))),
            over: Over::Nothing,
        })
        .collect();
    columns.sort_by_key(|column| column.is_guide);

    let grid = &project.clip_grid;
    let rows = grid.scenes().iter().map(|scene| {
        let slot = |column: &Column| {
            let clips = column.tracks.iter().filter_map(|track| grid.clip(*track, scene.id));
            let filled = filled(project, arranged, column, clips.copied().collect());
            let armed = |track: &&TrackId| project.mixer.strip(**track).records();
            Slot {
                track: column.track,
                scene: scene.id,
                records: column.tracks.iter().find(armed).copied().filter(|_| filled.is_none()),
                filled: filled.map(Rc::new),
                doing: Doing::Still,
                tracks: column.tracks.clone(),
            }
        };
        Row {
            scene: scene.clone(),
            slots: columns.iter().map(slot).collect(),
        }
    });
    Shown {
        rows: rows.collect(),
        quantize: grid.quantize(),
        columns,
    }
}

/// Whether a track of this name keeps the players together rather than being
/// heard in the song: the click, the count, the guide, a reference.
fn is_guide(name: &str) -> bool {
    const GUIDES: [&str; 7] = ["click", "count", "guide", "guides", "metronome", "reference", "references"];
    name.split(|c: char| !c.is_alphanumeric())
        .any(|word| GUIDES.iter().any(|guide| word.eq_ignore_ascii_case(guide)))
}

/// What fills a slot of `column`: its clip, or a shut folder's as one.
fn filled(project: &ProjectState, arranged: &Arranged<'_>, column: &Column, clips: Vec<Clip>) -> Option<Filled> {
    let items: Vec<&Item> = clips.iter().filter_map(|clip| project.items.get(clip.item)).collect();
    let [first, others @ ..] = items.as_slice() else { return None };
    let pictures: Vec<Rc<str>> = items.iter().filter_map(|item| (arranged.picture)(item)).collect();
    let is_one = others.is_empty();
    Some(Filled {
        name: if is_one { said(project, first) } else { column.name.clone() },
        // Its column's, whatever the item's own: a column is one instrument.
        colour: column.colour,
        picture: match pictures.as_slice() {
            [] => None,
            [one] => Some(one.clone()),
            several => Some(several.concat().into()),
        },
        clips,
    })
}

/// An item in words: its name, or its track's when it has none of its own.
/// A name that's only its kind says nothing.
fn said(project: &ProjectState, item: &Item) -> String {
    let name = item.name.trim();
    if name.is_empty() || name.eq_ignore_ascii_case(&item.kind) {
        project.tracks.get(item.track).map_or_else(String::new, |track| track.name.clone())
    } else {
        name.to_owned()
    }
}

/// What someone asked of a track, and hasn't come yet. What a clip does by
/// itself isn't on its way until it's there.
fn asked(now: &ClipsNow, track: TrackId) -> Option<clip_grid::Coming> {
    now.track(track)?.next.filter(|next| !next.by_itself)
}

const fn is_clip(plays: Plays) -> bool {
    matches!(plays, Plays::Clip { .. })
}

fn over(now: &ClipsNow, tracks: &[TrackId]) -> Over {
    let plays = |track: &TrackId| now.track(*track).is_some_and(|now| is_clip(now.now));
    let stops = |track: &TrackId| match asked(now, *track) {
        Some(next) => is_clip(next.to),
        None => plays(track),
    };
    let is_out = |track: &TrackId| now.track(*track).is_some_and(|now| now.now != Plays::Arrangement);
    if tracks.iter().any(stops) {
        Over::Stop {
            plays: tracks.iter().any(plays),
        }
    } else if tracks.iter().any(is_out) {
        Over::Back
    } else {
        Over::Nothing
    }
}

/// How often a waiting clip turns from lit to not, in quarter notes: a beat,
/// or twice within a wait shorter than two.
const fn blink(quantize: Quantize) -> f64 {
    match quantize {
        Quantize::Off | Quantize::Quarter => 0.5,
        Quantize::Half | Quantize::Bar | Quantize::TwoBars | Quantize::FourBars | Quantize::EightBars => 1.0,
    }
}

fn doing(now: &ClipsNow, slot: &Slot, quantize: Quantize) -> Doing {
    let (tracks, scene) = (&slot.tracks, slot.scene);
    if now.recording.is_some_and(|(track, at)| at == scene && tracks.contains(&track)) {
        return Doing::Recording;
    }
    let this = Plays::Clip { scene };
    let waits = tracks.iter().find_map(|track| asked(now, *track).filter(|next| next.to == this));
    if let Some(next) = waits {
        return Doing::Queued {
            lit: (next.beats / blink(quantize)).floor() % 2.0 == 0.0,
        };
    }
    let plays = tracks.iter().find_map(|track| now.track(*track).filter(|now| now.now == this));
    plays.map_or(Doing::Still, |now| Doing::Playing {
        percent: (now.through * 100.0) as u8,
    })
}

/// The slot's own button: its clip launched, an armed one recorded into,
/// and an empty one the track's stop.
#[must_use]
pub fn pressed(slot: &Slot) -> Ask {
    let scene = slot.scene;
    Ask::Launch(match (&slot.filled, slot.records) {
        (Some(filled), _) => {
            let launch = |clip: &Clip| ClipLaunchAction::LaunchClip { track: clip.track, scene };
            filled.clips.iter().map(launch).collect()
        }
        (None, Some(track)) => vec![ClipLaunchAction::RecordClip { track, scene }],
        (None, None) => slot
            .tracks
            .iter()
            .map(|track| ClipLaunchAction::StopTrack { track: *track })
            .collect(),
    })
}

/// What the button over a column asks for.
#[must_use]
pub fn over_pressed(column: &Column) -> Option<Ask> {
    let action = |track: &TrackId| match column.over {
        Over::Nothing => None,
        Over::Stop { .. } => Some(ClipLaunchAction::StopTrack { track: *track }),
        Over::Back => Some(ClipLaunchAction::BackToArrangement { track: Some(*track) }),
    };
    let actions: Vec<_> = column.tracks.iter().filter_map(action).collect();
    (!actions.is_empty()).then_some(Ask::Launch(actions))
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
    let on_it = |id: &ItemId| project.items.get(*id).filter(|item| slot.tracks.contains(&item.track));
    let item = picked.iter().find_map(on_it)?;
    Some(Ask::Edit(vec![ClipGridAction::SetClip {
        clip: Clip::new(item.track, slot.scene, item.id),
    }]))
}

/// `edit` for each clip of the slot, one step.
fn each(slot: &Slot, edit: impl Fn(&Clip) -> ClipGridAction) -> Ask {
    let clips = slot.filled.as_ref().map(|filled| filled.clips.as_slice()).unwrap_or_default();
    Ask::Edit(clips.iter().map(edit).collect())
}

#[must_use]
pub fn empty(slot: &Slot) -> Ask {
    each(slot, |clip| ClipGridAction::RemoveClip {
        track: clip.track,
        scene: clip.scene,
    })
}

/// What a clip does by itself.
#[must_use]
pub fn follow(slot: &Slot, follow: Option<Follow>) -> Ask {
    each(slot, |clip| ClipGridAction::SetClipFollow {
        track: clip.track,
        scene: clip.scene,
        follow,
    })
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
