//! What goes with an item: the others selected with it, every item of their
//! groups, selected or not (REAPER's item grouping), and on the other mics
//! of a kit the same moment, which must not come apart.

use item::{Item, ItemId};
use project::ProjectState;
use timeline::Timeline;
use track::TrackId;

pub(crate) use item_editing::with_followers as with_groups;

/// The item grabbed, first, and what goes with it: the whole selection when
/// it's selected, their groups and their kits. A locked one stays where it is.
#[must_use]
pub fn along<'a>(project: &'a ProjectState, timeline: &Timeline, grabbed: ItemId) -> Vec<&'a Item> {
    let selected = &timeline.presence.items;
    let picked = if selected.contains(&grabbed) {
        selected.as_slice()
    } else {
        &[grabbed]
    };
    if timeline.view.independent {
        return unlocked(project, grabbed, picked);
    }
    let group = with_groups(project, picked);
    if item_editing::held_in_group(project, group.iter().filter_map(|id| project.items.get(*id))).is_some() {
        return Vec::new();
    }
    unlocked(project, grabbed, &group)
}

/// [`along`], without the other mics of its kit: for what one mic has of
/// its own (its gain), or an item taken off to another track. A click
/// selects a slice on all of them, so selected there they aren't meant.
#[must_use]
pub fn along_alone<'a>(project: &'a ProjectState, timeline: &Timeline, grabbed: ItemId) -> Vec<&'a Item> {
    let track = project.items.get(grabbed).map(|item| item.track);
    let kit = track.and_then(|track| project.editing.group_of(track));
    let other_mic =
        |item: &Item| Some(item.track) != track && kit.is_some_and(|kit| kit.tracks.iter().any(|member| member.track == item.track));
    let mut all = along(project, timeline, grabbed);
    all.retain(|item| !other_mic(item));
    all
}

/// What goes with `grabbed` to another track: a slice leaves its kit alone;
/// a selection of more than its one moment goes row by row, whole.
#[must_use]
pub fn along_off<'a>(project: &'a ProjectState, timeline: &Timeline, grabbed: ItemId) -> Vec<&'a Item> {
    let moment = with_groups(project, &[grabbed]);
    let selected = &timeline.presence.items;
    if selected.contains(&grabbed) && selected.iter().any(|id| !moment.contains(id)) {
        along(project, timeline, grabbed)
    } else {
        along_alone(project, timeline, grabbed)
    }
}

/// Whether both are mics of one kit, whose slices stay each on its own.
#[must_use]
pub fn of_one_kit(project: &ProjectState, one: TrackId, other: TrackId) -> bool {
    project.editing.group_of(one).is_some_and(|kit| kit.has(other))
}

fn unlocked<'a>(project: &'a ProjectState, grabbed: ItemId, picked: &[ItemId]) -> Vec<&'a Item> {
    let Some(first) = project.items.get(grabbed) else {
        return Vec::new();
    };
    let locked = |item: &Item| item.locked || project.tracks.get(item.track).is_some_and(|t| t.edit_locked);
    if locked(first) {
        return Vec::new();
    }
    let rest = picked
        .iter()
        .filter(|id| **id != grabbed)
        .filter_map(|id| project.items.get(*id))
        .filter(|item| !locked(item));
    std::iter::once(first).chain(rest).collect()
}
