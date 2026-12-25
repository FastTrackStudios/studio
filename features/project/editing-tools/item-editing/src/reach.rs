//! What an edit reaches: the items it names and what follows them.

use alloc::{collections::BTreeSet, vec::Vec};

use comping::Choice;
use item::{Item, ItemId};
use project::{ProjectState, lanes::Owner};
use track::TrackId;

use crate::{ArrangeError, On};

/// How far apart two items' ends may be and still be the same moment.
const SAME: f64 = 0.001;

/// Whether `item` is heard: on no lane, on the lane that plays, or on one
/// the comp that plays takes from under it.
#[must_use]
pub fn plays(project: &ProjectState, item: &Item) -> bool {
    plays_in(project, item, (f64::NEG_INFINITY, f64::INFINITY))
}

/// Whether any of `item` between `from` and `to` is heard: a comp may play
/// another take there.
fn plays_in(project: &ProjectState, item: &Item, (from, to): (f64, f64)) -> bool {
    let Some(lane) = item.lane else { return true };
    let Some(comping) = project.compings.get(Owner::Track(item.track)) else {
        return true;
    };
    match comping.active() {
        None => false,
        Some(Choice::Lane(playing)) => playing == lane,
        Some(Choice::Comp(id)) => comping.comp(id).is_some_and(|comp| {
            comp.areas
                .iter()
                .filter(|area| area.lane == lane)
                .any(|area| area.start.max(item.position).max(from) < area.end.min(item.end()).min(to))
        }),
    }
}

/// The items `on` reaches, in time order: the ones named, what plays on its
/// tracks, and what follows either. Locked ones are left out.
///
/// # Errors
/// An item or a track that isn't there; nothing reached.
pub fn reached(project: &ProjectState, on: &On) -> Result<Vec<Item>, ArrangeError> {
    let (from, to) = on.span();
    let inside = |item: &Item| item.position < to && item.end() > from;
    if let Some(id) = on.items.iter().find(|id| project.items.get(**id).is_none()) {
        return Err(ArrangeError::NoSuchItem { id: *id });
    }
    if let Some(id) = on.tracks.iter().find(|id| project.tracks.get(**id).is_none()) {
        return Err(ArrangeError::NoSuchTrack { id: *id });
    }
    let mut ids: BTreeSet<ItemId> = on.items.iter().copied().collect();
    ids.extend(
        project
            .items
            .all()
            .iter()
            .filter(|item| on.tracks.contains(&item.track) && inside(item) && plays_in(project, item, (from, to)))
            .map(|item| item.id),
    );
    ids.extend(followers(project, &ids));
    let mut items: Vec<Item> = ids
        .iter()
        .filter_map(|id| project.items.get(*id))
        .filter(|item| !item.locked && inside(item))
        .cloned()
        .collect();
    if items.is_empty() {
        return Err(ArrangeError::NothingThere);
    }
    items.sort_by(|a, b| a.position.total_cmp(&b.position).then(a.id.cmp(&b.id)));
    Ok(items)
}

/// What's edited along with `ids`: their item groups' other items, and on
/// the other tracks of their edit groups the items over the same stretch
/// that play or don't as they do.
fn followers(project: &ProjectState, ids: &BTreeSet<ItemId>) -> Vec<ItemId> {
    let named: Vec<&Item> = ids.iter().filter_map(|id| project.items.get(*id)).collect();
    let groups: BTreeSet<u32> = named.iter().filter_map(|item| item.group).collect();
    let mates: Vec<(&Item, Vec<TrackId>)> = named
        .iter()
        .filter_map(|item| {
            let group = project.editing.group_of(item.track)?;
            Some((
                *item,
                group
                    .tracks
                    .iter()
                    .map(|member| member.track)
                    .filter(|track| *track != item.track)
                    .collect(),
            ))
        })
        .collect();
    let together = |a: &Item, b: &Item| {
        (a.position - b.position).abs() < SAME && (a.end() - b.end()).abs() < SAME && plays(project, a) == plays(project, b)
    };
    project
        .items
        .all()
        .iter()
        .filter(|item| {
            item.group.is_some_and(|group| groups.contains(&group))
                || mates
                    .iter()
                    .any(|(named, tracks)| tracks.contains(&item.track) && together(named, item))
        })
        .map(|item| item.id)
        .collect()
}
