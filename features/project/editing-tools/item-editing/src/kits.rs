//! Edit groups when time is put in or taken out. What plays on their edit
//! lanes is cut from their source lanes, where each hit is a little earlier
//! or later: a moment of the song is another place on each. Both lanes are
//! cut at theirs, between the same two hits, and the hits found, the fills
//! and what a hand decided about them go along; or the next cut would put
//! the old song back.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    string::String,
    vec,
    vec::Vec,
};

use comping::LaneId;
use editing::{EditGroup, EditGroupId, EditingAction, GroupTrack, Moment, service::SOURCE};
use item::{Item, ItemError, ItemId, Items};
use project::{ProjectAction, ProjectState};
use track::TrackId;

use crate::{Edited, Groups, edited::SHORTEST, plays, reach::plays_in};

/// How long before its hit a slice may start and still be the one that is
/// meant by the hit's place (a bar line it was moved to), seconds.
const LEAD: f64 = 0.015;

/// One moment on the lanes of a group.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seam {
    pub played: f64,
    pub recorded: f64,
}

/// A stretch of a group's lanes that goes, and how much earlier what is
/// after it comes on each.
#[derive(Debug, Clone, Copy)]
pub struct Gone {
    from: Seam,
    until: Seam,
    played: f64,
    recorded: f64,
}

/// How far a place on the edit lane may be from where it was recorded, s,
/// and the two still be one moment of the song: a hit is moved by less, a
/// slice pasted somewhere else by more.
const ONE_MOMENT: f64 = 0.5;

/// A group whose edit lane follows its source lane, with one track's items
/// on both, by time: a group is cut as one, so one track says it for all.
pub struct Kit<'a> {
    pub group: &'a EditGroup,
    slices: Vec<&'a Item>,
    whole: Vec<&'a Item>,
}

/// The edit groups all of whose tracks are in `tracks`.
pub fn whole<'a>(project: &'a ProjectState, tracks: &'a [TrackId]) -> impl Iterator<Item = Kit<'a>> + 'a {
    project
        .editing
        .groups()
        .iter()
        .filter(|group| !group.tracks.is_empty() && group.tracks.iter().all(|member| tracks.contains(&member.track)))
        .map(|group| Kit::of(project, group))
}

/// `tracks` and every track of the groups that `items` are of: their items
/// go together, those of a mic with nothing there too.
pub fn with_groups(project: &ProjectState, tracks: &[TrackId], items: &[Item]) -> Vec<TrackId> {
    let groups = project.editing.groups().iter();
    let reached = groups.filter(|group| items.iter().any(|item| is_on(group, item) || is_uncut(project, group, item)));
    let members = reached.flat_map(|group| group.tracks.iter().map(|member| member.track));
    let all: BTreeSet<TrackId> = tracks.iter().copied().chain(members).collect();
    all.into_iter().collect()
}

/// Whether `item` is on its group's edit lane (`Some(true)`), or on its
/// source lane.
fn on_edit(group: &EditGroup, item: &Item) -> Option<bool> {
    is_edit(group, item.track, item.lane?)
}

/// Whether `lane` of `track` is its edit lane in `group` (`Some(true)`), or
/// its source lane.
fn is_edit(group: &EditGroup, track: TrackId, lane: LaneId) -> Option<bool> {
    let lanes = group.tracks.iter().find(|member| member.track == track)?.lanes?;
    (lane == lanes.edit).then_some(true).or((lane == lanes.source).then_some(false))
}

/// Whether `item` is on either lane of `group`.
pub fn is_on(group: &EditGroup, item: &Item) -> bool {
    on_edit(group, item).is_some()
}

/// Whether `lane` of `track` is either lane of `group`.
pub fn has_lane(group: &EditGroup, track: TrackId, lane: LaneId) -> bool {
    is_edit(group, track, lane).is_some()
}

/// Whether `item` is a mic's recording in `group` before its first cut: the
/// mic has no lanes yet, and what it plays is what was recorded.
pub fn is_uncut(project: &ProjectState, group: &EditGroup, item: &Item) -> bool {
    let member = group.tracks.iter().find(|member| member.track == item.track);
    member.is_some_and(|member| member.lanes.is_none()) && plays(project, item)
}

