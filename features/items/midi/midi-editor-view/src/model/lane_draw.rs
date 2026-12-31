//! What a gesture in a lane asks for (#841): a point put down, points
//! moved together, a stroke, a line, a curve or a shape drawn over what was
//! there, a stretch erased, a box selected. Each is one action.

use std::collections::BTreeSet;

use midi_editor::{Dial, LaneDraw, MidiLane, MidiTool, ShownLane};
use midi_item::{Body, CurveShape, Event, EventId, ExpressionPoint, LanePoint, MidiItemAction, NewEvent};

use super::camera::Camera;
use super::gesture::{At, Done, Editing, Grab, Mods, fresh_event};
use super::mouse::{Does, Place};
use super::{grid, lanes};

/// A place in a lane: a tick, and a value.
pub type Mark = (i64, f64);

/// The dimension of a stroke's thinning: how far off a straight line a
/// point left out may be, of the lane's height.
const THIN: f64 = 0.01;
/// How close together a note's own curve is written, ticks: it's held from
/// point to point.
const FINE: i64 = 20;
/// The most points a stroke writes.
const MOST: i64 = 1024;

/// What a press in `shown` takes hold of at the roll's `at` and `value`,
/// `on` the point there.
pub fn press(ed: &Editing<'_>, shown: ShownLane, camera: &Camera, (x, y): (f64, f64), mods: Mods) -> Option<Grab> {
    let does = ed.does(Place::Controller, mods)?;
    let from = camera.ticks_at(x).round() as i64;
    let value = lanes::value_at(Some(shown.lane), y, shown.height);
    let stroke = |draw: LaneDraw| Grab::LaneStroke {
        shown,
        draw,
        path: vec![(from, value)],
    };
    match ed.view.tool_now() {
        MidiTool::Erase => return Some(Grab::LaneErase { shown, from }),
        MidiTool::Draw | MidiTool::Paint => return Some(stroke(LaneDraw::Freehand)),
        _ => {}
    }
    if let Some(point) = lanes::point_at(ed.content, &shown, ed.selection, camera, (x, y)) {
        let mut with = ed.points.clone();
        if does == Does::SelectController {
            // In or out of the selection; the drag moves what's in it.
            if !with.remove(&point.id) {
                with.insert(point.id);
            }
        } else if !with.contains(&point.id) {
            with = BTreeSet::from([point.id]);
        }
        return Some(Grab::Points {
            shown,
            events: with,
            from: (from, value),
            at: point.at,
            value: point.value,
        });
    }
    let which = ed.view.dial(Dial::LaneDraw) as usize;
    Some(match (does, LaneDraw::ALL.get(which).copied().unwrap_or(LaneDraw::Points)) {
        (Does::SelectController, _) => Grab::LaneBox {
            shown,
            from: (from, value),
        },
        (Does::DrawController, _) => stroke(LaneDraw::Freehand),
        (_, LaneDraw::Points) => Grab::NewPoint { shown },
        (_, draw) => stroke(draw),
    })
}

/// `value` on the steps the panel says, as the lane holds it.
fn stepped(ed: &Editing<'_>, lane: MidiLane, value: f64) -> f64 {
    let steps = ed.view.dial(Dial::LaneSteps);
    let (low, high) = lanes::range(Some(lane));
    let value = if steps >= 2.0 {
        low + ((value - low) / (high - low) * (steps - 1.0)).round() / (steps - 1.0) * (high - low)
    } else {
        value
    };
    lanes::held(Some(lane), value)
}

/// How a drawn point goes to the next: as the panel says, else `natural`.
fn shape_of(ed: &Editing<'_>, natural: CurveShape) -> CurveShape {
    match ed.view.dial(Dial::LaneCurve) as i64 {
        1 => CurveShape::Square,
        2 => CurveShape::Linear,
        3 => CurveShape::SlowStartEnd,
        4 => CurveShape::FastStart,
        5 => CurveShape::FastEnd,
        _ => natural,
    }
}

