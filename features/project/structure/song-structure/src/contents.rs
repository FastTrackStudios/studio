//! Explicit region edits. Nothing may be left behind or cut at a boundary.
use super::*;
use item_editing::{ArrangeRequest, On, plan_scoped};
use song_key::{KeyChange, SongKeyAction};

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Operation {
    Duplicate,
    Earlier,
    Later,
    Delete,
}

#[derive(Debug)]
pub struct Preview {
    pub actions: Vec<ProjectAction>,
    pub items: usize,
    pub order: Vec<String>,
}

fn lane(project: &ProjectState, lane: Option<u32>) -> Vec<&Region> {
    let mut regions: Vec<_> = project
        .marks
        .regions()
        .iter()
        .filter(|r| r.lane.unwrap_or_default() == lane.unwrap_or_default())
        .collect();
    regions.sort_by(|a, b| a.start.total_cmp(&b.start));
    regions
}

/// Plan and validate the complete batch before offering confirmation.
///
/// # Errors
/// Refuse a missing neighbour, overlap, locked item or unsupported edit.
pub fn plan(project: &ProjectState, id: MarkId, op: Operation) -> Result<Preview, String> {
    use Operation::*;
    let region = project.marks.region(id).ok_or("This region no longer exists.")?;
    let (from, to) = (region.start, region.end);
    if from < 0. || to - from <= SAME_TIME {
        return Err("Choose a region with a positive length inside the song.".into());
    }
    let siblings = lane(project, region.lane);
    let index = siblings.iter().position(|r| r.id == id).ok_or("Region not found.")?;
    let (layout, start, end) = match op {
        Duplicate => (Layout::duplicating(from, to), from, f64::INFINITY),
        Delete => (Layout::removing(from, to, String::new(), String::new()), from, f64::INFINITY),
        Earlier | Later => {
            let other = if op == Earlier {
                index.checked_sub(1).and_then(|i| siblings.get(i))
            } else {
                siblings.get(index + 1)
            }
            .ok_or("There is no adjacent region in that direction.")?;
            let before = if op == Earlier { other.start } else { other.end };
            (
                Layout::moving(from, to, before, Default::default()),
                from.min(before),
                to.max(before),
            )
        }
    };
    let affected = |a: f64, b: f64| a < end - SAME_TIME && b > start + SAME_TIME;
    if siblings
        .windows(2)
        .any(|pair| pair[0].end > pair[1].start + SAME_TIME && affected(pair[1].start, pair[0].end))
    {
        return Err("Resolve the overlapping regions on this lane first.".into());
    }
    if project
        .track_marks
        .tracks()
        .any(|(_, t)| t.markers.iter().any(|m| m.at >= start && m.at < end) || t.regions.iter().any(|r| affected(r.start, r.end)))
        || project.automation_items.items().iter().any(|a| affected(a.at, a.at + a.length))
    {
        return Err("The edit would leave track marks or automation items behind.".into());
    }
    let mut ids = Vec::new();
    let mut first = to;
    let mut groups = std::collections::BTreeMap::new();
    for item in project.items.all() {
        let inside = item.position >= from - SAME_TIME && item.position < to - SAME_TIME;
        if let Some(group) = item.group {
            let fate = (inside, layout.start(item.position).map(|at| at - item.position));
            if let Some((was, offset)) = groups.insert(group, fate)
                && (was != inside || offset.zip(fate.1).is_some_and(|(a, b)| (a - b).abs() > SAME_TIME))
            {
                return Err("This edit would separate grouped items.".into());
            }
        }
        if !affected(item.position, item.end()) {
            continue;
        }
        if item.locked {
            return Err("Unlock the affected items first.".into());
        }
        if item.position < start - SAME_TIME
            || item.end() > end + SAME_TIME
            || (item.position < from - SAME_TIME && item.end() > from + SAME_TIME)
            || (inside && item.end() > to + SAME_TIME)
        {
            return Err("An item crosses a region boundary. Split or trim it first.".into());
        }
        if inside {
            ids.push(item.id);
            first = first.min(item.position);
        }
    }
    if matches!(op, Duplicate | Delete)
        && ids
            .iter()
            .filter_map(|id| project.items.get(*id))
            .any(|item| project.editing.groups().iter().any(|group| group.has(item.track)))
    {
        return Err("The region contains recordings from an edit group. Copy or delete them as a group.".into());
    }
    let mut state = project.clone();
    let mut actions = Vec::new();
    let items = ids.len();
    if op == Delete && items > 0 {
        actions = edit_items(
            &state,
            ArrangeRequest::RemoveItems {
                on: On::items(ids.clone()),
                close: false,
            },
            items,
            false,
        )?;
        state = project.apply_all(&actions).map_err(|e| e.to_string())?;
    }
    state.automation.leave_points = false;
    let planned = laid_out(&state, &layout, None);
    if !planned.needs_a_look.is_empty() {
        return Err("One or more items cannot move as a whole.".into());
    }
    actions.extend(planned.actions);
    keys(project, &layout, &mut actions);
    let mut copies = Vec::new();
    points(project, &layout, &mut actions)?;
    if op == Duplicate {
        copy_marks(project, region, &mut actions, &mut copies)?;
        if items > 0 {
            let mut shifted = project.apply_all(&actions).map_err(|e| e.to_string())?;
            shifted.automation.leave_points = true;
            actions.extend(edit_items(
                &shifted,
                ArrangeRequest::CopyItems {
                    on: On::items(ids),
                    to: first + (to - from),
                    track: None,
                },
                items,
                true,
            )?);
        }
    }
    let after = project.apply_all(&actions).map_err(|e| e.to_string())?;
    chart(project, &after, &copies, &mut actions)?;
    let order = lane(&after, region.lane).iter().map(|r| r.name.clone()).collect();
    Ok(Preview { actions, items, order })
}

