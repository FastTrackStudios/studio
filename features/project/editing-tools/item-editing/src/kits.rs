//! Edit groups when time is put in or taken out. What plays on their edit
//! lanes is cut from their source lanes, where each hit is a little earlier
//! or later: a moment of the song is another place on each. Both lanes are
//! cut at theirs, between the same two hits, and the hits found, the fills
//! and what a hand decided about them go along; or the next cut would put
//! the old song back.

use alloc::{vec, vec::Vec};

use editing::{EditGroup, EditGroupId, EditLanes, EditingAction, Moment, service::SOURCE};
use item::{Item, ItemError, ItemId};
use project::{ProjectAction, ProjectState};
use track::TrackId;

use crate::{Edited, edited::SHORTEST};

/// How long before its hit a slice may start and still be the one that is
/// meant by the hit's place (a bar line it was moved to), seconds.
const LEAD: f64 = 0.015;

/// One moment on the lanes of a group.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seam {
    pub played: f64,
    pub recorded: f64,
}

impl Seam {
    fn both(at: f64) -> Seam {
        Seam { played: at, recorded: at }
    }
}

/// A stretch of a group's lanes that goes, and how much later things come
/// that much earlier.
#[derive(Debug, Clone, Copy)]
pub struct Gone {
    from: Seam,
    until: Seam,
    seconds: f64,
}

/// The edit groups all of whose tracks are in `tracks`.
pub fn whole<'a>(project: &'a ProjectState, tracks: &'a [TrackId]) -> impl Iterator<Item = &'a EditGroup> + 'a {
    project
        .editing
        .groups()
        .iter()
        .filter(|group| !group.tracks.is_empty() && group.tracks.iter().all(|member| tracks.contains(&member.track)))
}

fn lanes_of(group: &EditGroup, track: TrackId) -> Option<EditLanes> {
    group.tracks.iter().find(|member| member.track == track)?.lanes
}

/// Whether `item` is on its group's edit lane (`Some(true)`), or on its
/// source lane.
fn on_edit(group: &EditGroup, item: &Item) -> Option<bool> {
    let lanes = lanes_of(group, item.track)?;
    let lane = item.lane?;
    (lane == lanes.edit).then_some(true).or((lane == lanes.source).then_some(false))
}

/// Where the song's `at` is on the lanes of `group`: on the edit lane where
/// the slice whose hit is there starts, on the source lane the same place of
/// the recording. A group is cut as one, so one track says it for all.
pub fn seam(project: &ProjectState, group: &EditGroup, at: f64) -> Seam {
    let read = |member: &editing::GroupTrack| {
        let lanes = member.lanes?;
        let on = |lane| project.items.on(member.track).filter(move |item| item.lane == Some(lane));
        let slice = on(lanes.edit)
            .filter(|slice| slice.position <= at + SHORTEST && slice.end() > at)
            .max_by(|a, b| a.position.total_cmp(&b.position))?;
        let played = if slice.position >= at - LEAD { slice.position } else { at };
        let content = slice.content_time(played);
        let recorded = on(lanes.source)
            .filter(|whole| whole.data.get(SOURCE) == slice.data.get(SOURCE))
            .map(|whole| (whole, whole.timeline_time(content)))
            .filter(|(whole, there)| *there >= whole.position - SHORTEST && *there <= whole.end() + SHORTEST)
            .map(|(_, there)| there)
            .min_by(|a, b| (a - played).abs().total_cmp(&(b - played).abs()))?;
        Some(Seam { played, recorded })
    };
    group.tracks.iter().find_map(read).unwrap_or(Seam::both(at))
}

/// Where `at` is for `item`, in a group of `seams` or in none.
pub fn place(seams: &[(&EditGroup, Seam)], item: &Item, at: f64) -> f64 {
    seams
        .iter()
        .find_map(|(group, seam)| on_edit(group, item).map(|edit| if edit { seam.played } else { seam.recorded }))
        .unwrap_or(at)
}

/// Whether slice `item` only fades out over `at`, under the next one: it is
/// left whole.
fn only_fades(item: &Item, at: f64) -> bool {
    item.position < at && item.end() - at <= item.fade_out.seconds + SHORTEST
}

/// Whether `item` is a slice of a group of `seams` that [`only_fades`] there.
pub fn fades_over(seams: &[(&EditGroup, Seam)], item: &Item, at: f64) -> bool {
    seams.iter().any(|(group, _)| is_edited(group, item)) && only_fades(item, at)
}