/// `marks` with only those a straight line through its neighbours would
/// miss by more than `within`.
fn thinned(marks: &[Mark], within: f64) -> Vec<Mark> {
    let (Some(first), Some(last)) = (marks.first(), marks.last()) else {
        return Vec::new();
    };
    let span = (last.0 - first.0).max(1) as f64;
    let off = |mark: &Mark| (mark.1 - (first.1 + (last.1 - first.1) * (mark.0 - first.0) as f64 / span)).abs();
    let inner = 1..marks.len().saturating_sub(1);
    let Some(worst) = inner.max_by(|a, b| off(&marks[*a]).total_cmp(&off(&marks[*b]))) else {
        return marks.to_vec();
    };
    if off(&marks[worst]) <= within {
        return vec![*first, *last];
    }
    let mut kept = thinned(&marks[..=worst], within);
    kept.pop();
    kept.extend(thinned(&marks[worst..], within));
    kept
}

/// What the pointer drew, in time order: where it went back over itself,
/// the last it drew.
fn in_order(path: &[Mark]) -> Vec<Mark> {
    let mut marks: std::collections::BTreeMap<i64, f64> = std::collections::BTreeMap::new();
    let mut was: Option<i64> = None;
    for (at, value) in path.iter().map(|(at, value)| ((*at).max(0), *value)) {
        if let Some(was) = was.filter(|was| *was != at) {
            let (low, high) = (was.min(at), was.max(at));
            let over: Vec<i64> = marks.range(low + 1..high).map(|(at, _)| *at).collect();
            for gone in over {
                marks.remove(&gone);
            }
        }
        marks.insert(at, value);
        was = Some(at);
    }
    marks.into_iter().collect()
}

/// The value at `at` of the curve through `marks`.
fn along(marks: &[Mark], shape: CurveShape, at: i64) -> f64 {
    let after = marks.partition_point(|mark| mark.0 <= at);
    match (after.checked_sub(1).map(|before| marks[before]), marks.get(after)) {
        (Some(before), Some(next)) => before.1 + (next.1 - before.1) * shape.ease((at - before.0) as f64 / (next.0 - before.0) as f64),
        (Some(last), None) => last.1,
        (None, next) => next.map_or(0.0, |next| next.1),
    }
}

/// The grid lines from `start` to `end`, at least the first.
fn cells(start: i64, end: i64, cell: i64) -> impl Iterator<Item = i64> {
    let cell = cell.max((end - start) / MOST).max(1);
    (start..=end.max(start)).step_by(cell as usize)
}

/// The points `draw` puts from `first` to `last` (the first earlier),
/// `cycles` times round on a grid of `cell`, and how each goes to the next.
fn shaped(draw: LaneDraw, (first, last): (Mark, Mark), cycles: i64, cell: i64) -> (Vec<Mark>, CurveShape) {
    let span = last.0 - first.0;
    let at = |n: i64, of: i64| first.0 + span * n / of;
    let turns = |shape| {
        let halves = 2 * cycles;
        let marks = (0..=halves)
            .map(|n| (at(n, halves), if n % 2 == 0 { first.1 } else { last.1 }))
            .collect();
        (marks, shape)
    };
    match draw {
        LaneDraw::Points | LaneDraw::Freehand | LaneDraw::Line => (vec![first, last], CurveShape::Linear),
        LaneDraw::Curve => (vec![first, last], CurveShape::SlowStartEnd),
        LaneDraw::Sine => turns(CurveShape::SlowStartEnd),
        LaneDraw::Triangle => turns(CurveShape::Linear),
        LaneDraw::Square => turns(CurveShape::Square),
        LaneDraw::Saw => {
            let marks = (0..cycles)
                .flat_map(|n| [(at(n, cycles), first.1), (at(n + 1, cycles) - 1, last.1)])
                .collect();
            (marks, CurveShape::Linear)
        }
        LaneDraw::Random => {
            let marks = cells(first.0, last.0, cell)
                .enumerate()
                .map(|(n, at)| {
                    // The fractional parts of the golden ratio's multiples:
                    // spread evenly, in no order that's heard.
                    let part = ((n as f64 + 1.0) * 0.618_033_988_749_895 * (n % 7 + 1) as f64).fract();
                    (at, first.1 + (last.1 - first.1) * part)
                })
                .collect();
            (marks, CurveShape::Square)
        }
    }
}

