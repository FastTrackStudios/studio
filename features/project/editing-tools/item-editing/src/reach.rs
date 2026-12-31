//! What an edit reaches: the items it names and what follows them.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    string::String,
    vec::Vec,
};

use comping::{Choice, LaneId};
use editing::{EditGroup, GroupTrack};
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
pub(crate) fn plays_in(project: &ProjectState, item: &Item, (from, to): (f64, f64)) -> bool {
    let Some(lane) = item.lane else { return true };
    let Some(comping) = project.compings.get(Owner::Track(item.track)) else {
        return true;
    };
    match comping.active() {
        None => false,
        Some(Choice::Lane(playing)) => playing == lane,
        Some(Choice::Comp(id)) => comping.comp(id).is_some_and(|comp| {
            let (from, to) = (from.max(item.position), to.min(item.end()));
            // In time order, never overlapping: a comped kit has thousands.
            let first = comp.areas.partition_point(|area| area.end <= from);
            let mut there = comp.areas[first..].iter().take_while(|area| area.start < to);
            from < to && there.any(|area| area.lane == lane)
        }),
    }
}

/// The items `on` reaches, in time order: the ones named, what plays on its
/// tracks, and what follows either. Locked ones are left out.
///
/// # Errors
/// An item or a track that isn't there; nothing reached.
pub fn reached(project: &ProjectState, on: &On) -> Result<Vec<Item>, ArrangeError> {
    collect(project, on, None)
}

/// Only copy and sort items that a split can touch. Keep the original
/// selection for discovering groups, including members at different times.
pub(crate) fn at_cuts(project: &ProjectState, on: &On, cuts: &[f64]) -> Result<Vec<Item>, ArrangeError> {
    debug_assert!(cuts.is_sorted());
    collect(project, on, Some(cuts))
}

fn crosses(cuts: &[f64], item: &Item, pad: f64) -> bool {
    let first = cuts.partition_point(|at| *at <= item.position - pad);
    cuts.get(first).is_some_and(|at| *at < item.end() + pad)
}

fn collect(project: &ProjectState, on: &On, cuts: Option<&[f64]>) -> Result<Vec<Item>, ArrangeError> {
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
    if !on.independent {
        ids.extend(followers(project, &ids, cuts));
    }
    let affected = |item: &&Item| inside(item) && cuts.is_none_or(|at| crosses(at, item, 0.));
    if !on.independent
        && let Some(id) = held_in_group(project, ids.iter().filter_map(|id| project.items.get(*id)).filter(affected))
    {
        return Err(ArrangeError::NothingToDo {
            why: alloc::format!("item {} or its track is locked. Unlock it or turn off group follow", id.0),
        });
    }
    let mut items: Vec<Item> = ids
        .iter()
        .filter_map(|id| project.items.get(*id))
        .filter(affected)
        .filter(|item| !item.locked && !project.tracks.get(item.track).is_some_and(|t| t.edit_locked))
        .cloned()
        .collect();
    if items.is_empty() {
        // Preserve the distinction between an empty selection and cuts
        // outside all of its items, including locked selections.
        if cuts.is_some() {
            reached(project, on)?;
            return Ok(items);
        }
        return Err(ArrangeError::NothingThere);
    }
    items.sort_by(|a, b| a.position.total_cmp(&b.position).then(a.id.cmp(&b.id)));
    Ok(items)
}

/// Which locked item would be left behind by an edit of its group.
/// Unrelated locked items in a mixed selection remain untouched.
pub fn held_in_group<'a>(project: &ProjectState, items: impl Iterator<Item = &'a Item> + Clone) -> Option<ItemId> {
    for held in items
        .clone()
        .filter(|i| i.locked || project.tracks.get(i.track).is_some_and(|t| t.edit_locked))
    {
        let kit = project.editing.group_of(held.track);
        if items.clone().any(|other| {
            other.id != held.id
                && (held.group.is_some() && held.group == other.group
                    || other.track != held.track && kit.is_some_and(|k| k.has(other.track))
                    || media_pair(project, held, other))
        }) {
            return Some(held.id);
        }
    }
    None
}

/// `ids`, and what is edited along with them: the rest of their item
/// groups, and their moment on the other mics of their kits.
#[must_use]
pub fn with_followers(project: &ProjectState, ids: &[ItemId]) -> Vec<ItemId> {
    let own: BTreeSet<ItemId> = ids.iter().copied().collect();
    let rest = followers(project, &own, None).into_iter().filter(|id| !own.contains(id));
    ids.iter().copied().chain(rest).collect()
}