fn edit_items(state: &ProjectState, request: ArrangeRequest, count: usize, copy: bool) -> Result<Vec<ProjectAction>, String> {
    let result = plan_scoped(state, &request, false).map_err(|e| e.to_string())?;
    let changed = if copy {
        result.report.made.len()
    } else {
        result.report.removed as usize
    };
    if changed != count || !result.report.left.is_empty() {
        return Err("The selection cannot be edited as a whole.".into());
    }
    Ok(result.items.into_iter().map(ProjectAction::Item).chain(result.carried).collect())
}

fn copy_marks(
    project: &ProjectState,
    region: &Region,
    actions: &mut Vec<ProjectAction>,
    copies: &mut Vec<(MarkId, MarkId)>,
) -> Result<(), String> {
    let marks = &project.marks;
    let mut last = marks
        .markers()
        .iter()
        .map(|m| m.id.0)
        .chain(marks.regions().iter().map(|r| r.id.0))
        .max()
        .unwrap_or_default();
    let mut fresh = || {
        last = last.checked_add(1).ok_or("No free marker number.")?;
        Ok::<_, String>(MarkId(last))
    };
    let by = region.length();
    for m in marks.markers().iter().filter(|m| region.contains(m.at)) {
        let mut marker = m.clone();
        marker.id = fresh()?;
        marker.number = None;
        marker.at += by;
        actions.push(ProjectAction::Marker(MarkerAction::AddMarker { marker }));
    }
    for r in marks.regions().iter().filter(|r| r.start >= region.start && r.end <= region.end) {
        let mut copy = r.clone();
        copy.id = fresh()?;
        copies.push((r.id, copy.id));
        copy.number = None;
        copy.start += by;
        copy.end += by;
        actions.push(ProjectAction::Marker(MarkerAction::AddRegion { region: copy }));
    }
    Ok(())
}

