//! Who owns a [`Comping`], and the rules that need both a comping and what
//! sits on its lanes. `comping` knows lanes and comps; `item` knows which
//! lane an item sits on; this is where the two meet.
//!
//! - [`Owner`]: whose lanes: a track's (fixed lanes, comps across items)
//!   or an item's (its takes). An enum, to grow.
//! - [`Compings`]: one per owner that has lanes or comps.
//! - [`LaneAction`]: a comping action with its owner.
//! - [`TakesAction`]: the bridge between an item's takes and its track's
//!   lanes: explode and implode, pure and each the other's inverse.

use alloc::vec::Vec;

use comping::{Area, Choice, Comping, CompingAction, LaneId};
use item::{Item, ItemId, Take};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

use crate::{ProjectError, ProjectRefusal, ProjectState};

/// Whose lanes. A track's count in project seconds; an item's in the
/// item's content seconds (`Item::content_time`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Owner {
    Track(TrackId),
    Item(ItemId),
}

/// One owner's comping, as a description has it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OwnedComping {
    pub owner: Owner,
    pub comping: Comping,
}

/// Every owner's comping, by owner; an owner with no lanes and no comps
/// has none.
///
/// Shared until written: a copy of the project (every edit makes one)
/// shares every track's lanes and comps, which a comped kit has thousands
/// of, until one of them changes.
#[derive(Debug, Clone, Default)]
pub struct Compings {
    list: alloc::sync::Arc<Vec<OwnedComping>>,
}

/// Two copies sharing their lanes are equal without looking at them.
impl PartialEq for Compings {
    fn eq(&self, other: &Compings) -> bool {
        alloc::sync::Arc::ptr_eq(&self.list, &other.list) || self.list == other.list
    }
}

impl Compings {
    pub fn all(&self) -> &[OwnedComping] {
        &self.list
    }

    pub fn get(&self, owner: Owner) -> Option<&Comping> {
        self.list.iter().find(|owned| owned.owner == owner).map(|owned| &owned.comping)
    }

    /// Whether `lane` is one of `owner`'s.
    pub fn has_lane(&self, owner: Owner, lane: LaneId) -> bool {
        self.get(owner).is_some_and(|comping| comping.lane(lane).is_some())
    }

    pub(crate) fn set(&mut self, owner: Owner, comping: Comping) {
        let list = alloc::sync::Arc::make_mut(&mut self.list);
        list.retain(|owned| owned.owner != owner);
        if !comping.is_empty() {
            let at = list.partition_point(|owned| owned.owner < owner);
            list.insert(at, OwnedComping { owner, comping });
        }
    }

    pub(crate) fn retain(&mut self, keep: impl Fn(Owner) -> bool) {
        // Copied only when one goes.
        if self.list.iter().any(|owned| !keep(owned.owner)) {
            alloc::sync::Arc::make_mut(&mut self.list).retain(|owned| keep(owned.owner));
        }
    }
}

/// A comping action on one owner's lanes. As JSON the action's own fields
/// and its owner: `{"action": "add_lane", "owner": {"track": 3}, "lane": {"id": 7, "name": "Take 2"}}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LaneAction {
    pub owner: Owner,
    #[serde(flatten)]
    pub action: CompingAction,
}

/// The bridge between an item's takes and its track's lanes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum TakesAction {
    /// Put each of an item's takes on a lane of its own on the track: the
    /// item keeps the first take, `new_ids` name the others in lane order.
    /// The item's comps become the track's, and its choice the track's.
    ExplodeTakes { item: ItemId, new_ids: Vec<ItemId> },
    /// Make items lying exactly over each other on different lanes of one
    /// track the takes of the first: their lanes leave the track and become
    /// the item's, the others go.
    ImplodeTakes { items: Vec<ItemId> },
}

impl ProjectState {
    /// Whether `owner` is there.
    pub fn has_owner(&self, owner: Owner) -> bool {
        match owner {
            Owner::Track(track) => self.tracks.get(track).is_some(),
            Owner::Item(item) => self.items.get(item).is_some(),
        }
    }

    /// The comping `owner` has, or an empty one.
    pub fn comping(&self, owner: Owner) -> Comping {
        self.compings.get(owner).cloned().unwrap_or_default()
    }

    /// An item's lane is its track's, and a take's lane its item's (or the
    /// item's own lane, once exploded).
    pub(crate) fn check_item_lanes(&self, id: ItemId) -> Result<(), ProjectError> {
        let Some(item) = self.items.get(id) else { return Ok(()) };
        if let Some(lane) = item.lane.filter(|lane| !self.compings.has_lane(Owner::Track(item.track), *lane)) {
            return Err(ProjectRefusal::NoSuchLane {
                owner: Owner::Track(item.track),
                lane,
            }
            .into());
        }
        Ok(())
    }