/// `marks` written over what `shown` has from the first to the last of them.
fn written(ed: &Editing<'_>, shown: ShownLane, marks: &[Mark], shape: CurveShape) -> Done {
    let id = ed.item;
    let (Some(first), Some(last)) = (marks.first(), marks.last()) else {
        return Done::default();
    };
    let ids = fresh_event(ed.content, ed.ids).0;
    match shown.lane {
        MidiLane::Channel { channel, what } => Done::sends(
            MidiItemAction::DrawLane {
                id,
                channel,
                lane: what,
                start: first.0,
                end: last.0,
                points: (ids..)
                    .zip(marks)
                    .map(|(id, (at, value))| LanePoint {
                        id: EventId(id),
                        at: *at,
                        value: stepped(ed, shown.lane, *value) as i32,
                    })
                    .collect(),
                shape,
            },
            None,
        ),
        MidiLane::Notes { dimension } => {
            // A note's own curve, on that note.
            let mid = first.0 + (last.0 - first.0) / 2;
            let Some(note) = lanes::note_at(ed.content, ed.selection, first.0).or_else(|| lanes::note_at(ed.content, ed.selection, mid))
            else {
                return Done::default();
            };
            let sounding = &ed.content.notes[&note];
            let (start, end) = (first.0.max(sounding.start), last.0.min(sounding.end()));
            // Held from point to point: a curve is as many as it takes.
            let fine: Vec<Mark> = if shape == CurveShape::Square {
                marks.iter().copied().filter(|mark| (start..=end).contains(&mark.0)).collect()
            } else {
                cells(start, end, FINE).map(|at| (at, along(marks, shape, at))).collect()
            };
            let mut points: Vec<ExpressionPoint> = Vec::new();
            for (at, value) in fine {
                let value = stepped(ed, shown.lane, value);
                if points.last().is_none_or(|last| last.value != value) {
                    points.push(ExpressionPoint {
                        id: EventId(ids + points.len() as u64),
                        at,
                        value,
                    });
                }
            }
            Done::sends(
                MidiItemAction::DrawExpression {
                    id,
                    note,
                    dimension,
                    start,
                    end: end.max(start),
                    points,
                },
                None,
            )
        }
    }
}

/// What letting go of a stroke asks for.
pub(super) fn stroke(ed: &Editing<'_>, shown: ShownLane, draw: LaneDraw, path: &[Mark], snapping: bool) -> Done {
    let cell = ed.view.grid.max(1);
    let marks = in_order(path);
    let (Some(from), Some(to)) = (path.first(), path.last()) else {
        return Done::default();
    };
    let (marks, natural) = if draw == LaneDraw::Freehand {
        let (low, high) = lanes::range(Some(shown.lane));
        match (marks.first(), marks.last()) {
            (Some(first), Some(last)) if snapping => {
                let start = grid::floor(first.0, cell);
                let held = cells(start, last.0, cell).map(|at| (at, along(&marks, CurveShape::Linear, at.max(first.0))));
                (held.collect(), CurveShape::Square)
            }
            _ => (thinned(&marks, (high - low) * THIN), CurveShape::Linear),
        }
    } else {
        let on = |mark: &Mark| (grid::snap(mark.0, cell, snapping).max(0), mark.1);
        let (from, to) = (on(from), on(to));
        if from.0 == to.0 {
            return point(ed, shown, to.0, to.1);
        }
        let ends = if from.0 < to.0 { (from, to) } else { (to, from) };
        shaped(draw, ends, ed.view.dial(Dial::LaneCycles) as i64, cell)
    };
    let shape = shape_of(ed, natural);
    // On steps, a curve is a staircase: a value a cell.
    if ed.view.dial(Dial::LaneSteps) >= 2.0
        && shape != CurveShape::Square
        && let (Some(first), Some(last)) = (marks.first(), marks.last())
    {
        let held: Vec<Mark> = cells(first.0, last.0, cell).map(|at| (at, along(&marks, shape, at))).collect();
        return written(ed, shown, &held, CurveShape::Square);
    }
    written(ed, shown, &marks, shape)
}

