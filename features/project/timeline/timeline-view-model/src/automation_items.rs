//! The same edits for the lane, the keyboard and Session MCP. Only the
//! boundary with the view uses seconds. A beat lane keeps its own clock.
use automation::{AutomationItem as Item, AutomationItemAction as A, AutomationItemId as Id, Envelope, EnvelopeId, Pool, PoolId};
use curve::Point;
use project::ProjectState;
use timeline::{ItemCurve, ItemWave, Presence};

use crate::{
    Edit,
    envelope::{seconds_of, time_of},
};

fn fresh(project: &ProjectState) -> Option<(Id, PoolId)> {
    let all = &project.automation_items;
    Some((
        Id(all.items().iter().map(|i| i.id.0).max().unwrap_or(0).checked_add(1)?),
        PoolId(all.pools().iter().map(|p| p.id.0).max().unwrap_or(0).checked_add(1)?),
    ))
}

pub fn at(project: &ProjectState, lane: EnvelopeId, seconds: f64) -> Option<&Item> {
    let env = project.automation.get(lane)?;
    let time = time_of(project, env, seconds);
    project
        .automation_items
        .items()
        .iter()
        .rev()
        .find(|i| i.envelope == lane && i.contains(time))
}

fn capture(project: &ProjectState, env: &Envelope, mut points: Vec<Point>, start: f64, end: f64) -> Option<Vec<A>> {
    if !start.is_finite() || !end.is_finite() || end <= start {
        return None;
    }
    let (id, pool) = fresh(project)?;
    let length = end - start;
    if points.is_empty() {
        let level = automation::neutral(&env.target);
        points = vec![Point::new(0., level), Point::new(length, level)];
    }
    let mut item = Item::new(id, env.id, pool, start, length);
    item.loops = false;
    Some(vec![
        A::AddPool {
            pool: Pool { id: pool, length, points },
        },
        A::AddAutomationItem { item },
    ])
}

/// Compound edits are applied by the host as one transaction. Neither the
/// source envelope nor any other instance of a glued pool is rewritten.
pub fn plan(project: &ProjectState, presence: &Presence, edit: ItemCurve) -> Option<Vec<A>> {
    let items = &project.automation_items;
    match edit {
        ItemCurve::Capture { envelope, points } => {
            let env = project.automation.get(envelope)?;
            if points {
                let ids = &presence.envelope_points.as_ref().filter(|s| s.envelope == envelope)?.ids;
                let mut selected: Vec<_> = env.identified().filter(|(id, _)| ids.contains(id)).map(|(_, p)| *p).collect();
                let (start, end) = (selected.first()?.at, selected.last()?.at);
                for p in &mut selected {
                    p.at -= start;
                }
                capture(project, env, selected, start, end)
            } else {
                let range = presence.time_selection?;
                let (start, end) = (time_of(project, env, range.start), time_of(project, env, range.end));
                capture(project, env, automation::curve_between(env, start, end), start, end)
            }
        }
        ItemCurve::Glue { id } => {
            let item = items.item(id)?;
            let env = project.automation.get(item.envelope)?;
            let next = items
                .on(item.envelope)
                .filter(|i| i.at >= item.at + item.length - 1e-9 && i.id != id)
                .min_by(|a, b| a.at.total_cmp(&b.at))?;
            let end = next.at + next.length;
            let mut played = env.clone();
            played.points = automation::flatten(env, items);
            let mut edits = vec![A::RemoveAutomationItem { id }, A::RemoveAutomationItem { id: next.id }];
            edits.extend(capture(
                project,
                env,
                automation::curve_between(&played, item.at, end),
                item.at,
                end,
            )?);
            Some(edits)
        }
        ItemCurve::Stretch { id, end } => {
            let i = items.item(id)?;
            let length = time_of(project, project.automation.get(i.envelope)?, end) - i.at;
            if length <= 0. {
                return None;
            }
            Some(vec![
                A::SetAutomationItemBounds {
                    id,
                    at: i.at,
                    length,
                    offset: i.offset,
                },
                A::SetAutomationItemRate {
                    id,
                    rate: i.rate * i.length / length,
                },
            ])
        }
        ItemCurve::Shape { id, wave, denominator } => {
            use automation::generate::Generator;
            use curve::Wave;
            let i = items.item(id)?;
            let env = project.automation.get(i.envelope)?;
            if !matches!(denominator, 1 | 2 | 4 | 8 | 16 | 32 | 64) {
                return None;
            }
            let beat = project.tempo.beats_at(time::Seconds(seconds_of(project, env, i.at))).0;
            let until = project.tempo.seconds_at(time::Beats(beat + 4. / f64::from(denominator))).0;
            let length = (time_of(project, env, until) - i.at) * i.rate;
            let wave = match wave {
                ItemWave::Sine => Wave::Sine,
                ItemWave::Triangle => Wave::Triangle,
                ItemWave::Square => Wave::Square,
                ItemWave::Saw => Wave::SawDown,
                ItemWave::Ramp => Wave::SawUp,
            };
            let generator = Generator {
                wave,
                cycles: 1,
                phase: 0.,
                skew: 0.,
            };
            Some(vec![
                A::GeneratePool {
                    pool: i.pool,
                    generator,
                    length,
                },
                A::SetAutomationItemLoops { id, loops: true },
            ])
        }
    }
}

