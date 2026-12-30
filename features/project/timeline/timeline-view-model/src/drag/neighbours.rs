//! Snapping to what's there: a dragged item's or edge's place drawn to a
//! neighbour's edge or the edit cursor when it comes close, before the grid.

use std::collections::HashSet;

use item::ItemId;
use project::ProjectState;
use timeline::{Range, Timeline};
use track::TrackId;

use super::{Grab, along::along, lanes::TakeLanes};
use crate::gesture::PointerAt;

/// How close an edge comes before it's drawn to another, pixels.
pub const SNAP_PX: f64 = 8.0;

/// `at` moved so what `grab` drags lands on the nearest edge within
/// [`SNAP_PX`], when that's nearer than where the grid puts it (`gridded`);
/// else `gridded`. A copy also lands on the edges of what it's copied from.
#[must_use]
pub fn pointer(
    project: &ProjectState,
    timeline: &Timeline,
    grab: Grab,
    (at, gridded): (PointerAt, PointerAt),
    hits: &[f64],
    pixels_per_second: f64,
    copy: bool,
) -> PointerAt {
    let Some((moving, edges)) = dragged(project, timeline, grab, at) else {
        return gridded;
    };
    let targets = timeline.view.targets;
    if !(targets.edges || targets.cursor || targets.marks || targets.razor || targets.hits || targets.stretch) {
        return gridded;
    }
    let within = SNAP_PX / pixels_per_second.max(f64::EPSILON);
    let mut best = within.min(if gridded.seconds == at.seconds {
        f64::INFINITY
    } else {
        (gridded.seconds - at.seconds).abs()
    });
    let mut by = None;
    let mut near = |target: f64| {
        for edge in &edges {
            if (target - edge).abs() <= best {
                best = (target - edge).abs();
                by = Some(target - edge);
            }
        }
    };
    if targets.cursor {
        near(timeline.presence.edit_cursor);
    }
    if targets.marks {
        for marker in project.marks.markers() {
            near(marker.at);
        }
        for region in project.marks.regions() {
            near(region.start);
            near(region.end);
        }
    }
    if targets.razor {
        for area in &timeline.presence.razor {
            near(area.range.start);
            near(area.range.end);
        }
    }
    if targets.hits {
        for edge in &edges {
            let i = hits.partition_point(|at| at < edge);
            for hit in hits.iter().skip(i.saturating_sub(1)).take(2) {
                near(*hit);
            }
        }
    }
    if targets.edges || targets.stretch {
        let tracks: HashSet<TrackId> = moving
            .iter()
            .filter_map(|id| Some(project.items.get(*id)?.track))
            .take(1)
            .chain(at.track)
            .collect();
        let left_out: HashSet<ItemId> = if copy { HashSet::new() } else { moving.into_iter().collect() };
        let lanes = TakeLanes::of(project, timeline);
        for item in project
            .items
            .all()
            .iter()
            .filter(|item| tracks.contains(&item.track) && !left_out.contains(&item.id))
        {
            if lanes.shown(item.track)
                || lanes.plays(
                    item,
                    Range {
                        start: item.position,
                        end: item.end(),
                    },
                )
            {
                if targets.edges {
                    near(item.position);
                    near(item.end());
                }
                if targets.stretch {
                    for marker in &item.stretch_markers {
                        near(item.position + marker.position / item.rate);
                    }
                }
            }
        }
    }
    by.map_or(gridded, |by| PointerAt {
        seconds: at.seconds + by,
        ..at
    })
}

/// The items `grab` moves, the one held first, and where its edges would be
/// with the pointer at `at`: none when it doesn't snap to edges.
fn dragged(project: &ProjectState, timeline: &Timeline, grab: Grab, at: PointerAt) -> Option<(Vec<ItemId>, Vec<f64>)> {
    let going = |item: ItemId| along(project, timeline, item).iter().map(|item| item.id).collect::<Vec<_>>();
    match grab {
        Grab::Move { item, offset, .. } => {
            let start = at.seconds - offset;
            let clip = project.items.get(item)?;
            let mut edges = vec![start, start + clip.length];
            if clip.snap_offset > 0.0 {
                edges.push(start + clip.snap_offset);
            }
            Some((going(item), edges))
        }
        Grab::Trim { item, .. } | Grab::Stretch { item, .. } => Some((going(item), vec![at.seconds])),
        Grab::Roll { join, from } if join.touches() => {
            let mut moving = going(join.before);
            moving.extend(going(join.after));
            Some((moving, vec![join.start + at.seconds - from]))
        }
        _ => None,
    }
}
