//! Comping, for anything that sits on lanes: a set of **lanes**, the
//! **comps** made from them, and the one **active choice** of what sounds.
//! It knows nothing about what is on a lane: a lane is an id, a name and a
//! place in an order. The same [`Comping`] value is a track's fixed lanes,
//! an item's takes, and later MIDI, automation, lighting cues or charts.
//!
//! - [`Lane`]: a stable [`LaneId`] and a name; the order is the list's.
//!   Indices appear only at a file format's edge (REAPER's `LANENAME`,
//!   `LINKEDLANE`), never here.
//! - [`Comp`]: an id, a name and its [`Area`]s in time order, never
//!   overlapping: each area says "from `start` to `end`, take lane `lane`,
//!   fading in and out over these lengths".
//! - [`Choice`]: what sounds. A lane (it sounds throughout: an item's
//!   active take, or REAPER's playing lane) or a comp (its areas decide,
//!   and outside them nothing sounds). At most one.
//! - [`CompingAction`] and [`Comping::apply`]: everything a person does
//!   when comping, and when each is refused.
//! - [`Comping::segments`]: the resolve: which lane is chosen where.
//! - [`CompHolds`] and [`CompHoldAction`]: what a group's comp holds to,
//!   its main take and the stretches kept as comped (`COMP_KEEP`,
//!   `COMP_MAIN`).
//! - [`CompAnalysisAction`]: the reads that rank takes, survey seams and
//!   propose the best comp; what they propose is done with the actions
//!   above (`COMP_CANDIDATES`, `COMP_SEAMS`, `COMP_BEST`).
//!
//! Times are in whatever the owner counts in (a track's in project
//! seconds, an item's from its own start): comping only compares them.
//!
//! **What a kind of content must do to be compable** (none of it here):
//! 1. say which lane each of its things sits on, by [`LaneId`];
//! 2. cut its things by [`Segment`]s: keep what lies on a segment's lane
//!    inside the segment's range, and make of each segment's fades what a
//!    fade means for it (audio crossfades; MIDI cuts notes at the edge;
//!    automation and lighting interpolate across the fade);
//! 3. flatten: turn a comp's cut pieces into ordinary things on one lane.
//!
//! The old model this replaces: REAPER's `LaneComping` (`daw-proto
//! track/lanes.rs` at `6985ad98f`: `record_lane`, `comp_lane`,
//! `last_comp_lane`, `CompArea {start, end, source_lane, comp_lane,
//! fade_in, fade_out}`), where a comp was a lane and every reference an
//! index; and an item's takes with one active (`item/take.rs`).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A lane. Chosen by whoever adds it, so two people adding at once never
/// pick the same one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct LaneId(pub u64);

/// A comp. Chosen by whoever makes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct CompId(pub u64);

/// One lane.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Lane {
    pub id: LaneId,
    #[serde(default)]
    pub name: String,
}

impl Lane {
    pub fn new(id: LaneId, name: impl Into<String>) -> Lane {
        Lane { id, name: name.into() }
    }
}

/// One stretch of a comp: from `start` up to `end`, `lane` sounds, fading
/// in over `fade_in` and out over `fade_out` (what a fade does is the
/// kind's business).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Area {
    pub start: f64,
    pub end: f64,
    pub lane: LaneId,
    #[serde(default)]
    pub fade_in: f64,
    #[serde(default)]
    pub fade_out: f64,
}

impl Area {
    /// `lane` from `start` to `end`, no fades.
    pub fn new(start: f64, end: f64, lane: LaneId) -> Area {
        Area {
            start,
            end,
            lane,
            fade_in: 0.0,
            fade_out: 0.0,
        }
    }

    pub fn length(&self) -> f64 {
        self.end - self.start
    }

    /// The area with its fades brought to fit: neither negative, and
    /// together no longer than the area (both shortened alike).
    #[must_use]
    pub fn fitted(mut self) -> Area {
        self.fade_in = self.fade_in.max(0.0);
        self.fade_out = self.fade_out.max(0.0);
        let total = self.fade_in + self.fade_out;
        if total > self.length() && total > 0.0 {
            let scale = self.length() / total;
            self.fade_in *= scale;
            // What's left, not a second product: the two products can sum
            // past the length by a rounding (a 3.7 ms area cut by a swipe).
            self.fade_out = (self.length() - self.fade_in).max(0.0);
            // Rounded up, the sum still can, by no more than its last place.
            if self.fade_in + self.fade_out > self.length() {
                self.fade_out = self.fade_out.next_down().max(0.0);
            }
        }
        self
    }
}

/// A comp: its areas in time order, never overlapping.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Comp {
    pub id: CompId,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub areas: Vec<Area>,
}