impl Gone {
    /// `from` to `until` taken out of the lanes of `group`. A stretch that
    /// was asked for closes by its own length, one that is only what slices
    /// covered by theirs.
    pub fn of(project: &ProjectState, group: &EditGroup, (from, until): (f64, f64), asked: bool) -> Gone {
        let (from_seam, until_seam) = (seam(project, group, from), seam(project, group, until));
        Gone {
            from: from_seam,
            until: until_seam,
            seconds: if asked {
                until - from
            } else {
                (until_seam.played - from_seam.played).max(0.0)
            },
        }
    }

    fn span(&self, played: bool) -> (f64, f64) {
        if played {
            (self.from.played, self.until.played)
        } else {
            (self.from.recorded, self.until.recorded)
        }
    }
}

/// Whether `item` is on either lane of `group`.
pub fn is_on(group: &EditGroup, item: &Item) -> bool {
    on_edit(group, item).is_some()
}

/// Whether `item` is on the edit lane of `group`.
pub fn is_edited(group: &EditGroup, item: &Item) -> bool {
    on_edit(group, item) == Some(true)
}

/// `item`, on a lane of `group`, cut at the ends of every stretch of `gone`
/// (in order) in it: the pieces inside them, to be removed.
///
/// # Errors
/// What the item contract refuses.
pub fn cut_out(to: &mut Edited, group: &EditGroup, item: &Item, gone: &[Gone]) -> Result<Vec<ItemId>, ItemError> {
    let edited = is_edited(group, item);
    let mut out = Vec::new();
    let mut piece = item.id;
    for stretch in gone {
        let (from, until) = stretch.span(edited);
        let Some(now) = to.item(piece) else { break };
        if now.end() <= from + SHORTEST || now.position >= until - SHORTEST || (edited && only_fades(&now, from)) {
            continue;
        }
        let inside = to.split(piece, from)?.unwrap_or(piece);
        out.push(inside);
        if edited && only_fades(&now, until) {
            break;
        }
        match to.split(inside, until)? {
            Some(later) => piece = later,
            None => break,
        }
    }
    Ok(out)
}

/// How much earlier `item`, on a lane of `group`, comes once `gone` is.
pub fn earlier(group: &EditGroup, gone: &[Gone], item: &Item) -> f64 {
    let edited = is_edited(group, item);
    let before = |gone: &&Gone| item.position >= gone.span(edited).1 - SHORTEST;
    gone.iter().filter(before).map(|gone| gone.seconds).sum()
}

/// Every group of `changed` in place of the one it was. All are taken out
/// and put back, so they stay in their order.
fn put(project: &ProjectState, changed: &[(EditGroupId, EditGroup)]) -> Vec<ProjectAction> {
    let groups = project.editing.groups();
    let now = |was: &EditGroup| {
        changed
            .iter()
            .find(|(id, _)| *id == was.id)
            .map_or_else(|| was.clone(), |(_, now)| now.clone())
    };
    let after: Vec<EditGroup> = groups.iter().map(now).collect();
    if after == groups {
        return vec![];
    }
    let gone = groups.iter().map(|group| EditingAction::RemoveEditGroup { id: group.id });
    gone.chain(after.into_iter().map(|group| EditingAction::AddEditGroup { group }))
        .map(ProjectAction::from)
        .collect()
}

/// What the groups keep, `gone` taken out from under each.
pub fn closed(project: &ProjectState, gone: &[(&EditGroup, Vec<Gone>)]) -> Vec<ProjectAction> {
    let changed: Vec<_> = gone
        .iter()
        .map(|(group, gone)| {
            let to = |at: f64, played: bool| {
                let mut by = 0.0;
                for stretch in gone {
                    let (from, until) = stretch.span(played);
                    if at >= until - SHORTEST {
                        by += stretch.seconds;
                    } else if at >= from - SHORTEST {
                        return Moment::Gone(from - by);
                    }
                }
                Moment::At(at - by)
            };
            (group.id, group.retimed(|at| to(at, false), |at| to(at, true)))
        })
        .collect();
    put(project, &changed)
}

/// What the groups keep, `seconds` put in at each one's seam.
pub fn opened(project: &ProjectState, seams: &[(&EditGroup, Seam)], seconds: f64) -> Vec<ProjectAction> {
    let changed: Vec<_> = seams
        .iter()
        .map(|(group, seam)| {
            let to = |at: f64, from: f64| Moment::At(if at >= from - SHORTEST { at + seconds } else { at });
            (group.id, group.retimed(|at| to(at, seam.recorded), |at| to(at, seam.played)))
        })
        .collect();
    put(project, &changed)
}