/// `rows` of items, those of one kit's mics that play made one row: what is
/// done to a row is done to all of its mics at once.
pub fn as_one(project: &ProjectState, rows: Vec<Vec<Item>>) -> Vec<Vec<Item>> {
    let mut kits: BTreeMap<EditGroupId, Vec<Item>> = BTreeMap::new();
    let mut out = Vec::new();
    for row in rows {
        let kit = row.first().and_then(|item| project.editing.group_of(item.track));
        match kit.filter(|_| row.iter().all(|item| plays(project, item))) {
            Some(kit) => kits.entry(kit.id).or_default().extend(row),
            None => out.push(row),
        }
    }
    for mut row in kits.into_values() {
        row.sort_by(|a, b| a.position.total_cmp(&b.position));
        out.push(row);
    }
    out
}

/// Whether `item` is on the edit lane of `group`.
fn is_edited(group: &EditGroup, item: &Item) -> bool {
    on_edit(group, item) == Some(true)
}

impl<'a> Kit<'a> {
    fn of(project: &'a ProjectState, group: &'a EditGroup) -> Kit<'a> {
        let lanes_of = |member: &editing::GroupTrack| {
            let lanes = member.lanes?;
            let on = |lane| {
                let mut items: Vec<&Item> = project.items.on(member.track).filter(|item| item.lane == Some(lane)).collect();
                items.sort_by(|a, b| a.position.total_cmp(&b.position));
                items
            };
            Some((on(lanes.edit), on(lanes.source)))
        };
        // The mic that holds the most of the song says it for all: one
        // recorded for a verse knows nothing of the rest.
        let held = |whole: &[&Item]| whole.iter().map(|item| item.length).sum::<f64>();
        let (slices, whole) = group
            .tracks
            .iter()
            .filter_map(lanes_of)
            .filter(|(slices, whole)| !slices.is_empty() && !whole.is_empty())
            .reduce(|most, next| if held(&next.1) > held(&most.1) + SHORTEST { next } else { most })
            .unwrap_or_default();
        Kit { group, slices, whole }
    }

    /// Where the song's `at` is on its lanes: on the edit lane where the
    /// slice whose hit is there starts, on the source lane the same place
    /// of the recording. In a silence, as far before what comes next. None
    /// where what plays there isn't what was recorded there.
    pub fn seam(&self, at: f64) -> Option<Seam> {
        let there = self
            .slices
            .iter()
            .rev()
            .find(|slice| slice.position <= at + SHORTEST && slice.end() > at);
        let (played, recorded) = match there.or_else(|| self.slices.iter().find(|slice| slice.position > at)) {
            Some(slice) if slice.position >= at - LEAD => {
                let played = slice.position.min(at);
                (played, self.recorded(slice, slice.position)? - (slice.position - played))
            }
            Some(slice) => (at, self.recorded(slice, at)?),
            None => (at, at),
        };
        Some(Seam {
            played,
            recorded: recorded.max(0.0),
        })
    }

    /// Where what `slice` plays at `at` was recorded, if near.
    fn recorded(&self, slice: &Item, at: f64) -> Option<f64> {
        let content = slice.content_time(at);
        self.whole
            .iter()
            .filter(|whole| whole.data.get(SOURCE) == slice.data.get(SOURCE))
            .map(|whole| (whole, whole.timeline_time(content)))
            .filter(|(whole, there)| *there >= whole.position - SHORTEST && *there <= whole.end() + SHORTEST)
            .map(|(_, there)| there)
            .min_by(|a, b| (a - at).abs().total_cmp(&(b - at).abs()))
            .filter(|there| (there - at).abs() < ONE_MOMENT)
    }

    /// `from` to `until` taken out of its lanes. A stretch that was asked
    /// for closes by its own length, one that is only what slices covered
    /// by theirs.
    pub fn gone(&self, (from, until): (f64, f64), asked: bool) -> Option<Gone> {
        let (from_seam, until_seam) = (self.seam(from)?, self.seam(until)?);
        let played = if asked {
            until - from
        } else {
            (until_seam.played - from_seam.played).max(0.0)
        };
        Some(Gone {
            from: from_seam,
            until: until_seam,
            played,
            // From the song's start there is no room for what was recorded
            // before its line: the recording is then as much later.
            recorded: played.min(until_seam.recorded),
        })
    }
}

