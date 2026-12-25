//! A comp's areas go where the takes they play go: a take moved, copied or
//! deleted under a comp takes what is heard of it along, or it would fall
//! silent and what is under it play instead.

use alloc::vec::Vec;

use crate::{Area, Comp, Comping, CompingAction, LaneId, check_span, swipe};

/// Where a stretch of a lane went.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum How {
    /// This much later.
    Moved(f64),
    /// It is this much later as well as where it was.
    Copied(f64),
    /// Nowhere.
    Gone,
}

/// A stretch of a lane, and where it went.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Went {
    pub lane: LaneId,
    pub from: f64,
    pub until: f64,
    pub how: How,
    /// It lands only where no area is: the quiet beside a take, which must
    /// hide nothing.
    pub under: bool,
}

/// How far apart two things on a lane may be and still be one after the
/// other: a crossfade's length, s.
const CLOSE: f64 = 0.02;

/// The part of an area that goes, with the fades of what touched it.
struct Lifted {
    area: Area,
    before: f64,
    after: f64,
    under: bool,
}

impl Comping {
    /// Every comp's areas gone along with `went`, each landing over what is
    /// there. Where one was lifted and nothing landed, the areas beside it
    /// play on as far as their lanes have something `there` (a lane's
    /// stretches in time order, once all has landed).
    pub fn gone_along(&self, went: &[Went], there: impl Fn(LaneId) -> Vec<(f64, f64)>) -> Comping {
        let mut moved = self.clone();
        for comp in &mut moved.comps {
            comp.areas = along(&comp.areas, went, &there);
        }
        moved
    }

    /// The actions that give this comping's comps the areas `now` has.
    pub fn areas_as(&self, now: &Comping) -> Vec<CompingAction> {
        let changed = |comp: &&Comp| self.comp(comp.id).is_some_and(|was| was.areas != comp.areas);
        now.comps
            .iter()
            .filter(changed)
            .flat_map(|comp| {
                let laid = |area: &Area| CompingAction::AddCompArea {
                    comp: comp.id,
                    area: *area,
                };
                core::iter::once(CompingAction::ClearComp { id: comp.id }).chain(comp.areas.iter().map(laid))
            })
            .collect()
    }
}

/// Where two areas of one lane touch: a seam somebody made.
fn seams(areas: &[Area]) -> impl Iterator<Item = f64> + '_ {
    areas.windows(2).filter(|pair| meet(&pair[0], &pair[1])).map(|pair| pair[0].end)
}

fn meet(a: &Area, b: &Area) -> bool {
    a.end == b.start && a.lane == b.lane
}

fn along(was: &[Area], went: &[Went], there: &impl Fn(LaneId) -> Vec<(f64, f64)>) -> Vec<Area> {
    let mut areas = was.to_vec();
    let mut landing: Vec<Lifted> = Vec::new();
    let mut holes: Vec<(f64, f64)> = Vec::new();
    let mut kept: Vec<f64> = seams(was).collect();
    // Quiet goes with the take it is beside, not from an area without one.
    let has_take = |area: &Area| {
        let over = |went: &Went| !went.under && went.lane == area.lane;
        went.iter()
            .any(|went| over(went) && went.until > area.start && went.from < area.end)
    };
    for stretch in went {
        let from = was.iter().enumerate().filter(|(_, area)| !stretch.under || has_take(area));
        for mut part in from.filter_map(|(n, area)| lifted(was, n, area, stretch)) {
            if !matches!(stretch.how, How::Copied(_)) {
                take_out(&mut areas, &part.area);
                if !stretch.under {
                    holes.push((part.area.start, part.area.end));
                }
            }
            if let How::Moved(by) | How::Copied(by) = stretch.how {
                kept.extend(
                    seams(was)
                        .filter(|at| (stretch.from..=stretch.until).contains(at))
                        .map(|at| at + by),
                );
                part.area = Area {
                    start: part.area.start + by,
                    end: part.area.end + by,
                    ..part.area
                }
                .fitted();
                landing.push(part);
            }
        }
    }
    landing.retain(|part| check_span(part.area.start, part.area.end).is_ok());
    let (under, over): (Vec<Lifted>, Vec<Lifted>) = landing.into_iter().partition(|part| part.under);
    for part in &over {
        swipe(&mut areas, part.area);
    }
    for hole in joined(holes) {
        for gap in free(&areas, hole) {
            fill(&mut areas, gap, there);
        }
    }
    for part in &over {
        fade_beside(&mut areas, part);
    }
    for part in under {
        let gaps = free(&areas, (part.area.start, part.area.end));
        areas.extend(gaps.into_iter().map(|(start, end)| Area::new(start, end, part.area.lane)));
        areas.sort_by(|a, b| a.start.total_cmp(&b.start));
    }
    areas.dedup_by(|later, earlier| {
        let one = meet(earlier, later) && earlier.fade_out == 0.0 && later.fade_in == 0.0 && !kept.contains(&later.start);
        if one {
            earlier.end = later.end;
            earlier.fade_out = later.fade_out;
        }
        one
    });
    areas
}

