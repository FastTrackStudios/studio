//! The song's structure changed by moving the song, never splicing it.
//!
//! A section is a region on the sections' ruler lane ([`SECTIONS_LANE`]).
//! Inserting, removing, growing, shrinking or moving one is [`plan`]ned as
//! one batch of the project's own actions (one `execute_all`, one undo
//! step), by the owner's rules (`docs/apps.md`, "Structure changes move
//! the song, never splice it"):
//!
//! - items move whole, never cut: an item belongs to the section it
//!   starts in, and everything starting at or after a changed point moves
//!   by the time inserted there (or back by the time taken out);
//! - automation points, markers, the other regions and the tempo map's
//!   changes move the same way; an inserted section takes the tempo and
//!   meter in force where it goes;
//! - an item that crosses a changed boundary isn't cut and doesn't move,
//!   and one that starts in a span taken out stays where it is: each is
//!   listed in [`Planned::needs_a_look`], for the owner to act on;
//! - an edit group's recordings, the slices cut from them and the hits
//!   found in them go as one, or stay as one: a slice goes where the
//!   recording it was cut from goes, never by where it starts itself. The
//!   comps go along with their takes;
//! - moving a section reorders the song: its span, with everything that
//!   starts in it, goes to its new place and what lay between closes up.
//!
//! Region ids are kept; only an inserted section's region is new.
//!
//! Not moved: track marks, points of interest, automation items, and the
//! envelopes of an item or a take (their times count from the item, so
//! they go with it).

pub mod contents;
mod edges;
mod kits;
mod layout;

use automation::{AutomationAction, Carried, Envelope, EnvelopeTime, Held, PointId};
use item::{Item, ItemAction, ItemId};
use item_editing::Landed;
use marker::{MarkId, MarkerAction, Region};
use parameters::Holder;
use project::{ProjectAction, ProjectState};
use std::collections::BTreeSet;
use tempo_map::{SAME_TIME, TempoAction, TempoMap};
use time::{Beats, Seconds};
use timebase::Timebase;

use self::{
    kits::Kits,
    layout::{Inserted, Layout},
};

/// The ruler lane the song's sections are on (`chart_apply::SECTIONS_LANE`,
/// old `CoreLane::Sections`).
pub const SECTIONS_LANE: u32 = 1;

/// How far before a section's end its last bar's tempo and meter are read.
const JUST_BEFORE: f64 = 1e-6;

/// One change to the song's structure, sections named by their region id.
#[derive(Debug, Clone, PartialEq)]
pub enum StructureEdit {
    /// A new section of `bars` bars inserted before `before` (None: at the end), named `name`.
    Insert { before: Option<MarkId>, name: String, bars: u32 },
    /// The section's region gone and its time closed up.
    Remove { region: MarkId },
    /// The section `bars` bars longer (negative: shorter): new bars put
    /// before its bar `at` (from 0), or bars taken out from bar `at` on;
    /// `None`: at its end.
    Resize { region: MarkId, bars: i32, at: Option<u32> },
    /// The section moved to before `before` (None: to the end).
    Move { region: MarkId, before: Option<MarkId> },
}

/// A structure edit as the song's actions.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Planned {
    /// One batch: applied in one `execute_all`, one undo step.
    pub actions: Vec<ProjectAction>,
    /// The items left where they were, and why.
    pub needs_a_look: Vec<NeedsALook>,
    /// The inserted section's region.
    pub region: Option<MarkId>,
}

/// An item the edit didn't move, for the owner to act on.
#[derive(Debug, Clone, PartialEq)]
pub struct NeedsALook {
    pub item: ItemId,
    /// "crosses the start of Chorus 2".
    pub why: String,
}

