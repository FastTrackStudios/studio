//! What goes with an item: the others selected with it, and every item of
//! their groups, selected or not (REAPER's item grouping).

use std::collections::HashSet;

use item::{Item, ItemId};
use project::ProjectState;
use timeline::Timeline;

/// `items` and the rest of their groups, theirs first.
#[must_use]
pub fn with_groups(project: &ProjectState, items: &[ItemId]) -> Vec<ItemId> {
    let groups: HashSet<u32> = items.iter().filter_map(|id| project.items.get(*id)?.group).collect();
    let mut all = items.to_vec();
    if !groups.is_empty() {
        let own: HashSet<ItemId> = items.iter().copied().collect();
        all.extend(
            project
                .items
                .all()
                .iter()
                .filter(|item| item.group.is_some_and(|group| groups.contains(&group)) && !own.contains(&item.id))
                .map(|item| item.id),
        );
    }
    all
}

/// The item grabbed, first, and what goes with it: the whole selection when
/// it's selected, and their groups. A locked one stays where it is.
#[must_use]
pub fn along<'a>(project: &'a ProjectState, timeline: &Timeline, grabbed: ItemId) -> Vec<&'a Item> {
    let Some(first) = project.items.get(grabbed) else {
        return Vec::new();
    };
    let selected = &timeline.presence.items;
    let picked = if selected.contains(&grabbed) {
        with_groups(project, selected)
    } else {
        with_groups(project, &[grabbed])
    };
    let rest = picked
        .into_iter()
        .filter(|id| *id != grabbed)
        .filter_map(|id| project.items.get(id))
        .filter(|item| !item.locked);
    std::iter::once(first).chain(rest).collect()
}
