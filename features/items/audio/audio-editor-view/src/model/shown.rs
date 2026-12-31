//! Which tracks are edited together, and what each plays.

use audio_editor::{AudioView, Side};
use comping::{Choice, Comping, CompingAction, LaneId};
use edit_classes_dsp as classes;
use editing::{ClassLabel, EditGroup, EditGroupId, EditLanes, Editing, Preset};
use item::{Item, ItemId, Items};
use project::{
    ProjectState,
    lanes::{Compings, LaneAction, Owner},
};
use track::TrackId;

/// One track's row.
#[derive(Debug, Clone, PartialEq)]
pub struct Mic {
    pub track: TrackId,
    pub name: String,
    /// Which drum it's on; none, only heard (a room, an overhead).
    pub class: Option<ClassLabel>,
    /// Its hits are found on it alone: a trigger's signal.
    pub trigger: bool,
    /// The kit it's of.
    pub kit: Option<EditGroupId>,
    /// Edited on its own.
    pub alone: bool,
    /// One of the track's take lanes, not what it plays.
    pub take: Option<LaneId>,
}

/// What the editor has open.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    pub name: String,
    pub group: Option<EditGroupId>,
    /// The folder the mics are in, when they're a folder's.
    pub folder: Option<TrackId>,
    /// In the project's order.
    pub mics: Vec<Mic>,
}

impl Shown {
    /// Mics of one kit, not a track of its own.
    #[must_use]
    pub fn is_kit(&self) -> bool {
        self.group.is_some() || self.folder.is_some()
    }
}

/// The folders `track` is in, nearest first.
fn folders(project: &ProjectState, track: TrackId) -> Vec<TrackId> {
    let mut out = Vec::new();
    let mut at = project.tracks.get(track).and_then(|track| track.parent);
    while let Some(folder) = at.filter(|folder| !out.contains(folder)) {
        out.push(folder);
        at = project.tracks.get(folder).and_then(|track| track.parent);
    }
    out
}

fn name_of(project: &ProjectState, track: TrackId) -> &str {
    project.tracks.get(track).map_or("", |track| track.name.as_str())
}

/// The kit `track` is in, or is: the nearest folder named as one, or as one
/// percussion instrument (its mics are one performance; a whole percussion
/// folder is many, recorded one after another). What was played over a kit
/// isn't in it, wherever its track is.
#[must_use]
pub fn kit_of(project: &ProjectState, track: TrackId) -> Option<TrackId> {
    let (drums, percussion) = (classes::presets::drums(), classes::presets::percussion());
    let is_folder = |at: TrackId| project.tracks.all().iter().any(|track| track.parent == Some(at));
    let (mut instrument, mut played_over) = (None, false);
    for at in std::iter::once(track).chain(folders(project, track)) {
        let name = name_of(project, at);
        if classes::kit::is_percussion_folder(name) {
            break;
        }
        played_over |= classes::kit::is_played_over(&project.tracks, at);
        if !is_folder(at) {
            continue;
        }
        if classes::is_group_folder(&drums, name) && !played_over {
            return Some(at);
        }
        if classes::class_of_name(&percussion, name).is_some() {
            instrument = instrument.or(Some(at));
        }
    }
    instrument
}

/// The tracks inside `folder` that hold audio, in the project's order.
#[must_use]
pub fn audio_in(project: &ProjectState, folder: TrackId) -> Vec<TrackId> {
    let audio: std::collections::BTreeSet<TrackId> = project
        .items
        .all()
        .iter()
        .filter(|item| item.kind == audio_item::KIND)
        .map(|item| item.track)
        .collect();
    let inside = |track: TrackId| project.tracks.is_within(track, folder);
    project
        .tracks
        .all()
        .iter()
        .map(|track| track.id)
        .filter(|track| audio.contains(track) && inside(*track))
        .collect()
}

/// The kit `track` is in with its mics: the one its folder makes, or, left
/// out of that (an electronic kit beside the played one), the largest folder
/// inside it that makes one with it.
fn kit_with(project: &ProjectState, track: TrackId) -> Option<TrackId> {
    let kit = kit_of(project, track)?;
    let within = folders(project, track).into_iter().take_while(|folder| *folder != kit);
    let folders: Vec<TrackId> = within.chain([kit]).collect();
    folders.into_iter().rev().find(|folder| own(project, *folder).contains(&track))
}