/// What `stretch` lifts of `area`, the `n`th of `areas`.
fn lifted(areas: &[Area], n: usize, area: &Area, stretch: &Went) -> Option<Lifted> {
    let (start, end) = (area.start.max(stretch.from), area.end.min(stretch.until));
    if area.lane != stretch.lane || check_span(start, end).is_err() {
        return None;
    }
    let (first, last) = (start == area.start, end == area.end);
    let before = n.checked_sub(1).map(|n| areas[n]).filter(|before| first && before.end == start);
    let after = areas.get(n + 1).filter(|after| last && after.start == end);
    Some(Lifted {
        area: Area {
            start,
            end,
            fade_in: if first { area.fade_in } else { 0.0 },
            fade_out: if last { area.fade_out } else { 0.0 },
            ..*area
        }
        .fitted(),
        before: before.map_or(0.0, |before| before.fade_out),
        after: after.map_or(0.0, |after| after.fade_in),
        under: stretch.under,
    })
}

/// `areas` without `part`, cut hard at its ends.
fn take_out(areas: &mut Vec<Area>, part: &Area) {
    let mut left = Vec::with_capacity(areas.len() + 1);
    for area in areas.drain(..) {
        if area.lane != part.lane || area.end <= part.start || area.start >= part.end {
            left.push(area);
            continue;
        }
        if area.start < part.start {
            left.push(
                Area {
                    end: part.start,
                    fade_out: 0.0,
                    ..area
                }
                .fitted(),
            );
        }
        if area.end > part.end {
            left.push(
                Area {
                    start: part.end,
                    fade_in: 0.0,
                    ..area
                }
                .fitted(),
            );
        }
    }
    *areas = left;
}

/// Holes in time order, those that touch made one.
fn joined(mut holes: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    holes.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<(f64, f64)> = Vec::new();
    for (start, end) in holes {
        match out.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => out.push((start, end)),
        }
    }
    out
}

/// The stretches from `start` to `end` with no area.
fn free(areas: &[Area], (start, end): (f64, f64)) -> Vec<(f64, f64)> {
    let mut from = start;
    let mut free = Vec::new();
    for area in areas.iter().filter(|area| area.end > start && area.start < end) {
        free.push((from, area.start));
        from = area.end;
    }
    free.push((from, end));
    free.retain(|(from, until)| check_span(*from, *until).is_ok());
    free
}

/// The area before a gap goes on into it as far as its lane has something
/// `there`, and the one after starts as early as its lane does.
fn fill(areas: &mut [Area], (start, end): (f64, f64), there: &impl Fn(LaneId) -> Vec<(f64, f64)>) {
    let before = areas.iter().position(|area| area.end == start);
    let after = areas.iter().position(|area| area.start == end);
    let mut reached = start;
    if let Some(before) = before {
        for (from, until) in there(areas[before].lane) {
            if from <= reached + CLOSE {
                reached = reached.max(until);
            }
        }
        reached = if reached >= end - CLOSE { end } else { reached };
        areas[before].end = reached;
    }
    if let Some(after) = after.filter(|_| reached < end) {
        let mut back = end;
        for (from, until) in there(areas[after].lane).into_iter().rev() {
            if until >= back - CLOSE {
                back = back.min(from);
            }
        }
        areas[after].start = if back <= reached + CLOSE { reached } else { back };
    }
    if let (Some(before), Some(after)) = (before, after)
        && meet(&areas[before], &areas[after])
    {
        (areas[before].fade_out, areas[after].fade_in) = (0.0, 0.0);
    }
}

/// What touches `part` where it landed fades as what it touched did.
fn fade_beside(areas: &mut [Area], part: &Lifted) {
    for other in areas {
        if other.end == part.area.start {
            other.fade_out = part.before.min(other.length() - other.fade_in).max(0.0);
        } else if other.start == part.area.end {
            other.fade_in = part.after.min(other.length() - other.fade_out).max(0.0);
        }
    }
}