impl Comp {
    pub fn new(id: CompId, name: impl Into<String>) -> Comp {
        Comp {
            id,
            name: name.into(),
            areas: Vec::new(),
        }
    }

    /// The actions that put these areas, fades and all, in a comp of this
    /// id that has none. An area put beside another crosses with it, so the
    /// fades that aren't alike are set after.
    pub fn laying(&self) -> Vec<CompingAction> {
        let mut laid = Vec::with_capacity(self.areas.len());
        let mut actions: Vec<CompingAction> = Vec::with_capacity(self.areas.len());
        for area in &self.areas {
            swipe_across(&mut laid, *area);
            actions.push(CompingAction::AddCompArea {
                comp: self.id,
                area: *area,
            });
        }
        let differ = laid.iter().zip(&self.areas).zip(0_u32..).filter(|((laid, area), _)| laid != area);
        actions.extend(differ.map(|((_, area), index)| CompingAction::SetCompAreaFades {
            comp: self.id,
            index,
            fade_in: area.fade_in,
            fade_out: area.fade_out,
        }));
        actions
    }

    /// The index of the area `at` is in.
    pub fn area_at(&self, at: f64) -> Option<usize> {
        self.areas.iter().position(|area| (area.start..area.end).contains(&at))
    }
}

/// What sounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    /// One lane, throughout: an item's active take, REAPER's playing lane.
    Lane(LaneId),
    /// A comp's areas; outside them, nothing.
    Comp(CompId),
}

/// Where a chosen lane sounds: from `start` up to `end` (unbounded for a
/// lane chosen throughout), with the area's fades.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment {
    pub start: f64,
    pub end: f64,
    pub lane: LaneId,
    pub fade_in: f64,
    pub fade_out: f64,
}

/// Lanes, comps and the active choice, for one owner.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(from = "Description")]
pub struct Comping {
    /// In order, from the top.
    lanes: Vec<Lane>,
    /// The lane new recordings land on.
    #[serde(default)]
    record: Option<LaneId>,
    /// In the order they were made.
    comps: Vec<Comp>,
    #[serde(default)]
    active: Option<Choice>,
    /// The lane heard instead of the choice, while someone compares. Apart
    /// from the choice, so undoing an edit that made one still can.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    auditioned: Option<LaneId>,
}

#[derive(Deserialize, JsonSchema)]
struct Description {
    #[serde(default)]
    lanes: Vec<Lane>,
    #[serde(default)]
    record: Option<LaneId>,
    #[serde(default)]
    comps: Vec<Comp>,
    #[serde(default)]
    active: Option<Choice>,
    #[serde(default)]
    auditioned: Option<LaneId>,
}

impl From<Description> for Comping {
    fn from(description: Description) -> Comping {
        let mut comping = Comping::from_parts(description.lanes, description.record, description.comps, description.active);
        // One naming a lane that isn't there is cleared, as a choice is.
        comping.audition(description.auditioned.filter(|lane| comping.lane(*lane).is_some()));
        comping
    }
}

/// Imported stacks share slots, even when their comp labels differ.
/// If a mic lacks a slot, match by an unambiguous take name instead.
#[must_use]
pub fn matching_pass(from: &Comping, index: usize, to: &Comping) -> Option<usize> {
    // Fixed backing parts play alongside every pass of a sibling.
    if from.lanes().len() == 1 && to.lanes().len() > 1 {
        return None;
    }
    let lane = from.lanes().get(index)?;
    let same = to.lanes().get(index);
    if from.lanes().len() == to.lanes().len() || same.is_some_and(|other| other.name == lane.name) {
        return same.map(|_| index);
    }
    if lane.name.is_empty() {
        return None;
    }
    let mut matches = to.lanes().iter().enumerate().filter(|(_, other)| other.name == lane.name);
    let (found, _) = matches.next()?;
    matches.next().is_none().then_some(found)
}

impl Comping {
    /// The comping to show and play from whatever a merged document or an
    /// importer holds: a repeated lane or comp id keeps its first; areas
    /// on a lane that isn't there, empty or not a time are dropped; areas
    /// are sorted and where two overlap the later in the list wins over
    /// the part it covers (as a swipe would); fades are fitted; a record
    /// lane or a choice naming nothing is cleared.
    pub fn from_parts(
        lanes: impl IntoIterator<Item = Lane>,
        record: Option<LaneId>,
        comps: impl IntoIterator<Item = Comp>,
        active: Option<Choice>,
    ) -> Comping {
        let mut comping = Comping::default();
        for lane in lanes {
            if comping.lane(lane.id).is_none() {
                comping.lanes.push(lane);
            }
        }
        for comp in comps {
            if comping.comp(comp.id).is_some() {
                continue;
            }
            let mut kept = Comp { areas: Vec::new(), ..comp };
            for area in comp.areas {
                if comping.lane(area.lane).is_some() && check_span(area.start, area.end).is_ok() {
                    swipe(&mut kept.areas, area.fitted());
                }
            }
            comping.comps.push(kept);
        }
        comping.record = record.filter(|lane| comping.lane(*lane).is_some());
        comping.active = active.filter(|choice| comping.has(*choice));
        comping
    }

