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
//! - [`ProjectState::comped_across_group`]: a track's comping gesture made
//!   on every track of its edit group, phase-locked.

use alloc::vec::Vec;

use comping::{Area, Choice, Comp, CompId, Comping, CompingAction, Edge, LaneId};
use item::{Item, ItemId, Take};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

use crate::{ProjectAction, ProjectError, ProjectRefusal, ProjectState};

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
        let at = self.list.binary_search_by_key(&owner, |owned| owned.owner).ok()?;
        Some(&self.list[at].comping)
    }

    /// Whether `lane` is one of `owner`'s.
    pub fn has_lane(&self, owner: Owner, lane: LaneId) -> bool {
        self.get(owner).is_some_and(|comping| comping.lane(lane).is_some())
    }

    /// Replace an existing comp without invalidating any item references.
    /// A change to the lane list needs the normal project validity pass.
    pub fn replace_on_same_lanes(&mut self, owner: Owner, comping: Comping) -> bool {
        let Ok(at) = self.list.binary_search_by_key(&owner, |owned| owned.owner) else {
            return false;
        };
        if comping.is_empty() || self.list[at].comping.lanes() != comping.lanes() {
            return false;
        }
        alloc::sync::Arc::make_mut(&mut self.list)[at].comping = comping;
        true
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

/// The same take on a second mic. Different lane numbers are common
/// after separate imports, so accept a unique nonempty name as well.
pub fn matching_lane(takes: &Comping, lane: LaneId, name: &str) -> Option<LaneId> {
    let same = takes.lane(lane).filter(|l| l.name == name).map(|l| l.id);
    let named = || {
        let mut of = takes.lanes().iter().filter(|l| !name.is_empty() && l.name == name);
        of.next().filter(|_| of.next().is_none()).map(|l| l.id)
    };
    same.or_else(named)
}

/// A stretch of a mic's own lane, for the same stretch of another's.
type Piece = (f64, f64, LaneId);

impl ProjectState {
    /// The tracks a comping gesture on `track` is followed on
    /// ([`comped_across_group`](Self::comped_across_group)). A dedicated kit
    /// controls its own takes. An imported amp and DI instead share a
    /// media-edit link and matching named take lanes.
    #[must_use]
    pub fn comped_with(&self, track: TrackId) -> Vec<TrackId> {
        if let Some(group) = self.editing.group_of(track) {
            return group.tracks.iter().map(|t| t.track).filter(|id| *id != track).collect();
        }
        let own = self.comping(Owner::Track(track));
        let lanes = own.lanes();
        self.groups
            .followers(track, group::Family::MediaEdit)
            .into_iter()
            .map(|link| link.track)
            .filter(|id| self.editing.group_of(*id).is_none())
            .filter(|id| {
                let other = self.comping(Owner::Track(*id));
                !lanes.is_empty()
                    && lanes.len() == other.lanes().len()
                    && lanes.iter().zip(other.lanes()).all(|(a, b)| !a.name.is_empty() && a.name == b.name)
            })
            .collect()
    }

    /// Where `other` has what `track` recorded on `lane` from `start` to
    /// `end`: the lanes with the same passes ([`recording::PassId`]),
    /// whatever they're called since. One pass here can be on another lane
    /// there than the next. Where a pass isn't known (an import, an older
    /// recording), the lane `named` for it. A stretch that `other` recorded
    /// nothing of is left out.
    #[must_use]
    pub fn pass_on(
        &self,
        (track, lane): (TrackId, LaneId),
        other: TrackId,
        (start, end): (f64, f64),
        named: Option<LaneId>,
    ) -> Vec<(f64, f64, LaneId)> {
        let there = |track: TrackId, (start, end): (f64, f64)| {
            let on_it = self.items.on(track).filter(|item| item.lane.is_some());
            on_it.filter(move |item| item.position < end && item.end() > start)
        };
        let mut own: Vec<&Item> = there(track, (start, end)).filter(|item| item.lane == Some(lane)).collect();
        own.sort_by(|a, b| a.position.total_cmp(&b.position));
        let theirs = |span: (f64, f64), pass: Option<recording::PassId>| {
            let same = pass.and_then(|pass| there(other, span).find(|item| recording::PassId::of(item) == Some(pass)));
            if let Some(same) = same {
                return same.lane;
            }
            let mut on_named = there(other, span).filter(|item| item.lane == named).peekable();
            on_named.peek()?;
            // The lane of that name was used again, for another pass.
            let another = pass.is_some() && on_named.all(|item| recording::PassId::of(item).is_some());
            named.filter(|_| !another)
        };
        if own.is_empty() {
            return named.map(|lane| (start, end, lane)).into_iter().collect();
        }
        let mut pieces: Vec<Piece> = Vec::new();
        for (n, item) in own.iter().enumerate() {
            // Each up to the next, so what's between them is as it was here.
            let from = if n == 0 { start } else { item.position.max(start) };
            let to = own.get(n + 1).map_or(end, |next| next.position.min(end));
            if to <= from {
                continue;
            }
            let Some(lane) = theirs((from, to), recording::PassId::of(item)) else {
                continue;
            };
            match pieces.last_mut() {
                Some(last) if last.2 == lane && last.1 == from => last.1 = to,
                _ => pieces.push((from, to, lane)),
            }
        }
        pieces
    }

    /// Where `item` is last heard, in seconds: its end on no lane or on the
    /// lane that plays; in a comp, no later than the last of it the comp
    /// takes, with half that area's fade; None for a take nothing plays.
    /// Muted ones count, as anywhere a song's length is asked.
    #[must_use]
    pub fn heard_until(&self, item: &Item) -> Option<f64> {
        let (Some(lane), Some(comping)) = (item.lane, self.compings.get(Owner::Track(item.track))) else {
            return Some(item.end());
        };
        match comping.active()? {
            Choice::Lane(playing) => (playing == lane).then(|| item.end()),
            // In time order and never over each other, so only the ones
            // beside the item are looked at, from its end.
            Choice::Comp(_) => {
                let areas = &comping.active_comp()?.areas;
                areas[..areas.partition_point(|area| area.start < item.end())]
                    .iter()
                    .rev()
                    .take_while(|area| area.end > item.position)
                    .find(|area| area.lane == lane)
                    .map(|area| item.end().min(area.end + area.fade_out / 2.0))
            }
        }
    }

    /// Where the last item heard ends, in seconds; 0 with none. A take left
    /// on a lane that doesn't play is no part of the song: it would end in
    /// minutes of silence for one.
    #[must_use]
    pub fn items_end(&self) -> f64 {
        self.items.all().iter().fold(0.0, |end, item| {
            // Asked while a screen is drawn: only one that could end later
            // is looked up.
            if item.end() <= end {
                return end;
            }
            self.heard_until(item).map_or(end, |heard| heard.max(end))
        })
    }

    /// End every temporary lane comparison when reopening a song.
    /// The chosen comp or take underneath it is unchanged.
    pub fn end_lane_auditions(&self) -> impl Iterator<Item = LaneAction> + '_ {
        self.compings
            .all()
            .iter()
            .filter(|held| held.comping.auditioned().is_some())
            .map(|held| LaneAction {
                owner: held.owner,
                action: CompingAction::AuditionLane { lane: None },
            })
    }

    /// The kits' mics heard as they were recorded for now, to compare with
    /// their edits, each with its recording's lane.
    pub fn compared(&self) -> Vec<(TrackId, LaneId)> {
        let mics = self.editing.groups().iter().flat_map(|kit| &kit.tracks);
        mics.filter_map(|mic| {
            let source = mic.lanes?.source;
            let heard = self.compings.get(Owner::Track(mic.track))?.auditioned();
            (heard == Some(source)).then_some((mic.track, source))
        })
        .collect()
    }

    /// What ends that ([`compared`](Self::compared)): each plays its edit.
    pub fn no_longer_compared(&self) -> Vec<LaneAction> {
        let over = |(track, _)| LaneAction {
            owner: Owner::Track(track),
            action: CompingAction::AuditionLane { lane: None },
        };
        self.compared().into_iter().map(over).collect()
    }

    /// Whether `action` changes how a recording sounds that is on only to
    /// compare its edit with it ([`compared`](Self::compared)): meant for the
    /// edit, which wouldn't have it. An item added is not: a take recorded
    /// meanwhile is kept.
    pub fn changes_compared(&self, action: &ProjectAction) -> bool {
        use item::ItemAction as A;
        let ProjectAction::Item(action) = action else {
            return false;
        };
        let id = action.moves_or_reshapes().or(match action {
            A::RemoveItem { id }
            | A::SetItemMute { id, .. }
            | A::SetItemData { id, .. }
            | A::SetReverse { id, .. }
            | A::SetPitch { id, .. }
            | A::SetPreservePitch { id, .. }
            | A::SetLoopSource { id, .. }
            | A::PlaceItem { id, .. } => Some(*id),
            _ => None,
        });
        let changed = id.and_then(|id| self.items.get(id));
        changed.is_some_and(|item| {
            self.compared()
                .iter()
                .any(|(track, lane)| (item.track, item.lane) == (*track, Some(*lane)))
        })
    }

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

    /// `actions` on track `track`'s comping (one gesture), and the same done
    /// on each other track of the track's edit group that has lanes, in its
    /// comp of the same name ([`followed`]): a swipe is a swipe over what
    /// that track has there, an area taken from another lane or moved at an
    /// edge is its area there, each from its lane of the same id and name,
    /// else its one lane of that name, with the same times and fades. So a
    /// swipe on one mic of a drum kit comps the kit, phase-locked, and what a
    /// track had comped of its own outside the gesture stays. A track with no
    /// comp of that name gets one, the whole comp. A comp the gesture chose
    /// is chosen on each. Not in a group, or the group's other tracks without
    /// lanes: `actions` alone. Lanes, and renaming, moving or deleting a
    /// comp, stay the track's own.
    ///
    /// A comp the gesture makes of the whole lane that plays is, on each
    /// track, made of what that one plays.
    ///
    /// A track without one of the takes (a mic put up later) keeps what it
    /// plays wherever the gesture takes from that one, and follows the rest;
    /// without any of them, it is left alone.
    ///
    /// # Errors
    ///
    /// Whatever refuses `actions` on the track or what follows it on another.
    pub fn comped_across_group(&self, track: TrackId, actions: &[CompingAction]) -> Result<Vec<LaneAction>, ProjectError> {
        let owner = Owner::Track(track);
        let mut out: Vec<LaneAction> = actions
            .iter()
            .map(|action| LaneAction {
                owner,
                action: action.clone(),
            })
            .collect();
        // The track's comping before each action, and after the last.
        let mut steps = alloc::vec![self.comping(owner)];
        let mut project = self.clone();
        for action in &out {
            project = project.apply_lanes(action)?;
            steps.push(project.comping(owner));
        }
        let members = self.comped_with(track);
        if members.is_empty() {
            return Ok(out);
        }
        let after = project.comping(owner);
        let mut touched: Vec<CompId> = actions.iter().filter_map(touched_comp).collect();
        touched.sort_unstable();
        touched.dedup();
        let chooses = actions.iter().any(|action| {
            matches!(
                action,
                CompingAction::SetActiveComp { .. } | CompingAction::CreateComp { .. } | CompingAction::DuplicateComp { .. }
            )
        });
        for member in members {
            let was = self.comping(Owner::Track(member));
            if was.lanes().is_empty() {
                continue;
            }
            // Its own of the same pass; for one not known, its lane of the
            // same id and name, else its one lane of that name.
            let lane_for = |lane: LaneId, span: (f64, f64)| -> Vec<Piece> {
                let name = after.lane(lane).map(|l| l.name.as_str()).unwrap_or_default();
                self.pass_on((track, lane), member, span, matching_lane(&was, lane, name))
            };
            let mut now = was.clone();
            let mut follow = |now: &mut Comping, action: CompingAction| -> Result<(), ProjectError> {
                *now = now.apply(&action)?;
                out.push(LaneAction {
                    owner: Owner::Track(member),
                    action,
                });
                Ok(())
            };
            let mut choice = was.active();
            for id in &touched {
                let Some(comp) = after.comp(*id) else { continue };
                let named = |theirs: &&Comp| theirs.name == comp.name;
                let existing = now
                    .comp(*id)
                    .filter(named)
                    .or_else(|| now.comps().iter().find(named))
                    .map(|theirs| theirs.id);
                let theirs = existing.unwrap_or_else(|| CompId(now.comps().iter().map(|c| c.id.0).max().unwrap_or(0) + 1));
                if existing.is_some() {
                    for (n, action) in actions.iter().enumerate().filter(|(_, action)| touched_comp(action) == Some(*id)) {
                        let (Some(before), Some(after), Some(there)) = (steps[n].comp(*id), steps[n + 1].comp(*id), now.comp(theirs))
                        else {
                            continue;
                        };
                        for same in followed(action, before, after, there, &lane_for).unwrap_or_default() {
                            follow(&mut now, same)?;
                        }
                    }
                } else if let Some((lane, start, end)) = whole_of_what_plays(&steps[0], actions, *id) {
                    // Each its own of what it plays, then the gesture on it.
                    let mut from = actions.iter().filter_map(|action| match action {
                        CompingAction::AddCompArea { comp, area } if comp == id => Some(area),
                        _ => None,
                    });
                    if from.clone().next().is_some() && from.all(|area| lane_for(area.lane, (area.start, area.end)).is_empty()) {
                        continue;
                    }
                    let playing = playing_in(&was, start, end);
                    let playing = if playing.is_empty() {
                        let own = lane_for(lane, (start, end)).into_iter();
                        own.map(|(start, end, lane)| Area::new(start, end, lane)).collect()
                    } else {
                        playing
                    };
                    follow(
                        &mut now,
                        CompingAction::CreateComp {
                            id: theirs,
                            name: comp.name.clone(),
                        },
                    )?;
                    for area in playing {
                        follow(&mut now, CompingAction::AddCompArea { comp: theirs, area })?;
                    }
                    for (n, action) in actions.iter().enumerate().filter(|(_, action)| touched_comp(action) == Some(*id)) {
                        let (Some(before), Some(after), Some(there)) = (steps[n].comp(*id), steps[n + 1].comp(*id), now.comp(theirs))
                        else {
                            continue;
                        };
                        if matches!(action, CompingAction::CompWholeLane { .. }) {
                            continue;
                        }
                        for same in followed(action, before, after, there, &lane_for).unwrap_or_default() {
                            follow(&mut now, same)?;
                        }
                    }
                } else {
                    let mut lacks = 0;
                    let mut areas = Vec::new();
                    for area in &comp.areas {
                        let own = in_pieces(area, &lane_for);
                        if own.is_empty() {
                            lacks += 1;
                            areas.extend(playing_in(&was, area.start, area.end));
                        } else {
                            areas.extend(own);
                        }
                    }
                    // Without the take, and playing the rest as it is.
                    let is_as_it_was = matches!(was.active(), Some(Choice::Lane(lane)) if areas.iter().all(|area| area.lane == lane));
                    if lacks > 0 && (lacks == comp.areas.len() || is_as_it_was) {
                        continue;
                    }
                    follow(
                        &mut now,
                        CompingAction::CreateComp {
                            id: theirs,
                            name: comp.name.clone(),
                        },
                    )?;
                    for area in areas {
                        follow(&mut now, CompingAction::AddCompArea { comp: theirs, area })?;
                    }
                }
                if after.active() == Some(Choice::Comp(*id)) && (chooses || existing.is_none()) {
                    choice = Some(Choice::Comp(theirs));
                }
            }
            if chooses && after.active().is_none() {
                choice = None;
            }
            if now.active() != choice {
                follow(&mut now, choose(choice))?;
            }
        }
        Ok(out)
    }

    /// The project after a lane action.
    pub(crate) fn apply_lanes(&self, action: &LaneAction) -> Result<ProjectState, ProjectError> {
        self.apply_lane_in(action, &[])
    }

    pub(crate) fn apply_lane_in(&self, action: &LaneAction, batch: &[crate::ProjectAction]) -> Result<ProjectState, ProjectError> {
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
        let track = match owner {
            Owner::Track(track) => Some(track),
            Owner::Item(id) => next.items.get(id).map(|i| i.track),
        };
        // Setup chooses EDIT before it places its audio and records the lane
        // pair. This is the same performance, never a switch to a silent take.
        let setting_up = matches!((owner, &action.action),
            (Owner::Track(track), CompingAction::PlayLane { lane }) if batch.iter().any(|step|
                matches!(step, crate::ProjectAction::Editing(editing::EditingAction::SetTrackLanes {
                    track: other, lanes: Some(pair), ..
                }) if track == *other && pair.edit == *lane)));
        // COMP includes crossfade handles. Auditioning it must not import
        // strokes that lie in a handle just outside the chosen passage.
        let comparing = match (owner, self.compings.get(owner).and_then(|c| c.active()), &action.action) {
            (Owner::Track(track), Some(comping::Choice::Lane(from)), CompingAction::PlayLane { lane }) => self
                .editing
                .group_of(track)
                .and_then(|group| group.tracks.iter().find(|t| t.track == track))
                .and_then(|t| t.lanes)
                .is_some_and(|pair| {
                    let both = [pair.edit, pair.source];
                    both.contains(&from) && both.contains(lane)
                }),
            _ => false,
        };
        if let Some(track) = track
            && !setting_up
            && !comparing
        {
            next.editing
                .select_pass(track, &next.items, next.compings.get(Owner::Track(track)), |id| {
                    next.compings.get(Owner::Item(id))
                });
        }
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
        let on_track = self.comping(track);
        let was = on_track.choice();
        let mut onto = Onto {
            comping: on_track,
            lanes: Vec::with_capacity(lanes.len()),
        };
        for lane in lanes {
            let taken = self
                .items
                .on(item.track)
                .any(|other| other.id != id && other.lane == Some(lane.id) && other.position < item.end() && other.end() > item.position);
            onto.lane(lane, taken)?;
        }
        // Its comps in content seconds become the track's on the timeline.
        let mut heard = Heard::Nothing;
        if let Some(Choice::Lane(lane)) = takes.active() {
            heard = Heard::Lane(onto.of(lane));
        }
        for comp in takes.comps() {
            let areas = comp.areas.iter().map(|area| Area {
                lane: onto.of(area.lane),
                ..area_on_timeline(item, area)
            });
            let areas: Vec<Area> = areas.collect();
            let made = onto.comp(comp, &areas)?;
            if takes.active() == Some(Choice::Comp(comp.id)) {
                heard = Heard::Comp(made, areas);
            }
        }
        let lane_of = onto.lanes.clone();
        let on_lane = |id: LaneId| {
            lane_of
                .iter()
                .find_map(|(theirs, ours)| (*theirs == id).then_some(*ours))
                .unwrap_or(id)
        };
        let on_track = match was {
            // Nothing chosen on the track: the item's choice is the track's.
            None => onto.comping.apply(&choose(heard.choice()))?,
            // A comp made is chosen: the track's own choice first.
            Some(was) => self.heard_among(item, was, &heard, onto.comping.apply(&choose(Some(was)))?, &lane_of)?,
        };
        let mut items: Vec<Item> = self.items.all().iter().filter(|other| other.id != id).cloned().collect();
        for (n, lane) in lanes.iter().enumerate() {
            let new_id = if n == 0 { id } else { new_ids[n - 1] };
            if new_id != id && self.items.get(new_id).is_some() {
                return Err(item::ItemError::ItemExists { id: new_id }.into());
            }
            let (offset, data) = item.content(lane.id);
            items.push(Item {
                id: new_id,
                lane: Some(on_lane(lane.id)),
                offset,
                data: data.clone(),
                // Its rating and marks go with it, under the same lane.
                takes: item
                    .takes
                    .iter()
                    .filter(|take| take.lane == lane.id)
                    .map(|take| Take {
                        lane: on_lane(take.lane),
                        ..take.clone()
                    })
                    .collect(),
                ..item.clone()
            });
        }
        let mut next = self.clone();
        next.items = item::Items::from_items(items);
        next.compings.set(Owner::Item(id), Comping::default());
        next.compings.set(track, on_track);
        Ok(next)
    }

    /// `on_track`, which plays its choice (`was`), hearing what `item` did
    /// (`heard`) where the item sounds, and everywhere else what it did: in
    /// that comp, or in one made of what plays of that lane. Over another
    /// item that sounds there, the item's alone is heard: a track plays one
    /// lane at a time. `onto`: the lanes the item's takes are on now.
    fn heard_among(
        &self,
        item: &Item,
        was: Choice,
        heard: &Heard,
        on_track: Comping,
        onto: &[(LaneId, LaneId)],
    ) -> Result<Comping, ProjectError> {
        let (from, to) = (item.position, item.end());
        let (mut next, comp) = match was {
            Choice::Lane(lane) if matches!(heard, Heard::Lane(own) if *own == lane) => return Ok(on_track),
            Choice::Comp(comp) => (on_track, comp),
            Choice::Lane(lane) => {
                let id = unused_comp(&on_track);
                let name = on_track.unused_comp_name("Comp");
                let mut next = on_track.apply(&CompingAction::CreateComp { id, name })?;
                let mut spans: Vec<(f64, f64)> = self
                    .items
                    .on(item.track)
                    .filter(|other| other.lane == Some(lane))
                    .map(|other| (other.position, other.end()))
                    .collect();
                spans.sort_by(|a, b| a.0.total_cmp(&b.0));
                let mut areas: Vec<Area> = Vec::new();
                for (start, end) in spans {
                    match areas.last_mut() {
                        Some(last) if start <= last.end => last.end = last.end.max(end),
                        _ => areas.push(Area::new(start, end, lane)),
                    }
                }
                for area in areas {
                    next = next.apply(&CompingAction::AddCompArea { comp: id, area })?;
                }
                (next.apply(&CompingAction::SetActiveComp { id: Some(id) })?, id)
            }
        };
        // An area on a lane the item's takes are on now, silent there till
        // now: it isn't to play one of them.
        let base = next.comp(comp).map(|comp| comp.areas.clone()).unwrap_or_default();
        for area in base.iter().filter(|area| onto.iter().any(|(_, ours)| *ours == area.lane)) {
            let Some(there) = clipped(area, from, to) else { continue };
            let cut = Area::new(there.start, there.end, area.lane);
            next = next.apply(&CompingAction::AddCompArea { comp, area: cut })?;
            if let Some(index) = place_of(&next, comp, &cut) {
                next = next.apply(&CompingAction::RemoveCompArea { comp, index })?;
            }
        }
        let areas = heard.areas(from, to);
        for area in &areas {
            next = next.apply(&CompingAction::AddCompArea { comp, area: *area })?;
        }
        // One laid beside another crosses with it: each fades as it did.
        for area in &areas {
            if let Some(index) = place_of(&next, comp, area) {
                let (fade_in, fade_out) = (area.fade_in, area.fade_out);
                next = next.apply(&CompingAction::SetCompAreaFades {
                    comp,
                    index,
                    fade_in,
                    fade_out,
                })?;
            }
        }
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
        let chosen = match on_track.choice() {
            Some(Choice::Lane(lane)) if lanes.contains(&lane) => lane,
            _ => order.first().map(|lane| lane.id).expect("two lanes or more"),
        };
        takes = takes.apply(&CompingAction::PlayLane { lane: chosen })?;
        // Comped across the lanes, it's the same comp of its takes.
        if let Some(Choice::Comp(playing)) = on_track.choice()
            && let Some(playing) = on_track.comp(playing)
        {
            let (from, to) = (first.position, first.end());
            let ours = playing.areas.iter().filter(|area| lanes.contains(&area.lane));
            let areas: Vec<Area> = ours
                .filter_map(|area| clipped(area, from, to))
                .map(|area| area_in_content(first, &area))
                .collect();
            let comp = Comp {
                areas,
                ..Comp::new(playing.id, playing.name.clone())
            };
            takes = made(&takes, &comp)?;
        }
        let mut left = on_track;
        // A lane something else of the track is on stays.
        let used = |lane: LaneId| {
            self.items
                .on(first.track)
                .any(|item| item.lane == Some(lane) && !ids.contains(&item.id))
        };
        for lane in lanes.iter().filter(|lane| !used(**lane)) {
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

/// Of `actions` that make the comp `id`, the lane that played before them
/// laid whole in it, from where to where: a comp started from what plays.
fn whole_of_what_plays(was: &Comping, actions: &[CompingAction], id: CompId) -> Option<(LaneId, f64, f64)> {
    if was.comp(id).is_some() {
        return None;
    }
    actions.iter().find_map(|action| match action {
        CompingAction::CompWholeLane { comp, lane, start, end } if *comp == id && was.choice() == Some(Choice::Lane(*lane)) => {
            Some((*lane, *start, *end))
        }
        _ => None,
    })
}

/// What `comping`'s choice plays from `start` to `end`, as areas of a comp.
fn playing_in(comping: &Comping, start: f64, end: f64) -> Vec<Area> {
    let chosen = comping.apply(&CompingAction::AuditionLane { lane: None });
    chosen
        .as_ref()
        .unwrap_or(comping)
        .segments()
        .into_iter()
        .map(|segment| Area {
            start: segment.start.max(start),
            end: segment.end.min(end),
            lane: segment.lane,
            fade_in: if segment.start >= start { segment.fade_in } else { 0.0 },
            fade_out: if segment.end <= end { segment.fade_out } else { 0.0 },
        })
        .filter(|area| area.start < area.end)
        .collect()
}

/// The takes' lanes and comps put on a track that may have its own.
struct Onto {
    comping: Comping,
    /// Each lane of the takes, and the track's it became.
    lanes: Vec<(LaneId, LaneId)>,
}

impl Onto {
    /// The track's lane for the takes' `id`.
    fn of(&self, id: LaneId) -> LaneId {
        let found = self.lanes.iter().find(|(theirs, _)| *theirs == id);
        found.map_or(id, |(_, ours)| *ours)
    }

    /// A lane for the takes' `lane`: the track's own of that name and id when
    /// nothing is on it there (another item exploded before), else a new one.
    fn lane(&mut self, lane: &comping::Lane, taken: bool) -> Result<(), ProjectError> {
        let ours = self.lanes.iter().any(|(_, ours)| *ours == lane.id);
        let id = match self.comping.lane(lane.id) {
            Some(same) if !taken && !ours && same.name == lane.name => {
                self.lanes.push((lane.id, lane.id));
                return Ok(());
            }
            Some(_) => {
                let known = self.comping.lanes().iter().map(|lane| lane.id);
                LaneId(known.chain([lane.id]).map(|id| id.0).max().unwrap_or(0) + 1)
            }
            None => lane.id,
        };
        let added = comping::Lane { id, ..lane.clone() };
        self.comping = self.comping.apply(&CompingAction::AddLane { lane: added, at: None })?;
        self.lanes.push((lane.id, id));
        Ok(())
    }

    /// The takes' `comp` on the track, made of `areas`: its id there.
    fn comp(&mut self, comp: &Comp, areas: &[Area]) -> Result<CompId, ProjectError> {
        let (id, name) = match self.comping.comp(comp.id) {
            Some(_) => (unused_comp(&self.comping), self.comping.unused_comp_name(&comp.name)),
            None => (comp.id, comp.name.clone()),
        };
        let comp = Comp {
            areas: areas.to_vec(),
            ..Comp::new(id, name)
        };
        self.comping = made(&self.comping, &comp)?;
        Ok(id)
    }
}

/// What an item with takes sounds, in the track's lanes.
enum Heard {
    Nothing,
    Lane(LaneId),
    /// The comp it became, and its areas on the timeline.
    Comp(CompId, Vec<Area>),
}

impl Heard {
    fn choice(&self) -> Option<Choice> {
        match self {
            Heard::Nothing => None,
            Heard::Lane(lane) => Some(Choice::Lane(*lane)),
            Heard::Comp(comp, _) => Some(Choice::Comp(*comp)),
        }
    }

    /// Its areas from `from` to `to`.
    fn areas(&self, from: f64, to: f64) -> Vec<Area> {
        match self {
            Heard::Nothing => Vec::new(),
            Heard::Lane(lane) => alloc::vec![Area::new(from, to, *lane)],
            Heard::Comp(_, areas) => areas.iter().filter_map(|area| clipped(area, from, to)).collect(),
        }
    }
}

/// An id no comp of `comping` has.
fn unused_comp(comping: &Comping) -> CompId {
    CompId(comping.comps().iter().map(|comp| comp.id.0).max().unwrap_or(0) + 1)
}

/// `comping` with `comp` made in it, and chosen.
fn made(comping: &Comping, comp: &Comp) -> Result<Comping, ProjectError> {
    let create = CompingAction::CreateComp {
        id: comp.id,
        name: comp.name.clone(),
    };
    let mut next = comping.apply(&create)?;
    for action in comp.laying() {
        next = next.apply(&action)?;
    }
    Ok(next)
}

/// Where in `comp` the area with `area`'s times is.
fn place_of(comping: &Comping, comp: CompId, area: &Area) -> Option<u32> {
    let areas = &comping.comp(comp)?.areas;
    let at = areas.iter().position(|own| own.start == area.start && own.end == area.end)?;
    u32::try_from(at).ok()
}

/// What of `area` is from `from` to `to`, with no fade at an end cut off it.
fn clipped(area: &Area, from: f64, to: f64) -> Option<Area> {
    let (start, end) = (area.start.max(from), area.end.min(to));
    if end <= start {
        return None;
    }
    let area = Area {
        start,
        end,
        fade_in: if area.start < from { 0.0 } else { area.fade_in },
        fade_out: if area.end > to { 0.0 } else { area.fade_out },
        ..*area
    };
    Some(area.fitted())
}

/// An area of `item`'s takes, in content seconds, on the timeline.
fn area_on_timeline(item: &Item, area: &Area) -> Area {
    let (start, end) = item.timeline_span(area.start, area.end);
    // Backwards, its end is heard first.
    let (first, last) = if item.backwards() {
        (area.fade_out, area.fade_in)
    } else {
        (area.fade_in, area.fade_out)
    };
    Area {
        start,
        end,
        fade_in: first / item.rate,
        fade_out: last / item.rate,
        ..*area
    }
    // Rounded on the way, its fades must still fit it.
    .fitted()
}

/// [`area_on_timeline`] the other way.
fn area_in_content(item: &Item, area: &Area) -> Area {
    let (a, b) = (item.content_time(area.start), item.content_time(area.end));
    let (fade_in, fade_out) = if item.backwards() {
        (area.fade_out, area.fade_in)
    } else {
        (area.fade_in, area.fade_out)
    };
    Area {
        start: a.min(b),
        end: a.max(b),
        fade_in: fade_in * item.rate,
        fade_out: fade_out * item.rate,
        ..*area
    }
    .fitted()
}

/// The comping action that makes `choice` the choice.
fn choose(choice: Option<Choice>) -> CompingAction {
    match choice {
        Some(Choice::Lane(lane)) => CompingAction::PlayLane { lane },
        Some(Choice::Comp(id)) => CompingAction::SetActiveComp { id: Some(id) },
        None => CompingAction::SetActiveComp { id: None },
    }
}

/// `area` on the lanes another track has its passes on.
fn in_pieces(area: &Area, lane_for: &dyn Fn(LaneId, (f64, f64)) -> Vec<Piece>) -> Vec<Area> {
    let pieces = lane_for(area.lane, (area.start, area.end)).into_iter();
    pieces
        .map(|(start, end, lane)| Area { start, end, lane, ..*area }.fitted())
        .collect()
}

/// What `action` on a comp that went from `before` to `after` comes to on
/// `theirs`, the same comp of another track of the group: a swipe swiped
/// over whatever they have; an area named by its place in `before` found by
/// its times, since their areas can differ. Where they have no area with
/// those times, one taken from another lane or taken out is that stretch of
/// theirs, and an edge, a cut, a join or a fade is nothing of theirs. None
/// when it takes from a lane `lane_for` knows none of theirs for.
fn followed(
    action: &CompingAction,
    before: &Comp,
    after: &Comp,
    theirs: &Comp,
    lane_for: &dyn Fn(LaneId, (f64, f64)) -> Vec<Piece>,
) -> Option<Vec<CompingAction>> {
    use CompingAction as C;
    let comp = theirs.id;
    let place = |is: &dyn Fn(&Area) -> bool| theirs.areas.iter().position(is).and_then(|at| u32::try_from(at).ok());
    let area = |of: &Comp, index: u32| of.areas.get(index as usize).copied();
    let same_times = |area: Area| place(&|own| own.start == area.start && own.end == area.end);
    let one = |action: Option<C>| action.into_iter().collect::<Vec<C>>();
    let swiped = |over: Area| {
        let areas = in_pieces(&over, lane_for);
        let each = areas.into_iter().map(|area| C::AddCompArea { comp, area });
        Some(each.collect::<Vec<C>>()).filter(|each| !each.is_empty())
    };
    Some(match *action {
        C::AddCompArea { area, .. } => swiped(area)?,
        C::CompWholeLane { lane, start, end, .. } => match lane_for(lane, (start, end))[..] {
            [(from, to, lane)] if (from, to) == (start, end) => alloc::vec![C::CompWholeLane { comp, lane, start, end }],
            _ => swiped(Area::new(start, end, lane))?,
        },
        C::ClearComp { .. } => alloc::vec![C::ClearComp { id: comp }],
        C::SetCompAreaLane { index, .. } | C::SwapCompArea { index, .. } => match area(after, index) {
            Some(taken) => match (same_times(taken), &lane_for(taken.lane, (taken.start, taken.end))[..]) {
                (Some(index), &[(start, end, lane)]) if (start, end) == (taken.start, taken.end) => {
                    alloc::vec![C::SetCompAreaLane { comp, index, lane }]
                }
                _ => swiped(taken)?,
            },
            None => Vec::new(),
        },
        C::RemoveCompArea { index, .. } => match area(before, index) {
            Some(gone) => match same_times(gone) {
                Some(index) => alloc::vec![C::RemoveCompArea { comp, index }],
                // Swiped over, then that taken out: their stretch, cut clean.
                None => {
                    let at = theirs.areas.iter().filter(|own| own.start < gone.start).count();
                    // Any lane does: it is only there to be taken out.
                    let lane = theirs.areas.first().map(|own| own.lane)?;
                    let over = C::AddCompArea {
                        comp,
                        area: Area::new(gone.start, gone.end, lane),
                    };
                    u32::try_from(at)
                        .map(|index| alloc::vec![over, C::RemoveCompArea { comp, index }])
                        .unwrap_or_default()
                }
            },
            None => Vec::new(),
        },
        C::MoveCompAreaEdge { index, edge, to, .. } => one(area(before, index).and_then(|moved| {
            let index = place(&|own| match edge {
                Edge::Start => own.start == moved.start,
                Edge::End => own.end == moved.end,
            })?;
            Some(C::MoveCompAreaEdge { comp, index, edge, to })
        })),
        C::SplitCompArea { at, .. } => one(place(&|own| at > own.start && at < own.end).map(|index| C::SplitCompArea { comp, index, at })),
        C::JoinCompAreas { index, .. } => one(area(before, index).and_then(|first| {
            let index = place(&|own| own.end == first.end)?;
            let (own, next) = (area(theirs, index)?, area(theirs, index + 1)?);
            (own.end == next.start && own.lane == next.lane).then_some(C::JoinCompAreas { comp, index })
        })),
        C::SetCompAreaFades {
            index, fade_in, fade_out, ..
        } => one(area(before, index).and_then(same_times).map(|index| C::SetCompAreaFades {
            comp,
            index,
            fade_in,
            fade_out,
        })),
        _ => Vec::new(),
    })
}

/// The comp an action changes or makes, if any.
fn touched_comp(action: &CompingAction) -> Option<CompId> {
    use CompingAction as C;
    match *action {
        C::CreateComp { id, .. } | C::ClearComp { id } => Some(id),
        C::DuplicateComp { new_id, .. } => Some(new_id),
        C::SetActiveComp { id } => id,
        C::AddCompArea { comp, .. }
        | C::MoveCompAreaEdge { comp, .. }
        | C::SetCompAreaLane { comp, .. }
        | C::SwapCompArea { comp, .. }
        | C::SplitCompArea { comp, .. }
        | C::JoinCompAreas { comp, .. }
        | C::RemoveCompArea { comp, .. }
        | C::SetCompAreaFades { comp, .. }
        | C::CompWholeLane { comp, .. } => Some(comp),
        _ => None,
    }
}

/// The actions that build `comping` for `owner` from nothing: its lanes in
/// order, its comps area by area, its record lane, its choice, then the lane
/// auditioned over it.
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
        actions.extend(comp.laying());
    }
    if comping.record_lane().is_some() {
        actions.push(CompingAction::SetRecordLane {
            lane: comping.record_lane(),
        });
    }
    if !(comping.choice().is_none() && comping.comps().is_empty()) {
        actions.push(choose(comping.choice()));
    }
    if let Some(lane) = comping.auditioned() {
        actions.push(CompingAction::AuditionLane { lane: Some(lane) });
    }
    actions.into_iter().map(|action| LaneAction { owner, action }).collect()
}

/// The undo step's name for a comping action; none for one that is no step.
pub(crate) fn undo_name(action: &CompingAction) -> Option<&'static str> {
    Some(match action {
        CompingAction::AuditionLane { .. } => return None,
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
    })
}