/// The track of the first item of `group` that is locked and reaches past `at`.
pub fn locked(project: &ProjectState, group: &EditGroup, at: f64) -> Option<String> {
    let held = |item: &&Item| item.locked && item.end() > at && (is_on(group, item) || is_uncut(project, group, item));
    let item = project.items.all().iter().find(held)?;
    project.tracks.get(item.track).map(|track| track.name.clone())
}

/// Where `at` is for `item`, in a group of `seams` or in none.
pub fn place(seams: &[(&EditGroup, Seam)], item: &Item, at: f64) -> f64 {
    item.lane.map_or(at, |lane| place_on(seams, (item.track, lane), at))
}

/// Where `at` is on a lane of a track, in a group of `seams` or in none.
pub fn place_on(seams: &[(&EditGroup, Seam)], (track, lane): (TrackId, LaneId), at: f64) -> f64 {
    seams
        .iter()
        .find_map(|(group, seam)| is_edit(group, track, lane).map(|edit| if edit { seam.played } else { seam.recorded }))
        .unwrap_or(at)
}

/// The stretches that go from a lane of a track in a group of `kits`, each
/// with how much earlier what is after it comes; none for any other lane.
pub fn gone_on(kits: &[(&EditGroup, Vec<Gone>)], (track, lane): (TrackId, LaneId)) -> Option<Vec<(f64, f64, f64)>> {
    kits.iter()
        .find_map(|(group, gone)| is_edit(group, track, lane).map(|edit| gone.iter().map(|gone| gone.on(edit)).collect()))
}

/// Whether slice `item` only fades out over `at`, under the next one: it is
/// left whole.
fn only_fades(items: &Items, item: &Item, at: f64) -> bool {
    let next = |other: &Item| {
        (other.lane, other.id != item.id) == (item.lane, true) && other.position > item.position && other.position <= at + SHORTEST
    };
    let tail = item.end() - at;
    // An ordinary crossfade's tail is one with nothing under it too: the
    // other mics' slices go on there.
    item.position < at && tail <= item.fade_out.seconds + SHORTEST && (tail <= LEAD || items.on(item.track).any(next))
}

/// Whether `item` is a slice of a group of `seams` that [`only_fades`] there.
pub fn fades_over(items: &Items, seams: &[(&EditGroup, Seam)], item: &Item, at: f64) -> bool {
    seams.iter().any(|(group, _)| is_edited(group, item)) && only_fades(items, item, at)
}

impl Gone {
    /// A stretch closed up alike on both lanes, or on a kit that has none yet.
    pub fn alike((from, until): (f64, f64)) -> Gone {
        let seam = |at| Seam { played: at, recorded: at };
        Gone {
            from: seam(from),
            until: seam(until),
            played: until - from,
            recorded: until - from,
        }
    }

    /// The stretch on the edit lane (`edit`) or the source lane, and how
    /// much earlier what is after it there comes.
    fn on(&self, edit: bool) -> (f64, f64, f64) {
        if edit {
            (self.from.played, self.until.played, self.played)
        } else {
            (self.from.recorded, self.until.recorded, self.recorded)
        }
    }

    /// The stretch as it plays.
    pub fn span(&self) -> (f64, f64) {
        (self.from.played, self.until.played)
    }
}

/// `item`, on a lane of `group`, cut at the ends of every stretch of `gone`
/// (in order) in it: the pieces inside them, to be removed. `before` is
/// what was there before any cut; `groups`, those the later pieces go in.
///
/// # Errors
/// What the item contract refuses.
pub fn cut_out(
    to: &mut Edited,
    before: &Items,
    group: &EditGroup,
    item: &Item,
    gone: &[Gone],
    groups: &mut Groups,
) -> Result<Vec<ItemId>, ItemError> {
    let edited = is_edited(group, item);
    let mut out = Vec::new();
    let mut piece = item.id;
    let over = |from: f64, until: f64| item.end() > from + SHORTEST && item.position < until - SHORTEST;
    for (n, (from, until, _)) in gone
        .iter()
        .map(|stretch| stretch.on(edited))
        .enumerate()
        .filter(|(_, (from, until, _))| over(*from, *until))
    {
        if edited && only_fades(before, item, from) {
            continue;
        }
        let inside = to.split(piece, from)?.unwrap_or(piece);
        out.push(inside);
        if edited && only_fades(before, item, until) {
            break;
        }
        match to.split(inside, until)? {
            Some(later) => {
                to.regroup(later, item.group, n, groups)?;
                piece = later;
            }
            None => break,
        }
    }
    Ok(out)
}