/// The tracks a kit made of `folder` would have: not what was played over it.
pub(super) fn own(project: &ProjectState, folder: TrackId) -> Vec<TrackId> {
    let preset = classes::kit::preset_of(&project.tracks, folder);
    let made = classes::kit::group_of_folder(EditGroupId(0), preset, &project.tracks, folder, &|_| true);
    made.tracks.iter().map(|mic| mic.track).collect()
}

/// The drum `track` is on by its name and its folders'; none when it only
/// hears them all.
#[must_use]
pub fn class_of(project: &ProjectState, preset: &Preset, track: TrackId) -> Option<ClassLabel> {
    let around = folders(project, track);
    let names: Vec<&str> = around.iter().map(|folder| name_of(project, *folder)).collect();
    let name = name_of(project, track);
    let lane = classes::lane_of_track(preset, name, &names)?;
    if !classes::detects(preset, lane) {
        return None;
    }
    if !classes::splits_members(preset, lane) {
        return Some(lane.clone());
    }
    // A tom is the tom its name, or the nearest folder that numbers it, says.
    std::iter::once(name)
        .chain(names.iter().copied())
        .find_map(|name| classes::class_of_any_token(preset, name).filter(|class| preset.lane_of(&class.label) == lane))
        .map(|class| class.label.clone())
        .or_else(|| Some(lane.clone()))
}

/// What to call `track`: its name, after its folder's when it says
/// nothing alone ("Top" in "Snare").
fn called(project: &ProjectState, preset: &Preset, track: TrackId) -> String {
    let name = name_of(project, track);
    let around = project
        .tracks
        .get(track)
        .and_then(|track| track.parent)
        .map_or("", |folder| name_of(project, folder));
    // "Bottom" has a tom in it: only the drum its folder says counts.
    let folder = classes::folder_lane(preset, around);
    let says = folder.is_none() || classes::folder_lane(preset, name) == folder;
    if says || around.is_empty() || classes::is_group_folder(preset, around) || name.to_lowercase().contains(&around.to_lowercase()) {
        return name.to_owned();
    }
    format!("{around} {name}")
}

/// Whether the hits of `class` are looked for.
fn detects(preset: &Preset, class: &ClassLabel) -> bool {
    preset
        .classes
        .iter()
        .find(|spec| spec.label == *class)
        .is_none_or(|spec| spec.detects)
}

fn mic(project: &ProjectState, group: Option<&EditGroup>, view: &AudioView, preset: &Preset, track: TrackId) -> Mic {
    let name = called(project, preset, track);
    let held = group.and_then(|group| group.tracks.iter().find(|held| held.track == track));
    let (class, trigger) = match held {
        // On a drum nobody listens for (a hat, a ride), it's on none.
        Some(held) => (held.classes.iter().find(|class| detects(preset, class)).cloned(), held.key),
        None => (
            class_of(project, preset, track),
            classes::is_key_name(preset, name_of(project, track)),
        ),
    };
    let kit = project.editing.group_of(track).map(|group| group.id);
    Mic {
        track,
        name,
        class,
        trigger,
        // One in the folder that's no kit's isn't cut with the one there is.
        alone: view.alone.contains(&track) || (group.is_some() && kit.is_none()),
        kit,
        take: None,
    }
}

/// Whether `folder` is percussion in several parts, each recorded by itself:
/// one is shown at a time, as each is edited apart from the others.
fn in_parts(project: &ProjectState, folder: TrackId) -> bool {
    let spans = |track| project.items.on(track).map(|item| (item.position, item.end())).collect();
    let mics: Vec<_> = audio_in(project, folder)
        .into_iter()
        .map(|track| editing::GroupTrack::new(track, None))
        .collect();
    classes::kit::is_percussion_folder(name_of(project, folder)) && classes::kit::performances(&mics, &spans).len() > 1
}