/// One point put down at `at`.
pub(super) fn point(ed: &Editing<'_>, shown: ShownLane, at: i64, value: f64) -> Done {
    let value = stepped(ed, shown.lane, value);
    let body = match shown.lane {
        MidiLane::Channel { channel, what } => what.message(value as i32).map(|message| Body::Channel {
            channel,
            message,
            shape: shape_of(ed, CurveShape::Square),
        }),
        MidiLane::Notes { dimension } => {
            lanes::note_at(ed.content, ed.selection, at).map(|note| Body::Expression { note, dimension, value })
        }
    };
    let Some(body) = body else { return Done::default() };
    let id = fresh_event(ed.content, ed.ids);
    Done::sends(
        MidiItemAction::AddEvents {
            id: ed.item,
            events: vec![NewEvent {
                id,
                event: Event { at, body },
            }],
        },
        None,
    )
}

/// Points moved together by `ticks` and `by`, none past the lane's ends or
/// before the content; none moved: they're selected.
pub(super) fn moved(ed: &Editing<'_>, shown: ShownLane, events: &BTreeSet<EventId>, ticks: i64, by: f64) -> Done {
    let theirs: Vec<(i64, f64)> = events
        .iter()
        .filter_map(|id| ed.content.events.get(id))
        .filter_map(|event| match &event.body {
            Body::Channel { message, .. } => Some((event.at, f64::from(message.value()))),
            Body::Expression { value, .. } => Some((event.at, *value)),
            _ => None,
        })
        .collect();
    let (low, high) = match shown.lane {
        // Further than it's drawn: as far as the note takes it.
        MidiLane::Notes { dimension } => (*dimension.range().start(), *dimension.range().end()),
        lane => lanes::range(Some(lane)),
    };
    let least = theirs.iter().map(|at| at.1).fold(high, f64::min);
    let most = theirs.iter().map(|at| at.1).fold(low, f64::max);
    let ticks = ticks.max(-theirs.iter().map(|at| at.0).min().unwrap_or(0));
    let by = by.max(low - least).min(high - most);
    let selects = Some(events.clone());
    if ticks == 0 && by == 0.0 {
        return Done {
            points: selects,
            ..Done::default()
        };
    }
    Done {
        points: selects,
        ..Done::sends(
            MidiItemAction::MoveEvents {
                id: ed.item,
                events: events.iter().copied().collect(),
                ticks,
                by,
            },
            None,
        )
    }
}

/// What letting go of a grab in a lane asks for, at `at` and `value`.
pub(super) fn release(ed: &Editing<'_>, grab: &Grab, at: At, value: f64, snapping: bool) -> Done {
    match grab {
        Grab::NewPoint { shown } => point(ed, *shown, grid::snap(at.ticks, ed.view.grid, snapping).max(0), value),
        Grab::Points {
            shown,
            events,
            from,
            at: was,
            value: base,
        } => {
            // As far as the pointer went: a press beside a point leaves it.
            let ticks = if at.ticks == from.0 {
                0
            } else {
                grid::snap(was + at.ticks - from.0, ed.view.grid, snapping) - was
            };
            let by = if value == from.1 {
                0.0
            } else {
                stepped(ed, shown.lane, base + value - from.1) - base
            };
            moved(ed, *shown, events, ticks, by)
        }
        Grab::LaneStroke { shown, draw, path } => stroke(ed, *shown, *draw, path, snapping),
        Grab::LaneErase { shown, from } => {
            let cell = if snapping { ed.view.grid.max(1) } else { 1 };
            let (low, high) = ((*from).min(at.ticks).max(0), (*from).max(at.ticks).max(0));
            let (start, end) = (grid::floor(low, cell), grid::floor(high, cell) + cell - 1);
            let events: Vec<EventId> = lanes::points(ed.content, shown.lane, ed.selection)
                .iter()
                .filter(|point| (start..=end).contains(&point.at))
                .map(|point| point.id)
                .collect();
            if events.is_empty() {
                return Done::default();
            }
            Done::sends(MidiItemAction::RemoveEvents { id: ed.item, events }, None)
        }
        Grab::LaneBox { shown, from } => {
            let (t0, t1) = (from.0.min(at.ticks), from.0.max(at.ticks));
            let (v0, v1) = (from.1.min(value), from.1.max(value));
            Done {
                points: Some(
                    lanes::points(ed.content, shown.lane, ed.selection)
                        .iter()
                        .filter(|point| (t0..=t1).contains(&point.at) && (v0..=v1).contains(&point.value))
                        .map(|point| point.id)
                        .collect(),
                ),
                ..Done::default()
            }
        }
        _ => Done::default(),
    }
}