    /// The lanes, from the top.
    pub fn lanes(&self) -> &[Lane] {
        &self.lanes
    }

    pub fn lane(&self, id: LaneId) -> Option<&Lane> {
        self.lanes.iter().find(|lane| lane.id == id)
    }

    /// Where a lane is, from the top (0 is first).
    pub fn lane_index(&self, id: LaneId) -> Option<usize> {
        self.lanes.iter().position(|lane| lane.id == id)
    }

    pub fn record_lane(&self) -> Option<LaneId> {
        self.record
    }

    pub fn comps(&self) -> &[Comp] {
        &self.comps
    }

    pub fn comp(&self, id: CompId) -> Option<&Comp> {
        self.comps.iter().find(|comp| comp.id == id)
    }

    /// What plays: the lane auditioned, else the choice.
    pub fn active(&self) -> Option<Choice> {
        self.auditioned.map(Choice::Lane).or(self.active)
    }

    /// What's chosen, whatever is auditioned over it.
    pub fn choice(&self) -> Option<Choice> {
        self.active
    }

    /// The lane heard instead of the choice, if one is.
    pub fn auditioned(&self) -> Option<LaneId> {
        self.auditioned
    }

    /// Choose what plays: an audition ends.
    fn choose(&mut self, choice: Option<Choice>) {
        self.active = choice;
        self.auditioned = None;
    }

    /// Hear `lane` instead of the choice; the chosen lane, or none, is the
    /// choice again.
    fn audition(&mut self, lane: Option<LaneId>) {
        self.auditioned = lane.filter(|lane| self.active != Some(Choice::Lane(*lane)));
    }

    /// The active comp, if a comp is what plays.
    pub fn active_comp(&self) -> Option<&Comp> {
        match self.active()? {
            Choice::Comp(id) => self.comp(id),
            Choice::Lane(_) => None,
        }
    }