// Restore the prevailing key at a join even when no change sat on the cut.
fn keys(project: &ProjectState, layout: &Layout, actions: &mut Vec<ProjectAction>) {
    let old = project.key.changes();
    if old.is_empty() {
        return;
    }
    let mut blocks: Vec<_> = layout.blocks.iter().collect();
    blocks.sort_by(|a, b| a.at.total_cmp(&b.at));
    let mut next: Vec<KeyChange> = old.iter().copied().filter(|c| c.at < 0.).collect();
    for b in blocks {
        if let Some(key) = project.key.key_at(b.from)
            && next.last().is_none_or(|c| c.key != key)
            && !old.iter().any(|c| c.at == b.from)
        {
            next.push(KeyChange { at: b.at, key });
        }
        next.extend(old.iter().filter(|c| c.at >= b.from && c.at < b.to).map(|c| KeyChange {
            at: b.place(c.at),
            key: c.key,
        }));
    }
    for c in old.iter().filter(|c| !next.contains(c)) {
        actions.push(ProjectAction::SongKey(SongKeyAction::RemoveKeyChange { at: c.at }));
    }
    for c in next.iter().filter(|c| !old.contains(c)) {
        actions.push(ProjectAction::SongKey(SongKeyAction::SetKeyChange { change: *c }));
    }
}

fn points(project: &ProjectState, layout: &Layout, actions: &mut Vec<ProjectAction>) -> Result<(), String> {
    use marker::PointOfInterestAction::*;
    let points = project.points_of_interest.points();
    let mut last = points.iter().map(|p| p.id.0).max().unwrap_or_default();
    for point in points {
        let id = point.id;
        match layout.start(point.at) {
            None => actions.push(ProjectAction::PointsOfInterest(RemovePointsOfInterest { ids: vec![id] })),
            Some(at) if (at - point.at).abs() > SAME_TIME => actions.push(ProjectAction::PointsOfInterest(MovePointOfInterest { id, at })),
            _ => {}
        }
        if let Some(block) = layout.blocks.iter().find(|b| b.copy && (b.from..b.to).contains(&point.at)) {
            last = last.checked_add(1).ok_or("No free point number.")?;
            let mut copy = point.clone();
            copy.id = MarkId(last);
            copy.at = block.place(point.at);
            actions.push(ProjectAction::PointsOfInterest(AddPointOfInterest { point: copy }));
        }
    }
    Ok(())
}

// Typed chart sections refer to regions by identity. Keep linked bars linked,
// but never reuse a section, bar or chord id for an independent copy.
fn chart(
    project: &ProjectState,
    after: &ProjectState,
    copies: &[(MarkId, MarkId)],
    actions: &mut Vec<ProjectAction>,
) -> Result<(), String> {
    use chart_document::{BarId, ChordId, Event, SectionId};
    let Some(old) = &project.chart.document else { return Ok(()) };
    if old.sections.iter().any(|s| project.marks.region(s.region).is_none()) {
        return Err("Link the chart sections to regions before changing their order.".into());
    }
    let mut document = old.clone();
    document.sections.retain(|s| after.marks.region(s.region).is_some());
    let mut last = old.largest_id();
    let mut fresh = || {
        last = last.checked_add(1).ok_or("No free chart number.")?;
        Ok::<_, String>(last)
    };
    for &(source, id) in copies {
        for section in old.sections.iter().filter(|s| s.region == source) {
            let mut copy = section.clone();
            copy.id = SectionId(fresh()?);
            copy.region = id;
            let overrides = copy.link.iter_mut().flat_map(|l| l.overrides.iter_mut().map(|o| &mut o.with));
            for bar in copy.bars.iter_mut().chain(overrides) {
                bar.id = BarId(fresh()?);
                for event in &mut bar.events {
                    if let Event::Chord(chord) = event {
                        chord.id = ChordId(fresh()?);
                    }
                }
            }
            document.sections.push(copy);
        }
    }
    let start = |id| after.marks.region(id).map_or(0., |r| r.start);
    document.sections.sort_by(|a, b| start(a.region).total_cmp(&start(b.region)));
    if &document != old {
        let action = ProjectAction::SongChart(song_chart::SongChartAction::SetDocument { document });
        after.apply_all(std::slice::from_ref(&action)).map_err(|e| e.to_string())?;
        actions.push(action);
    }
    Ok(())
}
