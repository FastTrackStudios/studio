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

/// The part of an area that goes, with the fades of what touched it.
struct Lifted {
    area: Area,
    before: f64,
    after: f64,
    under: bool,
}

impl Comping {
    /// Every comp's areas gone along with `went`, each landing over what is
    /// there. Where one was lifted from, the area beside it whose lane has
    /// something `there` (a lane, from, until) plays on.
    pub fn gone_along(&self, went: &[Went], there: impl Fn(LaneId, f64, f64) -> bool) -> Comping {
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

fn along(was: &[Area], went: &[Went], there: &impl Fn(LaneId, f64, f64) -> bool) -> Vec<Area> {
    let mut areas = was.to_vec();
    let mut landing: Vec<Lifted> = Vec::new();
    let mut holes: Vec<(f64, f64)> = Vec::new();
    let mut kept: Vec<f64> = seams(was).collect();
    for stretch in went {
        let parts = was.iter().enumerate().filter_map(|(n, area)| lifted(was, n, area, stretch));
        for mut part in parts {
            if !matches!(stretch.how, How::Copied(_)) {
                take_out(&mut areas, &part.area);
                holes.push((part.area.start, part.area.end));
            }
            if let How::Moved(by) | How::Copied(by) = stretch.how {
                kept.extend(
                    seams(was)
                        .filter(|at| (stretch.from..=stretch.until).contains(at))
                        .map(|at| at + by),
                );
                part.area.start += by;
                part.area.end += by;
                landing.push(part);
            }
        }
    }
    for hole in joined(holes) {
        fill(&mut areas, hole, there);
    }
    let (under, over): (Vec<Lifted>, Vec<Lifted>) = landing.into_iter().partition(|part| part.under);
    for part in over {
        land(&mut areas, part);
    }
    for part in under {
        land_between(&mut areas, part.area);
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

/// The area before `hole`, or the one after, goes on through it: the one
/// that is on both sides of it, else the one whose lane has something there.
fn fill(areas: &mut Vec<Area>, (start, end): (f64, f64), there: &impl Fn(LaneId, f64, f64) -> bool) {
    let before = areas.iter().position(|area| area.end == start);
    let after = areas.iter().position(|area| area.start == end);
    if let (Some(before), Some(after)) = (before, after)
        && areas[before].lane == areas[after].lane
    {
        areas[before] = Area {
            end: areas[after].end,
            fade_out: areas[after].fade_out,
            ..areas[before]
        };
        areas.remove(after);
    } else if let Some(before) = before.filter(|n| there(areas[*n].lane, start, end)) {
        areas[before].end = end;
    } else if let Some(after) = after.filter(|n| there(areas[*n].lane, start, end)) {
        areas[after].start = start;
    }
}

/// `part` put over what is there, whatever it touches fading as what it
/// touched did.
fn land(areas: &mut Vec<Area>, part: Lifted) {
    let Lifted { area, before, after, .. } = part;
    if check_span(area.start, area.end).is_err() {
        return;
    }
    swipe(areas, area);
    for other in areas.iter_mut() {
        if other.end == area.start {
            other.fade_out = before.min(other.length() - other.fade_in).max(0.0);
        } else if other.start == area.end {
            other.fade_in = after.min(other.length() - other.fade_out).max(0.0);
        }
    }
}

/// `area` where no other is.
fn land_between(areas: &mut Vec<Area>, area: Area) {
    let mut from = area.start;
    let mut free = Vec::new();
    for other in areas.iter().filter(|other| other.end > area.start && other.start < area.end) {
        free.push((from, other.start));
        from = other.end;
    }
    free.push((from, area.end));
    let laid = free
        .into_iter()
        .filter(|(start, end)| check_span(*start, *end).is_ok())
        .map(|(start, end)| Area::new(start, end, area.lane));
    areas.extend(laid);
    areas.sort_by(|a, b| a.start.total_cmp(&b.start));
}