/// Which of a kit's lanes a row of items is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    /// On no lane.
    Loose,
    Source,
    Edit,
    /// A take's: which of them is [`same_take`]'s to say.
    Take,
}

fn role(member: &GroupTrack, lane: Option<LaneId>) -> Role {
    match (lane, member.lanes) {
        (None, _) => Role::Loose,
        (Some(lane), Some(lanes)) if lane == lanes.source => Role::Source,
        (Some(lane), Some(lanes)) if lane == lanes.edit => Role::Edit,
        _ => Role::Take,
    }
}

/// `mic`'s lane holding the take that `item` is one of on `member`: the one
/// of its name (a pass has one name on every mic), else of its number.
fn same_take(project: &ProjectState, member: &GroupTrack, item: &Item, mic: &GroupTrack) -> Option<LaneId> {
    let takes = |of: &GroupTrack| -> Vec<(LaneId, String)> {
        let comping = project.compings.get(Owner::Track(of.track));
        let lanes = comping.into_iter().flat_map(|comping| comping.lanes());
        lanes
            .filter(|lane| role(of, Some(lane.id)) == Role::Take)
            .map(|lane| (lane.id, lane.name.clone()))
            .collect()
    };
    let (own, theirs) = (takes(member), takes(mic));
    let number = own.iter().position(|(id, _)| Some(*id) == item.lane)?;
    let named = theirs.iter().find(|(_, name)| *name == own[number].1);
    named.or_else(|| theirs.get(number)).map(|(id, _)| *id)
}

/// An item on a mic of a kit: whether it's heard, once asked, and whether
/// it goes along.
struct Piece<'a> {
    item: &'a Item,
    heard: Option<bool>,
    goes: bool,
}

/// The items of each lane of some tracks, in time order.
type Rows<'a, T> = BTreeMap<(TrackId, Option<LaneId>), Vec<T>>;

/// What's edited along with `ids`: their item groups' other items, and on
/// the other tracks of their edit groups the items over the same stretch
/// that play or don't as they do.
fn followers(project: &ProjectState, ids: &BTreeSet<ItemId>, cuts: Option<&[f64]>) -> BTreeSet<ItemId> {
    if ids.len() == project.items.all().len() && ids.iter().all(|id| project.items.get(*id).is_some()) {
        return BTreeSet::new();
    }
    let named: Vec<&Item> = ids.iter().filter_map(|id| project.items.get(*id)).collect();
    let groups: BTreeSet<u32> = named.iter().filter_map(|item| item.group).collect();
    let all = project.items.all().iter();
    let mut going: BTreeSet<ItemId> = all
        .clone()
        .filter(|item| item.group.is_some_and(|group| groups.contains(&group)))
        .map(|item| item.id)
        .collect();
    media_edits(project, &named, &mut going);
    let mut picked: Rows<'_, &Item> = BTreeMap::new();
    for item in named {
        picked.entry((item.track, item.lane)).or_default().push(item);
    }
    let kits: BTreeMap<TrackId, &EditGroup> = picked
        .keys()
        .filter_map(|(track, _)| Some((*track, project.editing.group_of(*track)?)))
        .collect();
    let mics: BTreeSet<TrackId> = kits.values().flat_map(|kit| kit.tracks.iter().map(|member| member.track)).collect();
    let mut rows: Rows<'_, Piece<'_>> = BTreeMap::new();
    for item in all.filter(|item| mics.contains(&item.track)) {
        let (heard, goes) = (None, false);
        rows.entry((item.track, item.lane)).or_default().push(Piece { item, heard, goes });
    }
    for row in rows.values_mut() {
        row.sort_by(|a, b| a.item.position.total_cmp(&b.item.position));
    }
    for ((track, lane), mut items) in picked {
        if let Some(kit) = kits.get(&track) {
            items.sort_by(|a, b| a.position.total_cmp(&b.position));
            on_the_other_mics(project, kit, &mut rows, (track, lane), &items, cuts);
        }
    }
    going.extend(rows.into_values().flatten().filter(|piece| piece.goes).map(|piece| piece.item.id));
    going
}

