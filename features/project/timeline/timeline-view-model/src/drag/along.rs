//! What goes with an item: the others selected with it, every item of their
//! groups, selected or not (REAPER's item grouping), and on the other mics
//! of a kit the same moment, which must not come apart.

use item::{Item, ItemId};
use project::ProjectState;
use timeline::Timeline;

pub use item_editing::with_followers as with_groups;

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
    unlocked(project, grabbed, &with_groups(project, picked))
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

fn unlocked<'a>(project: &'a ProjectState, grabbed: ItemId, picked: &[ItemId]) -> Vec<&'a Item> {
    let Some(first) = project.items.get(grabbed) else {
        return Vec::new();
    };
    let rest = picked
        .iter()
        .filter(|id| **id != grabbed)
        .filter_map(|id| project.items.get(*id))
        .filter(|item| !item.locked);
    std::iter::once(first).chain(rest).collect()
}