    pub(crate) fn check_take_lane(&self, id: ItemId, lane: LaneId) -> Result<(), ProjectError> {
        let own = self.items.get(id).and_then(|item| item.lane) == Some(lane);
        if own || self.compings.has_lane(Owner::Item(id), lane) {
            Ok(())
        } else {
            Err(ProjectRefusal::NoSuchLane {
                owner: Owner::Item(id),
                lane,
            }
            .into())
        }
    }

    /// The project after a lane action.
    pub(crate) fn apply_lanes(&self, action: &LaneAction) -> Result<ProjectState, ProjectError> {
        let owner = action.owner;
        if !self.has_owner(owner) {
            return Err(ProjectRefusal::NoSuchOwner { owner }.into());
        }
        let mut next = self.clone();
        if let CompingAction::RemoveLane { id } = action.action {
            match owner {
                Owner::Track(track) => {
                    if self.items.on(track).any(|item| item.lane == Some(id)) {
                        return Err(ProjectRefusal::LaneInUse { lane: id }.into());
                    }
                }
                // A take lane removed takes its content with it.
                Owner::Item(item) => {
                    next.items = item::Items::from_items(self.items.all().iter().cloned().map(|mut other| {
                        if other.id == item && other.lane != Some(id) {
                            other.takes.retain(|take| take.lane != id);
                        }
                        other
                    }));
                }
            }
        }
        next.compings.set(owner, self.comping(owner).apply(&action.action)?);
        Ok(next)
    }

    pub(crate) fn apply_takes(&self, action: &TakesAction) -> Result<ProjectState, ProjectError> {
        match action {
            TakesAction::ExplodeTakes { item, new_ids } => self.explode(*item, new_ids),
            TakesAction::ImplodeTakes { items } => self.implode(items),
        }
    }

    fn explode(&self, id: ItemId, new_ids: &[ItemId]) -> Result<ProjectState, ProjectError> {
        let item = self.items.get(id).ok_or(item::ItemError::NoSuchItem { id })?;
        let takes = self.compings.get(Owner::Item(id)).ok_or(ProjectRefusal::NoTakes { item: id })?;
        let lanes = takes.lanes();
        if new_ids.len() + 1 != lanes.len() {
            return Err(ProjectRefusal::WrongIdCount {
                expected: lanes.len() as u32 - 1,
                got: new_ids.len() as u32,
            }
            .into());
        }
        let track = Owner::Track(item.track);
        let mut on_track = self.comping(track);
        let mut add = |action: CompingAction| -> Result<(), ProjectError> {
            on_track = on_track.apply(&action)?;
            Ok(())
        };
        for lane in lanes {
            add(CompingAction::AddLane {
                lane: lane.clone(),
                at: None,
            })?;
        }
        // Its comps in content seconds become the track's on the timeline.
        for comp in takes.comps() {
            add(CompingAction::CreateComp {
                id: comp.id,
                name: comp.name.clone(),
            })?;
            for area in &comp.areas {
                add(CompingAction::AddCompArea {
                    comp: comp.id,
                    area: Area {
                        start: item.timeline_time(area.start),
                        end: item.timeline_time(area.end),
                        fade_in: area.fade_in / item.rate,
                        fade_out: area.fade_out / item.rate,
                        ..*area
                    },
                })?;
            }
        }
        add(choose(takes.active()))?;
        let mut items: Vec<Item> = self.items.all().iter().filter(|other| other.id != id).cloned().collect();
        for (n, lane) in lanes.iter().enumerate() {
            let new_id = if n == 0 { id } else { new_ids[n - 1] };
            if new_id != id && self.items.get(new_id).is_some() {
                return Err(item::ItemError::ItemExists { id: new_id }.into());
            }
            let (offset, data) = item.content(lane.id);
            items.push(Item {
                id: new_id,
                lane: Some(lane.id),
                offset,
                data: data.clone(),
                // Its rating and marks go with it, under the same lane.
                takes: item.takes.iter().filter(|take| take.lane == lane.id).cloned().collect(),
                ..item.clone()
            });
        }
        let mut next = self.clone();
        next.items = item::Items::from_items(items);
        next.compings.set(Owner::Item(id), Comping::default());
        next.compings.set(track, on_track);
        Ok(next)
    }