    /// The comp an edit by hand goes into: the one chosen, whatever is
    /// auditioned over it; behind a lane, the one it was made of by its name
    /// (REAPER's rendered comp). None behind any other lane (a comp flattened
    /// and edited since, a take recorded over it): going back to a comp for
    /// one edit would lose all that's heard. With nothing chosen, the last.
    pub fn comp_to_edit(&self) -> Option<&Comp> {
        let named = |name: &str| self.comps.iter().rfind(|comp| !name.is_empty() && comp.name == name);
        match self.active {
            Some(Choice::Comp(id)) => self.comp(id),
            Some(Choice::Lane(lane)) => self.lane(lane).and_then(|lane| named(&lane.name)),
            None => self.comps.last(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.lanes.is_empty() && self.comps.is_empty()
    }

    /// `base`, if no comp is named it, else the first of `base 2`, `base 3`…
    /// that none is.
    pub fn unused_comp_name(&self, base: &str) -> String {
        let taken = |name: &str| self.comps.iter().any(|comp| comp.name == name);
        if !taken(base) {
            return String::from(base);
        }
        (2u32..)
            .map(|n| alloc::format!("{base} {n}"))
            .find(|name| !taken(name))
            .unwrap_or_default()
    }

    /// The same with no area fading into the next.
    pub fn uncrossed(&self) -> Comping {
        let mut hard = self.clone();
        for area in hard.comps.iter_mut().flat_map(|comp| &mut comp.areas) {
            (area.fade_in, area.fade_out) = (0.0, 0.0);
        }
        hard
    }

    /// Every comp's areas where `to` says the times of their lanes are now,
    /// each by its own lane: where two come to lie over each other the
    /// shorter is heard (a punch in a take), and where two that touched come
    /// apart the earlier goes on to the later. One left with no length goes.
    pub fn retimed(&self, to: impl Fn(LaneId, f64) -> f64) -> Comping {
        let mut moved = self.clone();
        for comp in &mut moved.comps {
            comp.areas = retimed(&comp.areas, &to);
        }
        moved
    }

    /// Whether any comp takes from `lane`.
    pub fn uses(&self, lane: LaneId) -> bool {
        self.comps.iter().any(|comp| comp.areas.iter().any(|area| area.lane == lane))
    }

    fn has(&self, choice: Choice) -> bool {
        match choice {
            Choice::Lane(lane) => self.lane(lane).is_some(),
            Choice::Comp(comp) => self.comp(comp).is_some(),
        }
    }

    /// Which lane is chosen where: the resolve. A lane chosen throughout
    /// is one unbounded segment; a comp is its areas, in time order; no
    /// choice is nothing.
    pub fn segments(&self) -> Vec<Segment> {
        match self.active() {
            None => Vec::new(),
            Some(Choice::Lane(lane)) => alloc::vec![Segment {
                start: f64::NEG_INFINITY,
                end: f64::INFINITY,
                lane,
                fade_in: 0.0,
                fade_out: 0.0,
            }],
            Some(Choice::Comp(id)) => self.comp(id).map_or_else(Vec::new, |comp| {
                comp.areas
                    .iter()
                    .map(|area| Segment {
                        start: area.start,
                        end: area.end,
                        lane: area.lane,
                        fade_in: area.fade_in,
                        fade_out: area.fade_out,
                    })
                    .collect()
            }),
        }
    }

    fn lane_exists(&self, id: LaneId) -> Result<(), CompingError> {
        self.lane(id).map(drop).ok_or(CompingError::NoSuchLane { id })
    }

    fn comp_mut(&mut self, id: CompId) -> Result<&mut Comp, CompingError> {
        self.comps
            .iter_mut()
            .find(|comp| comp.id == id)
            .ok_or(CompingError::NoSuchComp { id })
    }

    fn area_mut(&mut self, comp: CompId, index: u32) -> Result<&mut Area, CompingError> {
        self.comp_mut(comp)?
            .areas
            .get_mut(index as usize)
            .ok_or(CompingError::NoSuchArea { comp, index })
    }

    /// The comping after `action`, or why it's refused.
    pub fn apply(&self, action: &CompingAction) -> Result<Comping, CompingError> {
        let mut next = self.clone();
        match action {
            CompingAction::AddLane { lane, at } => {
                if self.lane(lane.id).is_some() {
                    return Err(CompingError::LaneExists { id: lane.id });
                }
                let at = at.map_or(self.lanes.len(), |at| at as usize);
                if at > self.lanes.len() {
                    return Err(CompingError::OutOfRange {
                        to: at as u32,
                        count: self.lanes.len() as u32,
                    });
                }
                next.lanes.insert(at, lane.clone());
            }
            CompingAction::RemoveLane { id } => {
                self.lane_exists(*id)?;
                // The comps are repaired: what they took from the lane goes.
                next.lanes.retain(|lane| lane.id != *id);
                for comp in &mut next.comps {
                    comp.areas.retain(|area| area.lane != *id);
                }
                if next.record == Some(*id) {
                    next.record = None;
                }
                if next.active == Some(Choice::Lane(*id)) {
                    next.active = None;
                }
                if next.auditioned == Some(*id) {
                    next.auditioned = None;
                }
            }
            CompingAction::RenameLane { id, name } => {
                let at = self.lane_index(*id).ok_or(CompingError::NoSuchLane { id: *id })?;
                next.lanes[at].name.clone_from(name);
            }
            CompingAction::MoveLane { id, to } => {
                let from = self.lane_index(*id).ok_or(CompingError::NoSuchLane { id: *id })?;
                if *to as usize >= self.lanes.len() {
                    return Err(CompingError::OutOfRange {
                        to: *to,
                        count: self.lanes.len() as u32,
                    });
                }
                let lane = next.lanes.remove(from);
                next.lanes.insert(*to as usize, lane);
            }
            CompingAction::SetRecordLane { lane } => {
                if let Some(lane) = lane {
                    self.lane_exists(*lane)?;
                }
                next.record = *lane;
            }
            CompingAction::PlayLane { lane } => {
                self.lane_exists(*lane)?;
                next.choose(Some(Choice::Lane(*lane)));
            }
            CompingAction::AuditionLane { lane } => {
                if let Some(lane) = lane {
                    self.lane_exists(*lane)?;
                }
                next.audition(*lane);
            }
            CompingAction::PlayNextLane { back } => {
                if self.lanes.is_empty() {
                    return Err(CompingError::NoLanes);
                }
                let count = self.lanes.len();
                let at = match self.active() {
                    Some(Choice::Lane(lane)) => self.lane_index(lane),
                    _ => None,
                };
                let next_at = match (at, back) {
                    (None, false) => 0,
                    (None, true) => count - 1,
                    (Some(at), false) => (at + 1) % count,
                    (Some(at), true) => (at + count - 1) % count,
                };
                next.choose(Some(Choice::Lane(self.lanes[next_at].id)));
            }
            CompingAction::CreateComp { id, name } => {
                if self.comp(*id).is_some() {
                    return Err(CompingError::CompExists { id: *id });
                }
                next.comps.push(Comp::new(*id, name.clone()));
                next.choose(Some(Choice::Comp(*id)));
            }
            CompingAction::DuplicateComp { id, new_id, name } => {
                let original = self.comp(*id).ok_or(CompingError::NoSuchComp { id: *id })?;
                if self.comp(*new_id).is_some() {
                    return Err(CompingError::CompExists { id: *new_id });
                }
                next.comps.push(Comp {
                    id: *new_id,
                    name: name.clone(),
                    areas: original.areas.clone(),
                });
                next.choose(Some(Choice::Comp(*new_id)));
            }
            CompingAction::RenameComp { id, name } => next.comp_mut(*id)?.name.clone_from(name),
            CompingAction::MoveComp { id, to } => {
                let from = self
                    .comps
                    .iter()
                    .position(|comp| comp.id == *id)
                    .ok_or(CompingError::NoSuchComp { id: *id })?;
                if *to as usize >= self.comps.len() {
                    return Err(CompingError::OutOfRange {
                        to: *to,
                        count: self.comps.len() as u32,
                    });
                }
                let comp = next.comps.remove(from);
                next.comps.insert(*to as usize, comp);
            }
            CompingAction::DeleteComp { id } => {
                next.comp_mut(*id)?;
                next.comps.retain(|comp| comp.id != *id);
                if next.active == Some(Choice::Comp(*id)) {
                    next.active = None;
                }
            }
            CompingAction::SetActiveComp { id } => {
                if let Some(id) = id {
                    next.comp_mut(*id)?;
                }
                next.choose(id.map(Choice::Comp));
            }
            CompingAction::AddCompArea { comp, area } => {
                self.lane_exists(area.lane)?;
                check_area(area)?;
                swipe_across(&mut next.comp_mut(*comp)?.areas, *area);
            }
            CompingAction::MoveCompAreaEdge { comp, index, edge, to } => {
                check_time(*to)?;
                let areas = &mut next.comp_mut(*comp)?.areas;
                let at = *index as usize;
                let area = *areas.get(at).ok_or(CompingError::NoSuchArea {
                    comp: *comp,
                    index: *index,
                })?;
                let (moved, neighbour) = match edge {
                    Edge::Start => (Area { start: *to, ..area }, at.checked_sub(1)),
                    Edge::End => (Area { end: *to, ..area }, Some(at + 1).filter(|n| *n < areas.len())),
                };
                check_span(moved.start, moved.end)?;
                // A neighbour sharing the edge moves with it; one apart mustn't be crossed.
                if let Some(n) = neighbour {
                    let other = areas[n];
                    let touching = match edge {
                        Edge::Start => other.end == area.start,
                        Edge::End => other.start == area.end,
                    };
                    let other_moved = match edge {
                        Edge::Start if touching => Area { end: *to, ..other },
                        Edge::End if touching => Area { start: *to, ..other },
                        Edge::Start | Edge::End => other,
                    };
                    check_span(other_moved.start, other_moved.end)?;
                    let overlaps = match edge {
                        Edge::Start => other_moved.end > moved.start,
                        Edge::End => other_moved.start < moved.end,
                    };
                    if overlaps {
                        return Err(CompingError::AreasOverlap { comp: *comp });
                    }
                    areas[n] = other_moved.fitted();
                }
                areas[at] = moved.fitted();
                level(areas, at);
            }
            CompingAction::SetCompAreaLane { comp, index, lane } => {
                self.lane_exists(*lane)?;
                next.area_mut(*comp, *index)?.lane = *lane;
            }
            CompingAction::SwapCompArea { comp, index, back } => {
                let lane = next.area_mut(*comp, *index)?.lane;
                let count = self.lanes.len();
                let at = self.lane_index(lane).ok_or(CompingError::NoSuchLane { id: lane })?;
                if count < 2 {
                    return Err(CompingError::NothingToSwapTo {
                        comp: *comp,
                        index: *index,
                    });
                }
                let to = if *back { (at + count - 1) % count } else { (at + 1) % count };
                next.area_mut(*comp, *index)?.lane = self.lanes[to].id;
            }
            CompingAction::SplitCompArea { comp, index, at } => {
                let area = *next.area_mut(*comp, *index)?;
                if !(*at > area.start && *at < area.end) {
                    return Err(CompingError::NotInsideArea { at: *at });
                }
                let first = Area {
                    end: *at,
                    fade_out: 0.0,
                    ..area
                }
                .fitted();
                let second = Area {
                    start: *at,
                    fade_in: 0.0,
                    ..area
                }
                .fitted();
                let areas = &mut next.comp_mut(*comp)?.areas;
                areas[*index as usize] = first;
                areas.insert(*index as usize + 1, second);
            }
            CompingAction::JoinCompAreas { comp, index } => {
                let areas = &mut next.comp_mut(*comp)?.areas;
                let at = *index as usize;
                if at + 1 >= areas.len() {
                    return Err(CompingError::NoSuchArea {
                        comp: *comp,
                        index: index + 1,
                    });
                }
                let (first, second) = (areas[at], areas[at + 1]);
                if first.end != second.start || first.lane != second.lane {
                    return Err(CompingError::CantJoin {
                        comp: *comp,
                        index: *index,
                    });
                }
                areas[at] = Area {
                    end: second.end,
                    fade_out: second.fade_out,
                    ..first
                };
                areas.remove(at + 1);
            }
            CompingAction::RemoveCompArea { comp, index } => {
                next.area_mut(*comp, *index)?;
                next.comp_mut(*comp)?.areas.remove(*index as usize);
            }
            CompingAction::SetCompAreaFades {
                comp,
                index,
                fade_in,
                fade_out,
            } => {
                let area = next.area_mut(*comp, *index)?;
                let faded = Area {
                    fade_in: *fade_in,
                    fade_out: *fade_out,
                    ..*area
                };
                check_fades(&faded)?;
                *area = faded;
            }
            CompingAction::ClearComp { id } => next.comp_mut(*id)?.areas.clear(),
            CompingAction::CompWholeLane { comp, lane, start, end } => {
                self.lane_exists(*lane)?;
                check_span(*start, *end)?;
                next.comp_mut(*comp)?.areas = alloc::vec![Area::new(*start, *end, *lane)];
            }
        }
        Ok(next)
    }
}

/// How far apart the same edge may come on two lanes and still be one edge,
/// s: each mic's pieces are cut a few ms from the others'.
const ONE_EDGE: f64 = 0.02;

fn retimed(was: &[Area], to: &impl Fn(LaneId, f64) -> f64) -> Vec<Area> {
    let touched = |n: usize| was.get(n + 1).is_some_and(|next| next.start == was[n].end);
    let mut now: Vec<(usize, Area)> = was
        .iter()
        .map(|area| Area {
            start: to(area.lane, area.start),
            end: to(area.lane, area.end),
            ..*area
        })
        .enumerate()
        .collect();
    for n in 0..now.len() {
        if touched(n) && (now[n + 1].1.start - now[n].1.end).abs() <= ONE_EDGE {
            now[n].1.end = now[n + 1].1.start;
        }
    }
    now.retain(|(_, area)| check_span(area.start, area.end).is_ok());
    // The shorter over the longer.
    now.sort_by(|(_, a), (_, b)| b.length().total_cmp(&a.length()));
    let mut laid: Vec<(usize, Area)> = Vec::with_capacity(now.len());
    for (n, area) in now {
        // What it cuts fades into it and out of it as its neighbours did.
        let fade_out = n.checked_sub(1).filter(|n| touched(*n)).map_or(area.fade_in, |n| was[n].fade_out);
        let fade_in = if touched(n) { was[n + 1].fade_in } else { area.fade_out };
        let mut left = Vec::with_capacity(laid.len() + 2);
        for (m, old) in laid {
            left.extend(outside(old, &area).into_iter().flatten().map(|part| {
                let part = Area {
                    fade_out: if part.end == area.start { fade_out } else { part.fade_out },
                    fade_in: if part.start == area.end { fade_in } else { part.fade_in },
                    ..part
                };
                (m, part.fitted())
            }));
        }
        left.push((n, area.fitted()));
        laid = left;
    }
    laid.sort_by(|(_, a), (_, b)| a.start.total_cmp(&b.start));
    for at in 1..laid.len() {
        let ((before, earlier), (after, later)) = (laid[at - 1], laid[at]);
        let one = before < after && (before..after).all(touched);
        if one && earlier.end < later.start {
            laid[at - 1].1.end = later.start;
        }
    }
    // The two sides of what moved away from between them are one again.
    laid.dedup_by(|(after, later), (before, earlier)| {
        let one = earlier.end == later.start && earlier.lane == later.lane && before.abs_diff(*after) != 1;
        if one {
            (earlier.end, earlier.fade_out) = (later.end, later.fade_out);
        }
        one
    });
    laid.into_iter().map(|(_, area)| area).collect()
}

/// What is left of `old` before and after `area`, fades fitted.
fn outside(old: Area, area: &Area) -> [Option<Area>; 2] {
    if old.end <= area.start || old.start >= area.end {
        return [Some(old), None];
    }
    let before = (old.start < area.start).then(|| Area { end: area.start, ..old }.fitted());
    let after = (old.end > area.end).then(|| Area { start: area.end, ..old }.fitted());
    [before, after]
}

/// Put `area` into `areas` (in time order, not overlapping), cutting away
/// whatever it covers: a swipe. What's cut keeps the part outside it, its
/// fades fitted to what's left.
fn swipe(areas: &mut Vec<Area>, area: Area) {
    let mut kept: Vec<Area> = Vec::with_capacity(areas.len() + 2);
    for old in areas.drain(..) {
        kept.extend(outside(old, &area).into_iter().flatten());
    }
    kept.push(area);
    kept.sort_by(|a, b| a.start.total_cmp(&b.start));
    *areas = kept;
}

/// [`swipe`] as a hand does it: where `area` fades, what it meets fades just
/// as long, so the two cross; both shorter where one has no room for it.
/// Only for an edit: a comp read back keeps the fades it was written with.
fn swipe_across(areas: &mut Vec<Area>, area: Area) {
    swipe(areas, area);
    let Some(at) = areas.iter().position(|one| one.start == area.start) else {
        return;
    };
    if let Some(before) = at.checked_sub(1).map(|n| &mut areas[n])
        && before.end == area.start
        && area.fade_in > 0.0
    {
        before.fade_out = area.fade_in;
        *before = before.fitted();
    }
    if let Some(after) = areas.get_mut(at + 1)
        && after.start == area.end
        && area.fade_out > 0.0
    {
        after.fade_in = area.fade_out;
        *after = after.fitted();
    }
    level(areas, at);
}

/// Both sides of each seam about the area at `at` that crosses fade as long
/// as the shorter: together they are one take's loudness, never more.
fn level(areas: &mut [Area], at: usize) {
    for n in at.saturating_sub(2)..(at + 2) {
        let Some([one, next]) = areas.get_mut(n..n + 2) else { return };
        if one.end == next.start && one.fade_out > 0.0 && next.fade_in > 0.0 {
            let shorter = one.fade_out.min(next.fade_in);
            (one.fade_out, next.fade_in) = (shorter, shorter);
        }
    }
}

fn check_time(at: f64) -> Result<(), CompingError> {
    if at.is_finite() {
        Ok(())
    } else {
        Err(CompingError::NotATime { at })
    }
}

fn check_span(start: f64, end: f64) -> Result<(), CompingError> {
    check_time(start)?;
    check_time(end)?;
    if end > start {
        Ok(())
    } else {
        Err(CompingError::EmptyArea { start, end })
    }
}

fn check_fades(area: &Area) -> Result<(), CompingError> {
    let ok = area.fade_in >= 0.0 && area.fade_out >= 0.0 && area.fade_in + area.fade_out <= area.length();
    if ok {
        Ok(())
    } else {
        Err(CompingError::FadesDontFit {
            fade_in: area.fade_in,
            fade_out: area.fade_out,
        })
    }
}

fn check_area(area: &Area) -> Result<(), CompingError> {
    check_span(area.start, area.end)?;
    check_fades(area)
}

/// Which end of an area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Edge {
    Start,
    End,
}

/// Everything anyone can do to lanes and comps. As JSON an action is
/// `{"action": "add_comp_area", "comp": 1, "area": {"start": 2, "end": 4, "lane": 7}}`.
///
/// Covers the old Tracks service's `set_lane_count`, `set_lane_name`,
/// `set_lane_play_mask` (one lane: play_lane), `set_comp_areas`,
/// `create_comp`, `set_active_comp`; `TRACK_LANE_STEP` (play_next_lane),
/// `TRACK_COMP_FROM_LANE` (comp_whole_lane), quick-swap (swap_comp_area), `COMP_CHOOSE`/`COMP_KEEP`'s
/// edits (add_comp_area).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum CompingAction {
    /// Add a lane at place `at` (0 is the top; the bottom when not given).
    AddLane {
        lane: Lane,
        #[serde(default)]
        at: Option<u32>,
    },
    /// Remove a lane. Comps lose what they took from it.
    RemoveLane { id: LaneId },
    /// Rename a lane.
    RenameLane { id: LaneId, name: String },
    /// Move a lane to place `to` (0 is the top).
    MoveLane { id: LaneId, to: u32 },
    /// Move a comp to place `to` in the list (0 is first).
    MoveComp { id: CompId, to: u32 },
    /// The lane new recordings land on, or none.
    SetRecordLane {
        #[serde(default)]
        lane: Option<LaneId>,
    },
    /// Let one lane sound throughout: choose a take.
    PlayLane { lane: LaneId },
    /// Hear one lane instead of what's chosen, to compare (none: what's
    /// chosen again). Everyone hears it, but it's no undo step and what was
    /// undone can still be redone. Choosing a lane or a comp ends it.
    AuditionLane {
        #[serde(default)]
        lane: Option<LaneId>,
    },
    /// Choose the next lane down (or, `back`, up), round the end.
    PlayNextLane {
        #[serde(default)]
        back: bool,
    },
    /// Make an empty comp and choose it.
    CreateComp { id: CompId, name: String },
    /// Copy a comp under a new id and name, and choose the copy.
    DuplicateComp { id: CompId, new_id: CompId, name: String },
    /// Rename a comp.
    RenameComp { id: CompId, name: String },
    /// Delete a comp; if it was chosen, nothing is.
    DeleteComp { id: CompId },
    /// Choose a comp, or (none) nothing.
    SetActiveComp {
        #[serde(default)]
        id: Option<CompId>,
    },
    /// Swipe a range on a lane: it replaces whatever the comp had there.
    AddCompArea { comp: CompId, area: Area },
    /// Move an area's start or end; a neighbour sharing that edge moves with it.
    MoveCompAreaEdge { comp: CompId, index: u32, edge: Edge, to: f64 },
    /// Take an area from another lane.
    SetCompAreaLane { comp: CompId, index: u32, lane: LaneId },
    /// Quick-swap: take an area from the next lane down (or, `back`, up),
    /// round the end, its edges and fades kept.
    SwapCompArea {
        comp: CompId,
        index: u32,
        #[serde(default)]
        back: bool,
    },
    /// Cut an area in two at `at`.
    SplitCompArea { comp: CompId, index: u32, at: f64 },
    /// Join area `index` with the next: they must touch and share a lane.
    JoinCompAreas { comp: CompId, index: u32 },
    /// Take area `index` (from 0, in time order) out of a comp: nothing plays there.
    RemoveCompArea { comp: CompId, index: u32 },
    /// Set an area's crossfade lengths.
    SetCompAreaFades {
        comp: CompId,
        index: u32,
        fade_in: f64,
        fade_out: f64,
    },
    /// Take every area out of a comp.
    ClearComp { id: CompId },
    /// Make a comp one lane from `start` to `end` (the owner's extent).
    CompWholeLane { comp: CompId, lane: LaneId, start: f64, end: f64 },
}