/// Why a structure edit is refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum StructureError {
    #[error("region {} isn't one of the song's sections", region.0)]
    NotASection { region: MarkId },
    #[error("a new section needs at least one bar")]
    NoBars,
    #[error("section {} has fewer than {} bars to take away", region.0, bars.unsigned_abs() + 1)]
    NoBarsLeft { region: MarkId, bars: i32 },
    #[error("section {} has {bars_in_section} bars: bar {bar} with {bars} more or fewer isn't in it", region.0)]
    NoSuchBar {
        region: MarkId,
        bar: u32,
        bars: i32,
        bars_in_section: u32,
    },
    #[error("section {} can't be moved before itself", region.0)]
    BeforeItself { region: MarkId },
    #[error("mark id {} is taken", id.0)]
    IdTaken { id: MarkId },
}

/// `edit` as one batch of `project`'s actions. `fresh` gives an inserted
/// section's region id.
pub fn plan(project: &ProjectState, edit: &StructureEdit, fresh: &mut dyn FnMut() -> u64) -> Result<Planned, StructureError> {
    let sections = Sections::of(project);
    let (layout, added) = match edit {
        StructureEdit::Insert { before, name, bars } => {
            let (layout, region) = inserting(&project.tempo, &sections, *before, name, *bars)?;
            let id = MarkId(fresh());
            if project.marks.region(id).is_some() || project.marks.marker(id).is_some() {
                return Err(StructureError::IdTaken { id });
            }
            (layout, Some(Region { id, ..region }))
        }
        StructureEdit::Remove { region } => {
            let region = sections.get(*region)?;
            let layout = Layout::removing(
                region.start,
                region.end,
                format!("runs into {}, which is removed", called(region)),
                format!("starts in {}, which is removed", called(region)),
            );
            (layout, None)
        }
        StructureEdit::Resize { region, bars, at } => {
            let region = sections.get(*region)?;
            let layout = match at {
                None => resizing(&project.tempo, region, *bars)?,
                Some(bar) => resizing_at(&project.tempo, region, *bars, *bar)?,
            };
            (layout, None)
        }
        StructureEdit::Move { region, before } => match moving(&sections, *region, *before)? {
            Some(layout) => (layout, None),
            None => return Ok(Planned::default()),
        },
    };
    Ok(laid_out(project, &layout, added))
}

/// The song's sections, in time order.
struct Sections<'a>(Vec<&'a Region>);

impl<'a> Sections<'a> {
    fn of(project: &'a ProjectState) -> Sections<'a> {
        let mut sections: Vec<&Region> = project
            .marks
            .regions()
            .iter()
            .filter(|region| region.lane == Some(SECTIONS_LANE))
            .collect();
        sections.sort_by(|a, b| a.start.total_cmp(&b.start));
        Sections(sections)
    }

    fn get(&self, region: MarkId) -> Result<&'a Region, StructureError> {
        self.0
            .iter()
            .copied()
            .find(|section| section.id == region)
            .ok_or(StructureError::NotASection { region })
    }

    /// Where a section put before `before` starts, and what that boundary
    /// is called: `before`'s start, or the last section's end.
    fn before(&self, before: Option<MarkId>) -> Result<(f64, String), StructureError> {
        match before {
            Some(region) => {
                let region = self.get(region)?;
                Ok((region.start, format!("the start of {}", called(region))))
            }
            None => Ok(match self.0.iter().max_by(|a, b| a.end.total_cmp(&b.end)) {
                Some(last) => (last.end, format!("the end of {}", called(last))),
                None => (0.0, "the start of the song".into()),
            }),
        }
    }
}

/// What a section is called in a note.
fn called(region: &Region) -> String {
    if region.name.is_empty() {
        format!("section {}", region.id.0)
    } else {
        region.name.clone()
    }
}