    fn implode(&self, ids: &[ItemId]) -> Result<ProjectState, ProjectError> {
        let items: Vec<&Item> = ids
            .iter()
            .map(|id| self.items.get(*id).ok_or(item::ItemError::NoSuchItem { id: *id }))
            .collect::<Result<_, _>>()?;
        let [first, ..] = items[..] else {
            return Err(ProjectRefusal::CantImplode.into());
        };
        let same_place = |other: &&Item| {
            other.track == first.track
                && (other.position - first.position).abs() < 1e-9
                && (other.length - first.length).abs() < 1e-9
                && other.rate == first.rate
        };
        let mut lanes: Vec<LaneId> = items.iter().filter_map(|item| item.lane).collect();
        lanes.sort();
        lanes.dedup();
        if items.len() < 2 || !items.iter().all(same_place) || lanes.len() != items.len() {
            return Err(ProjectRefusal::CantImplode.into());
        }
        let track = Owner::Track(first.track);
        let on_track = self.comping(track);
        // The lanes in the track's order, with their names.
        let mut order: Vec<&comping::Lane> = on_track.lanes().iter().filter(|lane| lanes.contains(&lane.id)).collect();
        order.sort_by_key(|lane| on_track.lane_index(lane.id));
        let mut takes = Comping::default();
        for lane in &order {
            takes = takes.apply(&CompingAction::AddLane {
                lane: (*lane).clone(),
                at: None,
            })?;
        }
        let chosen = match on_track.active() {
            Some(Choice::Lane(lane)) if lanes.contains(&lane) => lane,
            _ => order.first().map(|lane| lane.id).expect("two lanes or more"),
        };
        takes = takes.apply(&CompingAction::PlayLane { lane: chosen })?;
        let mut left = on_track;
        for lane in &lanes {
            left = left.apply(&CompingAction::RemoveLane { id: *lane })?;
        }
        let imploded = Item {
            lane: None,
            takes: items
                .iter()
                .map(|item| {
                    let lane = item.lane.expect("each on a lane");
                    let marks = item.take(lane);
                    Take {
                        rating: marks.and_then(|take| take.rating),
                        markers: marks.map(|take| take.markers.clone()).unwrap_or_default(),
                        ..Take::new(lane, item.offset, item.data.clone())
                    }
                })
                .collect(),
            ..first.clone()
        };
        let mut next = self.clone();
        next.items = item::Items::from_items(
            self.items
                .all()
                .iter()
                .filter(|item| !ids.contains(&item.id))
                .cloned()
                .chain([imploded]),
        );
        next.compings.set(track, left);
        next.compings.set(Owner::Item(first.id), takes);
        Ok(next)
    }
}

/// The comping action that makes `choice` the choice.
fn choose(choice: Option<Choice>) -> CompingAction {
    match choice {
        Some(Choice::Lane(lane)) => CompingAction::PlayLane { lane },
        Some(Choice::Comp(id)) => CompingAction::SetActiveComp { id: Some(id) },
        None => CompingAction::SetActiveComp { id: None },
    }
}

/// The actions that build `comping` for `owner` from nothing: its lanes in
/// order, its comps area by area, its record lane, then its choice.
pub(crate) fn building_actions(owner: Owner, comping: &Comping) -> Vec<LaneAction> {
    let mut actions: Vec<CompingAction> = Vec::new();
    actions.extend(comping.lanes().iter().map(|lane| CompingAction::AddLane {
        lane: lane.clone(),
        at: None,
    }));
    for comp in comping.comps() {
        actions.push(CompingAction::CreateComp {
            id: comp.id,
            name: comp.name.clone(),
        });
        actions.extend(comp.areas.iter().map(|area| CompingAction::AddCompArea { comp: comp.id, area: *area }));
    }
    if comping.record_lane().is_some() {
        actions.push(CompingAction::SetRecordLane {
            lane: comping.record_lane(),
        });
    }
    if !(comping.active().is_none() && comping.comps().is_empty()) {
        actions.push(choose(comping.active()));
    }
    actions.into_iter().map(|action| LaneAction { owner, action }).collect()
}

/// The undo step's name for a comping action.
pub(crate) fn undo_name(action: &CompingAction) -> &'static str {
    match action {
        CompingAction::AddLane { .. } => "Add lane",
        CompingAction::RemoveLane { .. } => "Remove lane",
        CompingAction::RenameLane { .. } => "Rename lane",
        CompingAction::MoveLane { .. } => "Move lane",
        CompingAction::MoveComp { .. } => "Move comp",
        CompingAction::SetRecordLane { .. } => "Record lane",
        CompingAction::PlayLane { .. } | CompingAction::PlayNextLane { .. } => "Choose take",
        CompingAction::CreateComp { .. } => "New comp",
        CompingAction::DuplicateComp { .. } => "Duplicate comp",
        CompingAction::RenameComp { .. } => "Rename comp",
        CompingAction::DeleteComp { .. } => "Delete comp",
        CompingAction::SetActiveComp { .. } => "Choose comp",
        CompingAction::AddCompArea { .. } | CompingAction::CompWholeLane { .. } => "Comp",
        CompingAction::MoveCompAreaEdge { .. } => "Move comp edge",
        CompingAction::SetCompAreaLane { .. } | CompingAction::SwapCompArea { .. } => "Comp from lane",
        CompingAction::SplitCompArea { .. } | CompingAction::JoinCompAreas { .. } => "Edit comp",
        CompingAction::RemoveCompArea { .. } | CompingAction::ClearComp { .. } => "Remove comp area",
        CompingAction::SetCompAreaFades { .. } => "Comp crossfade",
    }
}