/// Why a comping action was refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum CompingError {
    #[error("there's no lane {}", id.0)]
    NoSuchLane { id: LaneId },
    #[error("lane {} already exists", id.0)]
    LaneExists { id: LaneId },
    #[error("there are no lanes to choose from")]
    NoLanes,
    #[error("there's no comp {}", id.0)]
    NoSuchComp { id: CompId },
    #[error("comp {} already exists", id.0)]
    CompExists { id: CompId },
    #[error("comp {} has no area {index}", comp.0)]
    NoSuchArea { comp: CompId, index: u32 },
    #[error("place {to} is past the last of {count}")]
    OutOfRange { to: u32, count: u32 },
    #[error("{at} isn't a time")]
    NotATime { at: f64 },
    #[error("from {start} to {end} is no stretch of time")]
    EmptyArea { start: f64, end: f64 },
    #[error("that would make areas of comp {} overlap", comp.0)]
    AreasOverlap { comp: CompId },
    #[error("fades of {fade_in} and {fade_out} don't fit the area")]
    FadesDontFit { fade_in: f64, fade_out: f64 },
    #[error("{at} isn't inside the area")]
    NotInsideArea { at: f64 },
    #[error("comp {}'s area {index} has no other lane to swap to", comp.0)]
    NothingToSwapTo { comp: CompId, index: u32 },
    #[error("areas {index} and the next of comp {} don't touch on one lane", comp.0)]
    CantJoin { comp: CompId, index: u32 },
}

/// The JSON Schema of [`CompingAction`].
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(CompingAction)
}

mod along;
mod analysis;
mod holds;

pub use self::along::{How, Went};
pub use self::analysis::{
    AUTO_COMP, BestCompChoice, CompAnalysisAction, CompAnalysisAnswer, CompAnalysisError, Hit, Listening, Marks, NextBest, PHRASE_BARS,
    PhraseReason, SeamSurvey, SeamTrim, Stretch, StretchRanking, TRIM_BEFORE_MS, TakeRank, Why, analysis_action_schema,
};
pub use self::holds::{CompHoldAction, CompHoldError, CompHolds, GRAIN, Kept, Take, hold_action_schema};

#[cfg(test)]
mod holds_tests;
#[cfg(test)]
mod tests;