/// How much earlier `item`, on a lane of `group`, comes once `gone` is.
pub fn earlier(group: &EditGroup, gone: &[Gone], item: &Item) -> f64 {
    let edited = is_edited(group, item);
    let lane = gone.iter().map(|gone| gone.on(edited));
    lane.filter(|(_, until, _)| item.position >= until - SHORTEST)
        .map(|(_, _, seconds)| seconds)
        .sum()
}

/// Every group of `changed` in place of the one it was. All are taken out
/// and put back, so they stay in their order.
#[must_use]
pub fn groups_replaced(project: &ProjectState, changed: &[(EditGroupId, EditGroup)]) -> Vec<ProjectAction> {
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
                for (from, until, seconds) in gone.iter().map(|stretch| stretch.on(played)) {
                    if at >= until - SHORTEST {
                        by += seconds;
                    } else if at >= from - SHORTEST {
                        return Moment::Gone(from - by);
                    }
                }
                Moment::At((at - by).max(0.0))
            };
            (group.id, group.retimed(|at| to(at, false), |at| to(at, true)))
        })
        .collect();
    groups_replaced(project, &changed)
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
    groups_replaced(project, &changed)
}

/// Items of one mic by time, each with the furthest end so far.
struct Row<'a>(Vec<(&'a Item, f64)>);

impl<'a> Row<'a> {
    fn of(items: impl Iterator<Item = &'a Item>) -> Row<'a> {
        let mut row: Vec<(&Item, f64)> = items.map(|item| (item, item.end())).collect();
        row.sort_by(|(a, _), (b, _)| a.position.total_cmp(&b.position));
        let mut furthest = f64::NEG_INFINITY;
        for (_, till) in &mut row {
            furthest = furthest.max(*till);
            *till = furthest;
        }
        Row(row)
    }

    /// Those with `at` in them, the latest first.
    fn holding(&self, at: f64) -> impl Iterator<Item = &'a Item> + '_ {
        let after = self.0.partition_point(|(item, _)| item.position <= at + SHORTEST);
        let near = self.0[..after].iter().rev().take_while(move |(_, till)| *till > at);
        near.map(|(item, _)| *item).filter(move |item| item.end() > at)
    }
}

/// One mic's recordings, as they were and as they are.
struct Recorded<'a> {
    project: &'a ProjectState,
    /// It has no lanes yet: what was recorded is what plays, on any lane.
    uncut: bool,
    was: Row<'a>,
    now: Row<'a>,
    items: &'a Items,
    /// Those that are there since the edit.
    new: Vec<&'a Item>,
}

/// Whether two items play the same of the same recording at the same time.
fn same_sound(a: &Item, b: &Item) -> bool {
    let place = |item: &Item| {
        (
            item.id,
            item.lane,
            item.position,
            item.length,
            item.offset,
            item.rate,
            item.reversed,
        )
    };
    place(a) == place(b) && a.data.get(SOURCE) == b.data.get(SOURCE)
}