/// `bars` bars of `name` opened before `before`, in the tempo and meter
/// there; its region's id is the caller's.
fn inserting(
    tempo: &TempoMap,
    sections: &Sections,
    before: Option<MarkId>,
    name: &str,
    bars: u32,
) -> Result<(Layout, Region), StructureError> {
    if bars == 0 {
        return Err(StructureError::NoBars);
    }
    let (at, boundary) = sections.before(before)?;
    let length = bars_long(tempo, at, f64::from(bars));
    let region = Region {
        lane: Some(SECTIONS_LANE),
        ..Region::new(MarkId(0), at, at + length, name)
    };
    let inserted = Inserted {
        at,
        length,
        like: at,
        grows: false,
    };
    Ok((Layout::inserting(inserted, format!("crosses {boundary}")), region))
}

/// `region` `bars` bars longer at its end, in its last bar's tempo and
/// meter, or shorter by its last `bars` bars.
fn resizing(tempo: &TempoMap, region: &Region, bars: i32) -> Result<Layout, StructureError> {
    let like = (region.end - JUST_BEFORE).max(region.start);
    let name = called(region);
    if bars >= 0 {
        let length = bars_long(tempo, like, f64::from(bars));
        let inserted = Inserted {
            at: region.end,
            length,
            like,
            grows: true,
        };
        return Ok(Layout::inserting(inserted, format!("crosses the end of {name}")));
    }
    let quarters = f64::from(bars.unsigned_abs()) * tempo.signature_at(Seconds(like)).bar_length();
    let cut = tempo.seconds_at(Beats(tempo.beats_at(Seconds(region.end)).0 - quarters)).0;
    if cut <= region.start + SAME_TIME {
        return Err(StructureError::NoBarsLeft { region: region.id, bars });
    }
    Ok(Layout::removing(
        cut,
        region.end,
        format!("runs into the bars cut from the end of {name}"),
        format!("starts in the bars cut from the end of {name}"),
    ))
}

/// `region` `bars` bars longer, the new ones before its bar `bar` (from
/// 0) in the tempo and meter there, or shorter by the bars from `bar` on.
fn resizing_at(tempo: &TempoMap, region: &Region, bars: i32, bar: u32) -> Result<Layout, StructureError> {
    let starts = bar_starts(tempo, region);
    let count = u32::try_from(starts.len() - 1).expect("a section has fewer than 2^32 bars");
    let out_of_range = StructureError::NoSuchBar {
        region: region.id,
        bar,
        bars,
        bars_in_section: count,
    };
    let start_of = |k: u32| starts.get(k as usize).copied();
    let at = start_of(bar).ok_or(out_of_range.clone())?;
    let name = called(region);
    let number = bar + 1;
    if bars >= 0 && at == region.end {
        // After its last bar: at its end.
        return resizing(tempo, region, bars);
    }
    if bars >= 0 {
        let inserted = Inserted {
            at,
            length: bars_long(tempo, at, f64::from(bars)),
            like: at,
            grows: true,
        };
        return Ok(Layout::inserting(inserted, format!("crosses the start of bar {number} of {name}")));
    }
    let taken = bars.unsigned_abs();
    let to = bar.checked_add(taken).and_then(start_of).ok_or(out_of_range)?;
    if taken >= count {
        return Err(StructureError::NoBarsLeft { region: region.id, bars });
    }
    let which = if taken == 1 {
        format!("bar {number} of {name}")
    } else {
        format!("bars {number}–{} of {name}", bar + taken)
    };
    Ok(Layout::removing(
        at,
        to,
        format!("runs into {which}, which is cut"),
        format!("starts in {which}, which is cut"),
    ))
}

/// The most bars a section is taken to have (55 hours of 4/4 at 120): one
/// longer than that was given an end by mistake, and its bars would fill
/// the memory.
const MOST_BARS: usize = 100_000;

/// Where each of `region`'s bars starts, on the tempo map, from its start,
/// and last its end: a bar's length is its meter's, where it starts. Of a
/// section longer than [`MOST_BARS`], the first of them.
fn bar_starts(tempo: &TempoMap, region: &Region) -> Vec<f64> {
    let mut starts = vec![region.start];
    let mut at = region.start;
    while starts.len() <= MOST_BARS {
        let quarters = tempo.signature_at(Seconds(at)).bar_length();
        at = tempo.seconds_at(Beats(tempo.beats_at(Seconds(at)).0 + quarters)).0;
        if at >= region.end - SAME_TIME {
            starts.push(region.end);
            return starts;
        }
        starts.push(at);
    }
    starts
}