/// `track` with the tracks beside it in its folder that have audio picked
/// too, as a press on the shut folder's sound picks it: one part on several
/// tracks. Not those an edit group has, nor a folder's that's [in parts](in_parts).
fn picked_beside(project: &ProjectState, selected: &[ItemId], track: TrackId) -> Vec<TrackId> {
    let folder = project.tracks.get(track).and_then(|track| track.parent);
    let Some(folder) = folder.filter(|folder| !in_parts(project, *folder)) else {
        return vec![track];
    };
    let picked = selected.iter().filter_map(|id| project.items.get(*id));
    let picked: std::collections::BTreeSet<TrackId> = picked.filter(|item| item.kind == audio_item::KIND).map(|item| item.track).collect();
    let beside = project.tracks.all().iter().filter(|each| each.parent == Some(folder));
    beside
        .map(|each| each.id)
        .filter(|each| picked.contains(each) && project.editing.group_of(*each).is_none())
        .collect()
}

/// The take lanes of `track` with audio on them, top to bottom, named: none
/// where there's nothing to choose between.
#[must_use]
pub fn takes_of(project: &ProjectState, track: TrackId) -> Vec<(LaneId, String)> {
    let Some(comping) = project.compings.get(Owner::Track(track)) else {
        return Vec::new();
    };
    let lanes: Vec<_> = comping
        .lanes()
        .iter()
        .filter(|lane| project.items.on(track).any(|item| item.lane == Some(lane.id)))
        .map(|lane| (lane.id, lane.name.clone()))
        .collect();
    if lanes.len() < 2 { Vec::new() } else { lanes }
}

/// The parts of `lane` that `track` plays: from, to.
#[must_use]
pub fn used(compings: &Compings, track: TrackId, lane: LaneId) -> Vec<(f64, f64)> {
    let Some(comping) = compings.get(Owner::Track(track)) else {
        return Vec::new();
    };
    let own = comping.segments().into_iter().filter(|segment| segment.lane == lane);
    own.map(|segment| (segment.start, segment.end)).collect()
}

/// What's recorded on take lane `lane` of `track`, in time order.
#[must_use]
pub fn take(items: &Items, track: TrackId, lane: LaneId) -> Vec<Item> {
    let own = items
        .on(track)
        .filter(|item| item.kind == audio_item::KIND && item.lane == Some(lane));
    let mut out: Vec<Item> = own.cloned().collect();
    out.sort_by(|a, b| a.position.total_cmp(&b.position));
    out
}

/// What `selected` opens: the selected audio item's edit group, else the
/// kit it's in, else its own track [and those picked beside it](picked_beside);
/// or the folder that was opened, the first part of one [in parts](in_parts)
/// until an item of another is picked.
#[must_use]
pub fn shown(project: &ProjectState, selected: &[ItemId], view: &AudioView) -> Option<Shown> {
    let track = selected
        .iter()
        .find_map(|id| project.items.get(*id).filter(|item| item.kind == audio_item::KIND))
        .map(|item| item.track);
    // The folder opened, until something outside it is picked.
    let opened = view
        .folder
        .filter(|folder| project.tracks.get(*folder).is_some() && track.is_none_or(|track| project.tracks.is_within(track, *folder)));
    let parts = opened.filter(|folder| in_parts(project, *folder));
    let track = track.or_else(|| audio_in(project, parts?).first().copied());
    let opened = opened.filter(|_| parts.is_none());
    let folder = opened.or_else(|| track.and_then(|track| kit_with(project, track)));
    let mut tracks = folder.map(|folder| audio_in(project, folder)).unwrap_or_default();
    if let (None, Some(folder)) = (opened, folder) {
        let own = own(project, folder);
        tracks.retain(|track| own.contains(track));
    }
    let group = track
        .and_then(|track| project.editing.group_of(track))
        .or_else(|| tracks.iter().find_map(|track| project.editing.group_of(*track)));
    if let Some(group) = group.filter(|_| opened.is_none()) {
        tracks = project
            .tracks
            .all()
            .iter()
            .map(|track| track.id)
            .filter(|track| group.has(*track))
            .collect();
    }
    if let Some(track) = track.filter(|_| tracks.is_empty()) {
        tracks = picked_beside(project, selected, track);
    }
    let first = *tracks.first()?;
    let around = project
        .tracks
        .get(first)
        .and_then(|track| track.parent)
        .filter(|_| tracks.len() > 1);
    let preset = match (group, folder) {
        (Some(group), _) => group.preset.clone(),
        (None, Some(folder)) => classes::kit::preset_of(&project.tracks, folder),
        (None, None) => classes::presets::drums(),
    };
    let name = match (group.filter(|group| opened.is_none() && !group.name.is_empty()), folder) {
        (Some(group), _) => group.name.clone(),
        (None, Some(folder)) => name_of(project, folder).to_owned(),
        (None, None) => name_of(project, around.unwrap_or(first)).to_owned(),
    };
    // One track of its own is no drum: its name alone doesn't make it one.
    let kit = group.is_some() || folder.is_some();
    let mut mics: Vec<Mic> = tracks
        .into_iter()
        .map(|track| {
            let mic = mic(project, group, view, &preset, track);
            if kit {
                mic
            } else {
                Mic {
                    class: None,
                    trigger: false,
                    ..mic
                }
            }
        })
        .collect();
    if let [only] = mics.as_slice()
        && view.takes
    {
        let takes = takes_of(project, only.track).into_iter().map(|(lane, name)| Mic {
            name,
            class: None,
            trigger: false,
            alone: true,
            take: Some(lane),
            ..only.clone()
        });
        let takes: Vec<Mic> = takes.collect();
        mics.extend(takes);
    }
    Some(Shown {
        name,
        group: group.map(|group| group.id),
        folder,
        mics,
    })
}