/// Whether two playing items need the same cuts and timing decisions
/// because their tracks link media edits in either direction.
#[must_use]
pub fn media_pair(project: &ProjectState, a: &Item, b: &Item) -> bool {
    let follows = |a: &Item, b: &Item| {
        project
            .groups
            .followers(a.track, group::Family::MediaEdit)
            .iter()
            .any(|link| link.track == b.track)
    };
    a.track != b.track
        && (a.position - b.position).abs() < SAME
        && (a.end() - b.end()).abs() < SAME
        && (follows(a, b) || follows(b, a))
        && plays(project, a)
        && plays(project, b)
}

/// An amp and its DI can have the same cuts without sharing item groups.
/// Follow only matching edges on playing lanes. A kit has its own rules
/// for matching alternate takes and unequal microphone tails.
fn media_edits(project: &ProjectState, named: &[&Item], going: &mut BTreeSet<ItemId>) {
    if !project.groups.ganging || project.groups.is_empty() {
        return;
    }
    let mut links = BTreeMap::new();
    let mut rows = BTreeMap::new();
    for item in named {
        let tracks = links
            .entry(item.track)
            .or_insert_with(|| project.groups.followers(item.track, group::Family::MediaEdit));
        if tracks.is_empty() || project.editing.group_of(item.track).is_some() || !plays(project, item) {
            continue;
        }
        for link in tracks.iter() {
            let row = rows.entry(link.track).or_insert_with(|| {
                let mut row: Vec<_> = project.items.on(link.track).collect();
                row.sort_by(|a, b| a.position.total_cmp(&b.position));
                row
            });
            let first = row.partition_point(|other| other.position < item.position - SAME);
            for other in row[first..].iter().take_while(|other| other.position < item.position + SAME) {
                if (item.end() - other.end()).abs() < SAME && plays(project, other) {
                    going.insert(other.id);
                }
            }
        }
    }
}

/// Marks the moments of `items`, in time order on one `row` of `kit`, on its
/// other mics: the items there with the same edges. A mic may start later or
/// ring on longer than another: the first on a lane starts, and the last
/// ends, where it does.
fn on_the_other_mics(
    project: &ProjectState,
    kit: &EditGroup,
    rows: &mut Rows<'_, Piece<'_>>,
    row: (TrackId, Option<LaneId>),
    items: &[&Item],
    cuts: Option<&[f64]>,
) {
    let Some(member) = kit.tracks.iter().find(|member| member.track == row.0) else {
        return;
    };
    let ends = rows.get(&row).and_then(|own| Some((own.first()?.item.id, own.last()?.item.id)));
    let Some((first, last)) = ends else { return };
    let asked: Vec<(&Item, bool)> = items
        .iter()
        // Only the outside pieces may have different ends on a different
        // microphone. Interior pieces agree within SAME.
        .filter(|item| cuts.is_none_or(|at| crosses(at, item, SAME)) || item.id == first || item.id == last)
        .map(|item| (*item, plays(project, item)))
        .collect();
    let part = role(member, row.1);
    let near = |a: f64, b: f64| (a - b).abs() < SAME;
    for other in kit.tracks.iter().filter(|other| other.track != row.0) {
        let take = (part == Role::Take).then(|| same_take(project, member, items[0], other)).flatten();
        let alike = |lane: Option<LaneId>| role(other, lane) == part && (part != Role::Take || lane == take);
        let lanes = rows
            .range_mut((other.track, None)..)
            .take_while(|((track, _), _)| *track == other.track);
        for (_, theirs) in lanes.filter(|((_, lane), _)| alike(*lane)) {
            let end = theirs.len() - 1;
            // Both in time order: walked once together.
            let mut from = 0;
            for &(item, playing) in &asked {
                // A kit with no lanes of its own yet plays its recordings.
                let recordings = playing && member.lanes.is_none() && other.lanes.is_none();
                let whole = part != Role::Take || recordings;
                from += theirs[from..]
                    .iter()
                    .take_while(|there| there.item.position <= item.position - SAME)
                    .count();
                let starting = theirs[from..].iter().take_while(|there| there.item.position < item.position + SAME);
                let to = from + starting.count();
                // Those that start there; the first, wherever it starts.
                for n in core::iter::once(0).chain(from.max(1)..to) {
                    let piece = &mut theirs[n];
                    let there = piece.item;
                    let starts = near(there.position, item.position) || (whole && item.id == first && n == 0);
                    let ends = near(there.end(), item.end()) || (whole && item.id == last && n == end);
                    let over = there.position < item.end() && there.end() > item.position;
                    if !piece.goes && starts && ends && over {
                        piece.goes = *piece.heard.get_or_insert_with(|| plays(project, there)) == playing;
                    }
                }
            }
        }
    }
}