/// The section `region` moved to before `before`; none when it's there.
fn moving(sections: &Sections, region: MarkId, before: Option<MarkId>) -> Result<Option<Layout>, StructureError> {
    if before == Some(region) {
        return Err(StructureError::BeforeItself { region });
    }
    let moved = sections.get(region)?;
    let (at, boundary) = sections.before(before)?;
    if (at - moved.end).abs() <= SAME_TIME {
        return Ok(None);
    }
    let name = called(moved);
    Ok(Some(Layout::moving(
        moved.start,
        moved.end,
        at,
        [
            format!("crosses the start of {name}"),
            format!("crosses the end of {name}"),
            format!("crosses {boundary}"),
        ],
    )))
}

/// How long `bars` bars are at `at`, in the tempo and meter there.
fn bars_long(tempo: &TempoMap, at: f64, bars: f64) -> f64 {
    let quarters = bars * tempo.signature_at(Seconds(at)).bar_length();
    quarters * 60.0 / tempo.tempo_at(Seconds(at))
}

/// Everything in `project` moved as `layout` lays the song, and `added`
/// put in.
fn laid_out(project: &ProjectState, layout: &Layout, added: Option<Region>) -> Planned {
    let tempo = layout.tempo(&project.tempo);
    let retimed = tempo != project.tempo;
    let items = Items::planned(project, layout, retimed);
    let mut actions = items.unpinned;
    if retimed {
        actions.push(ProjectAction::Tempo(TempoAction::ReplaceTempoMap {
            bpm: tempo.bpm,
            signature: tempo.signature,
            points: tempo.points().to_vec(),
        }));
    }
    actions.extend(items.moves);
    actions.extend(items.repinned);
    actions.extend(items.along);
    actions.extend(markers(project, layout));
    actions.extend(regions(project, layout));
    let region = added.map(|region| {
        let id = region.id;
        actions.push(ProjectAction::Marker(MarkerAction::AddRegion { region }));
        id
    });
    actions.extend(automation(project, layout, &tempo));
    let placed = project.placed_snapshots_at(|at| layout.start(at));
    actions.extend(placed.into_iter().map(ProjectAction::from));
    Planned {
        actions,
        needs_a_look: items.needs_a_look,
        region,
    }
}

/// The items' part of a plan.
#[derive(Default)]
struct Items {
    /// Each item that keeps its beats counted in time while the tempo map
    /// changes, so it stays where it is until it's moved.
    unpinned: Vec<ProjectAction>,
    moves: Vec<ProjectAction>,
    /// Their timebases back, their beats pinned again where they now are.
    repinned: Vec<ProjectAction>,
    /// The comps and the edit groups, gone along with what they are of.
    along: Vec<ProjectAction>,
    needs_a_look: Vec<NeedsALook>,
}