/// What `track` plays, as ordinary items in time order: its chosen lane,
/// comp and takes; or, `Recorded`, what its edit was cut from.
#[must_use]
pub fn playing(project: &ProjectState, track: TrackId, side: Side) -> Vec<Item> {
    laid(&project.items, &project.compings, &project.editing, track, side)
}

/// [`playing`], from only what says it: a fader moved lays out nothing.
#[must_use]
pub fn laid(items: &Items, compings: &Compings, editing: &Editing, track: TrackId, side: Side) -> Vec<Item> {
    if side == Side::Recorded && lanes_of(editing, track).is_some() {
        return recorded(items, editing, track);
    }
    let audio = items.on(track).filter(|item| item.kind == audio_item::KIND);
    let mut out = audio_item::comp::pieces(audio, compings.get(Owner::Track(track)), |item| compings.get(Owner::Item(item)));
    out.sort_by(|a, b| a.position.total_cmp(&b.position));
    out
}

/// The lane `track`'s edit was cut from, and the edit's.
fn lanes_of(editing: &Editing, track: TrackId) -> Option<EditLanes> {
    let group = editing.group_of(track)?;
    group.tracks.iter().find(|held| held.track == track)?.lanes
}

/// What `track`'s edit was cut from, in time order; nothing, when it has none.
#[must_use]
pub fn recorded(items: &Items, editing: &Editing, track: TrackId) -> Vec<Item> {
    let Some(lanes) = lanes_of(editing, track) else { return Vec::new() };
    let mut out: Vec<Item> = items
        .on(track)
        .filter(|item| item.kind == audio_item::KIND && item.lane == Some(lanes.source))
        .cloned()
        .collect();
    out.sort_by(|a, b| a.position.total_cmp(&b.position));
    out
}

/// Which side of its edit `group` plays: the recording, when a track of it
/// plays the lane its edit was cut from.
#[must_use]
pub fn sounding(project: &ProjectState, group: Option<EditGroupId>) -> Side {
    let recorded = group.and_then(|id| project.editing.group(id)).is_some_and(|group| {
        group.tracks.iter().any(|held| {
            let source = held.lanes.map(|lanes| Choice::Lane(lanes.source));
            source.is_some() && project.compings.get(Owner::Track(held.track)).and_then(Comping::active) == source
        })
    });
    if recorded { Side::Recorded } else { Side::Playing }
}

/// Every track of `group` heard on that side: an audition, so comparing
/// makes no undo step and keeps redo.
#[must_use]
pub fn turned_to(project: &ProjectState, group: &EditGroup, side: Side) -> Vec<LaneAction> {
    group
        .tracks
        .iter()
        .filter_map(|held| {
            let lanes = held.lanes?;
            let owner = Owner::Track(held.track);
            let lane = match side {
                Side::Recorded => Some(lanes.source),
                // What it has chosen; its edit, when that's the recording.
                Side::Playing => {
                    let chosen = project.compings.get(owner).and_then(Comping::choice);
                    (chosen == Some(Choice::Lane(lanes.source))).then_some(lanes.edit)
                }
            };
            Some(LaneAction {
                owner,
                action: CompingAction::AuditionLane { lane },
            })
        })
        .collect()
}