pub fn action(edit: ItemCurve) -> Edit {
    Edit::Timeline(timeline::TimelineAction::EditAutomationItem { edit })
}
fn together(edits: Vec<A>) -> Edit {
    Edit::Together(edits.into_iter().map(project::ProjectAction::AutomationItems).collect())
}
pub fn single(edit: A) -> Edit {
    Edit::Project(project::ProjectAction::AutomationItems(edit))
}

pub fn choices(project: &ProjectState, id: Id, seconds: f64) -> Vec<(&'static str, Edit)> {
    let all = &project.automation_items;
    let Some(i) = all.item(id) else { return Vec::new() };
    let Some((new_id, new_pool)) = fresh(project) else {
        return Vec::new();
    };
    let Some(env) = project.automation.get(i.envelope) else {
        return Vec::new();
    };
    let at = time_of(project, env, seconds);
    let end = i.at + i.length;
    let mut rows = vec![];
    if i.at < at && at < end {
        rows.push(("Split here", single(A::SplitAutomationItem { id, at, new_id })));
        rows.push((
            "Trim start here",
            single(A::SetAutomationItemBounds {
                id,
                at,
                length: end - at,
                offset: i.offset + (at - i.at) * i.rate,
            }),
        ));
        rows.push((
            "Trim end here",
            single(A::SetAutomationItemBounds {
                id,
                at: i.at,
                length: at - i.at,
                offset: i.offset,
            }),
        ));
    }
    if all.on(i.envelope).any(|other| other.id != id && other.at >= end - 1e-9) {
        rows.push(("Glue to next", action(ItemCurve::Glue { id })));
    }
    rows.push((
        if i.loops { "Stop looping" } else { "Loop" },
        single(A::SetAutomationItemLoops { id, loops: !i.loops }),
    ));
    for (label, copy) in [("Duplicate", Some(new_pool)), ("Pooled copy", None)] {
        rows.push((
            label,
            single(A::DuplicateAutomationItem {
                id,
                at: end,
                new_id,
                new_pool: copy,
            }),
        ));
    }
    if all.items().iter().any(|other| other.id != id && other.pool == i.pool) {
        rows.push(("Unpool", single(A::Unpool { id, new_pool })));
    }
    rows.push((
        if i.muted { "Enable" } else { "Bypass" },
        single(A::SetAutomationItemMuted { id, muted: !i.muted }),
    ));
    if let Some(edit) = to_points(project, i, env) {
        rows.push(("Convert to points", edit));
    }
    rows.push(("Delete item", single(A::RemoveAutomationItem { id })));
    rows
}

#[derive(Clone, Copy, Debug)]
pub enum Grip {
    Move,
    Left,
    Right,
    Stretch,
    Point(usize),
}

pub fn drag(project: &ProjectState, id: Id, grip: Grip, from: f64, to: f64, lane: f64, snap: crate::snapping::Snapping) -> Option<Edit> {
    let all = &project.automation_items;
    let i = all.item(id)?;
    let env = project.automation.get(i.envelope)?;
    let pool = all.pool(i.pool)?;
    let shift = |at| {
        let start = seconds_of(project, env, at);
        time_of(project, env, snap.place(start, start + to - from))
    };
    let end = i.at + i.length;
    let edit = match grip {
        Grip::Point(index) => {
            return point(project, id, Some(index), if from == to { from } else { snap.time(to) }, lane);
        }
        Grip::Move => A::MoveAutomationItem { id, at: shift(i.at) },
        Grip::Left => {
            let at = shift(i.at);
            if at >= end {
                return None;
            }
            A::SetAutomationItemBounds {
                id,
                at,
                length: end - at,
                offset: i.into_pool(at, pool.length),
            }
        }
        Grip::Right | Grip::Stretch => {
            let until = shift(end);
            if until <= i.at {
                return None;
            }
            if matches!(grip, Grip::Stretch) {
                return plan(
                    project,
                    &Presence::default(),
                    ItemCurve::Stretch {
                        id,
                        end: seconds_of(project, env, until),
                    },
                )
                .map(together);
            }
            A::SetAutomationItemBounds {
                id,
                at: i.at,
                length: until - i.at,
                offset: i.offset,
            }
        }
    };
    Some(single(edit))
}