impl Items {
    fn planned(project: &ProjectState, layout: &Layout, retimed: bool) -> Items {
        let mut planned = Items::default();
        let mut kits = Kits::planned(project, layout);
        let mut landed = Vec::new();
        // One whose track is gone plays nowhere, and can't be moved.
        let placed = project.items.all().iter().filter(|item| project.tracks.get(item.track).is_some());
        for item in placed {
            let keeps_beats = project.timebases.resolve(item.timebase, item.track).follows_beats();
            let goes = match kits.fates.remove(&item.id) {
                Some(fate) => fate.map(|by| (by.abs() > SAME_TIME).then_some(item.position + by)),
                None => where_it_goes(item, layout).map_err(Some),
            };
            let looked = match goes {
                Err(why) => why,
                Ok(None) => None,
                Ok(Some(_)) if item.locked => Some("is locked, so it stays where it was".into()),
                Ok(Some(position)) => {
                    // The few ms a slice starts before its hit have no place
                    // before the song's start.
                    let before = (-position).max(0.0);
                    let position = position.max(0.0);
                    let mut was = item.clone();
                    if before > 0.0 {
                        (was.position, was.length) = (item.position + before, item.length - before);
                        let fade_in = (item.fade_in.seconds - before).max(0.0);
                        let fade_out = item.fade_out.seconds.min(was.length - fade_in);
                        let (id, start, end) = (item.id, was.position, item.end());
                        planned.moves.push(ItemAction::SetFades { id, fade_in, fade_out }.into());
                        planned.moves.push(ItemAction::TrimItem { id, start, end }.into());
                    }
                    landed.push(Landed::moved(&was, &Item { position, ..was.clone() }));
                    planned.moves.push(ProjectAction::Item(ItemAction::MoveItem {
                        id: item.id,
                        track: item.track,
                        position,
                    }));
                    None
                }
            };
            if let Some(why) = looked {
                planned.needs_a_look.push(NeedsALook { item: item.id, why });
            }
            if retimed && keeps_beats {
                let lock = |locked| ProjectAction::from(ItemAction::SetItemLock { id: item.id, locked });
                planned.unpinned.extend(item.locked.then(|| lock(false)));
                planned.unpinned.push(item_timebase(item.id, Some(Timebase::Time)));
                planned.repinned.push(item_timebase(item.id, item.timebase));
                planned.repinned.extend(item.locked.then(|| lock(true)));
            }
        }
        planned.along = item_editing::comps_along(project, &landed);
        planned.along.extend(item_editing::groups_replaced(project, &kits.groups));
        planned
    }
}

fn item_timebase(id: ItemId, timebase: Option<Timebase>) -> ProjectAction {
    ProjectAction::Item(ItemAction::SetItemTimebase { id, timebase })
}

/// Where `item` moves to (none: it stays), or why it needs a look.
fn where_it_goes(item: &Item, layout: &Layout) -> Result<Option<f64>, String> {
    let Some(block) = layout.block_of(item.position) else {
        return Err(layout.removed.as_ref().map(|removed| removed.why.clone()).unwrap_or_default());
    };
    if item.end() > block.to + SAME_TIME {
        return Err(block.crossing.clone());
    }
    let position = block.place(item.position);
    Ok(((position - item.position).abs() > SAME_TIME).then_some(position))
}

/// Each marker moved, or removed with the span it was in.
fn markers(project: &ProjectState, layout: &Layout) -> Vec<ProjectAction> {
    project
        .marks
        .markers()
        .iter()
        .filter_map(|marker| match layout.start(marker.at) {
            None => Some(MarkerAction::RemoveMarker { id: marker.id }),
            Some(at) => ((at - marker.at).abs() > SAME_TIME).then_some(MarkerAction::MoveMarker { id: marker.id, at }),
        })
        .map(ProjectAction::Marker)
        .collect()
}

/// Each region moved with what it spans, or removed when all of that
/// goes.
fn regions(project: &ProjectState, layout: &Layout) -> Vec<ProjectAction> {
    project
        .marks
        .regions()
        .iter()
        .filter_map(|region| match layout.span(region.start, region.end) {
            None => Some(MarkerAction::RemoveRegion { id: region.id }),
            Some((start, end)) => {
                let moved = (start - region.start).abs() > SAME_TIME || (end - region.end).abs() > SAME_TIME;
                moved.then_some(MarkerAction::SetRegionBounds { id: region.id, start, end })
            }
        })
        .map(ProjectAction::Marker)
        .collect()
}