impl<'a> Recorded<'a> {
    fn of(project: &'a ProjectState, now: &'a Items, member: &GroupTrack) -> Recorded<'a> {
        let recorded = |item: &&Item| match member.lanes {
            Some(lanes) => item.lane == Some(lanes.source),
            None => plays(project, item),
        };
        let was: Vec<&Item> = project.items.on(member.track).filter(recorded).collect();
        let ids: BTreeSet<ItemId> = was.iter().map(|item| item.id).collect();
        // One that went off the track or the lane is not there any more.
        let lanes: BTreeSet<Option<LaneId>> = was.iter().map(|item| item.lane).collect();
        let is_new = |item: &Item| project.items.get(item.id).is_none();
        let there = now.on(member.track).filter(|item| lanes.contains(&item.lane));
        let there: Vec<&Item> = there.filter(|item| ids.contains(&item.id) || is_new(item)).collect();
        Recorded {
            project,
            uncut: member.lanes.is_none(),
            new: there.iter().copied().filter(|item| is_new(item)).collect(),
            now: Row::of(there.into_iter()),
            was: Row::of(was.into_iter()),
            items: now,
        }
    }

    fn went(&self) -> bool {
        let (was, now) = (&self.was.0, &self.now.0);
        was.len() != now.len() || was.iter().zip(now).any(|((was, _), (now, _))| !same_sound(was, now))
    }

    /// Where what was recorded at `at` is now, if this mic had anything
    /// there: where it was when it's gone.
    fn now(&self, at: f64) -> Option<f64> {
        let heard = |item: &&Item| !self.uncut || plays_in(self.project, item, (at, at + SHORTEST));
        let was = self.was.holding(at).find(heard)?;
        let content = was.content_time(at);
        let same = |item: &Item| (item.track, item.lane) == (was.track, was.lane) && item.data.get(SOURCE) == was.data.get(SOURCE);
        // Where it was, to the last bit, when it hasn't gone anywhere.
        let stayed = |item: &Item| same(item) && (item.content_time(at) - content).abs() < 1e-9;
        if self.now.holding(at).any(stayed) {
            return Some(at);
        }
        let itself = self.items.get(was.id).into_iter();
        let there = itself
            .chain(self.new.iter().copied())
            .filter(|item| same(item))
            .map(|item| (item.timeline_time(content), item))
            .filter(|(there, item)| *there >= item.position - SHORTEST && *there < item.end())
            .min_by(|(a, _), (b, _)| (a - at).abs().total_cmp(&(b - at).abs()));
        Some(there.map_or(at, |(there, _)| there))
    }

    /// The first and the last moment between `from` and `to` that it has
    /// something at: in the item that ends there, not in what follows it.
    fn within(&self, from: f64, to: f64) -> Option<(f64, f64)> {
        let over = self.was.0.iter().map(|(item, _)| item);
        over.filter(|item| item.position < to && item.end() > from)
            .map(|item| (item.position.max(from), (item.end() - 2.0 * SHORTEST).min(to)))
            .reduce(|(a, b), (c, d)| (a.min(c), b.max(d)))
    }
}

/// The groups whose recordings are somewhere else in `now`: their hits,
/// zones and what a hand decided gone along, wherever every mic went alike.
/// A kit that isn't cut yet has nothing else that says where its hits are.
#[must_use]
pub fn hits_go_along(project: &ProjectState, now: &Items) -> Vec<ProjectAction> {
    let changed: Vec<_> = project
        .editing
        .groups()
        .iter()
        .filter_map(|group| {
            let mics = group.tracks.iter().map(|member| Recorded::of(project, now, member));
            let mics: Vec<Recorded<'_>> = mics.collect();
            if !mics.iter().any(Recorded::went) {
                return None;
            }
            let there = |at: f64| {
                let mut there = mics.iter().filter_map(|mic| mic.now(at));
                let first = there.next().unwrap_or(at);
                let alike = there.all(|other| (other - first).abs() < SHORTEST);
                if alike { first.max(0.0) } else { at }
            };
            // A stretch goes as far as what is in it does. One whose two
            // ends went apart stays: what it was drawn over is there no more.
            let span = |from: f64, to: f64| {
                let within = mics.iter().filter_map(|mic| mic.within(from, to));
                let Some((first, last)) = within.reduce(|(a, b), (c, d)| (a.min(c), b.max(d))) else {
                    return Some((from, to));
                };
                let last = last.max(first);
                let (start, end) = (from + (there(first) - first), to + (there(last) - last));
                let whole = end - start >= editing::events::SAME_STROKE;
                Some(if whole { (start.max(0.0), end) } else { (from, to) })
            };
            // What is played is what was recorded until the first cut.
            let uncut = mics.iter().all(|mic| mic.uncut);
            let played = |at: f64| Moment::At(if uncut { there(at) } else { at });
            Some((group.id, group.retimed_with(|at| Moment::At(there(at)), played, span)))
        })
        .collect();
    groups_replaced(project, &changed)
}