pub fn point(project: &ProjectState, id: Id, index: Option<usize>, seconds: f64, lane: f64) -> Option<Edit> {
    let i = project.automation_items.item(id)?;
    let env = project.automation.get(i.envelope)?;
    let pool = project.automation_items.pool(i.pool)?;
    let mut points = pool.points.clone();
    let at = i.into_pool(time_of(project, env, seconds), pool.length).clamp(0., pool.length);
    let (low, high) = automation::range(&env.target);
    let mut value = crate::value_at_lane(&env.target, lane);
    if i.amplitude == 0. {
        return None;
    }
    if (high - low).is_finite() {
        value = (low + (value - low - i.baseline * (high - low)) / i.amplitude).clamp(low, high);
    }
    match index {
        Some(index) => {
            let p = points.get_mut(index)?;
            p.at = at;
            p.value = value;
        }
        None => points.push(Point::new(at, value)),
    }
    points.sort_by(|a, b| a.at.total_cmp(&b.at));
    Some(single(A::SetPoolPoints { pool: i.pool, points }))
}

/// One handle per audible occurrence. A trim changes which loop is first.
/// The cap also keeps a malformed sub-sample pool from stalling a redraw.
pub fn handles(project: &ProjectState, env: &Envelope, i: &Item) -> Vec<(usize, f64, f64)> {
    let Some(pool) = project.automation_items.pool(i.pool) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let range = automation::range(&env.target);
    for (index, p) in pool.points.iter().enumerate() {
        let mut delta = p.at - i.offset;
        if i.loops {
            delta = delta.rem_euclid(pool.length);
        }
        while delta >= 0. && delta <= i.length * i.rate {
            let seconds = seconds_of(project, env, i.at + delta / i.rate);
            let lane = crate::lane_value(&env.target, i.levelled(p.value, range));
            out.push((index, seconds, lane));
            if out.len() >= 16384 {
                return out;
            }
            if !i.loops || delta + pool.length <= delta {
                break;
            }
            delta += pool.length;
        }
    }
    out
}

pub fn grip(project: &ProjectState, i: &Item, seconds: f64, lane: f64, pps: f64, height: f64, stretch: bool) -> Grip {
    let Some(env) = project.automation.get(i.envelope) else {
        return Grip::Move;
    };
    let left = (seconds - seconds_of(project, env, i.at)) * pps;
    let right = (seconds_of(project, env, i.at + i.length) - seconds) * pps;
    if (1. - lane) * (height - 4.) > 11.
        && let Some((index, _, _)) = handles(project, env, i)
            .into_iter()
            .find(|(_, at, y)| ((seconds - at) * pps).hypot((lane - y) * (height - 4.)) <= 6.)
    {
        return Grip::Point(index);
    }
    if left.min(right) < 6. {
        if left < right {
            Grip::Left
        } else if stretch {
            Grip::Stretch
        } else {
            Grip::Right
        }
    } else {
        Grip::Move
    }
}

/// Capture the selected piece of every lane with independent pools. Allocate
/// each pair of ids against the preceding change, then commit once.
pub fn capture_area(song: &ProjectState, ids: &[EnvelopeId], range: timeline::Range) -> Option<Edit> {
    let mut next = song.clone();
    let selection = Presence {
        time_selection: Some(range),
        ..Default::default()
    };
    let mut actions = Vec::new();
    for &envelope in ids {
        for action in plan(&next, &selection, ItemCurve::Capture { envelope, points: false })? {
            let action = project::ProjectAction::AutomationItems(action);
            next.apply_mut(&action).ok()?;
            actions.push(action);
        }
    }
    (!actions.is_empty()).then_some(Edit::Together(actions))
}

/// Bake only this instance. Refuse overlapping instances because removing
/// the top one would expose a different curve in the overlap.
fn to_points(song: &ProjectState, item: &Item, env: &Envelope) -> Option<Edit> {
    let end = item.at + item.length;
    if item.muted
        || song
            .automation_items
            .on(env.id)
            .any(|other| other.id != item.id && !other.muted && other.at < end && other.at + other.length > item.at)
    {
        return None;
    }
    let pool = song.automation_items.pool(item.pool)?;
    let isolated = automation::AutomationItems::from_parts([pool.clone()], [item.clone()]);
    let mut played = env.clone();
    played.points = automation::flatten(env, &isolated);
    if played.points.len() >= automation::MOST_POINTS {
        return None;
    }
    let points = automation::stretch::take(
        &played,
        &song.tempo,
        automation::Span {
            from: seconds_of(song, env, item.at),
            to: seconds_of(song, env, end),
        },
    );
    let write = automation::stretch::lay(env, &points)?;
    let mut actions = vec![
        write.into(),
        project::ProjectAction::AutomationItems(A::RemoveAutomationItem { id: item.id }),
    ];
    if !song
        .automation_items
        .items()
        .iter()
        .any(|other| other.id != item.id && other.pool == item.pool)
    {
        actions.push(project::ProjectAction::AutomationItems(A::RemovePool { pool: item.pool }));
    }
    Some(Edit::Together(actions))
}