/// `held` with what it spans: a piece for each block that is laid elsewhere
/// (those that touch are one again when they're written), and the bars a
/// section it's in has grown by.
fn laid_part(held: Held, layout: &Layout) -> Vec<Held> {
    let pieces = layout.blocks.iter().filter_map(|block| {
        let (from, to) = (held.from.max(block.from), held.to.min(block.to));
        (to - from > SAME_TIME).then(|| (block.place(from), block.place(to)))
    });
    let grown = layout
        .inserted
        .filter(|inserted| inserted.grows && held.from <= inserted.like && inserted.like < held.to)
        .map(|inserted| (inserted.at, inserted.at + inserted.length));
    pieces.chain(grown).map(|(from, to)| Held { from, to, ..held }).collect()
}

/// Each automation point moved, or deleted with the span it was in, and a
/// point at each edge where the curve would else be another than it was
/// there ([`edges`]). An envelope counted in beats is laid in seconds, as
/// it's played: read through the old map and written through the new.
fn automation(project: &ProjectState, layout: &Layout, tempo: &TempoMap) -> Vec<ProjectAction> {
    let follows_its_item = |envelope: &&Envelope| matches!(envelope.target.holder, Holder::Item(_) | Holder::Take { .. });
    let mut actions = Vec::new();
    for envelope in project.automation.envelopes().iter().filter(|envelope| !follows_its_item(envelope)) {
        // One written section by section goes as its sections do.
        if let Some(parts) = project.sections_ride(envelope) {
            let held: Vec<Held> = parts.held.iter().flat_map(|held| laid_part(*held, layout)).collect();
            if held != parts.held {
                let rides = vec![Carried { id: envelope.id, held }];
                actions.push(AutomationAction::CarryOver { rides });
            }
            continue;
        }
        if project.automation.leave_points {
            continue;
        }
        let id = envelope.id;
        let counted = |at: f64| match envelope.time {
            EnvelopeTime::Seconds => at,
            EnvelopeTime::Beats => tempo.beats_at(Seconds(at)).0,
        };
        let played = envelope.points_in_seconds(&project.tempo);
        let mut laid = edges::laid(&played, &layout.blocks);
        // A second occurrence of a point needs its own identity.
        if layout.blocks.iter().any(|block| block.copy) {
            let mut seen = BTreeSet::new();
            for point in &mut laid {
                point.was = point.was.filter(|n| seen.insert(*n));
            }
        }
        let ids: Vec<PointId> = envelope.identified().map(|(id, _)| id).collect();
        let stays: BTreeSet<usize> = laid.iter().filter_map(|laid| laid.was).collect();
        let gone = ids.iter().enumerate().filter(|(n, _)| !stays.contains(n));
        actions.extend(gone.map(|(_, point)| AutomationAction::DeletePoint { id, point: *point }));

        // Past every one there was, so none is taken for one deleted.
        let mut fresh = ids.iter().map(|id| id.0).max().unwrap_or(0);
        let mut put = false;
        for (n, now) in laid.iter().enumerate() {
            let at_ones_time = |other: Option<&edges::Laid>| other.is_some_and(|other| other.point.at == now.point.at);
            let after_one = n.checked_sub(1).is_some_and(|before| at_ones_time(laid.get(before)));
            let was = now.was.and_then(|n| Some((*ids.get(n)?, *envelope.points.get(n)?)));
            let mut to = curve::Point {
                at: counted(now.point.at),
                ..now.point
            };
            // Not a rounding off where it was, but at the very time of
            // another there: they're in the order they're put in.
            if let Some((_, was)) = was.filter(|(_, was)| (was.at - to.at).abs() <= SAME_TIME)
                && !after_one
                && !at_ones_time(laid.get(n + 1))
            {
                to.at = was.at;
            }
            put = match was {
                Some((_, was)) if was == to && !(after_one && put) => false,
                Some((point, _)) => {
                    actions.push(AutomationAction::MovePoint { id, point, to });
                    true
                }
                None => {
                    fresh += 1;
                    actions.push(AutomationAction::PlacePoint {
                        id,
                        point_id: PointId(fresh),
                        point: to,
                    });
                    true
                }
            };
        }
    }
    actions.into_iter().map(ProjectAction::Automation).collect()
}

#[cfg(test)]
mod tests;
