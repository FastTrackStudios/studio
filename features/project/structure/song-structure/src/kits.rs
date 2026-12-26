//! A kit's recordings, the slices cut from them and the hits found in them
//! go together in a structure edit, or stay together: a mic or a slice left
//! where the others went from would play out of step with them.

use std::collections::{BTreeMap, BTreeSet};

use editing::{EditGroup, EditGroupId, Moment, service::source_of};
use item::{Item, ItemId};
use project::ProjectState;
use tempo_map::SAME_TIME;

use crate::{layout::Layout, where_it_goes};

/// How long two recordings side by side may sound together and still be two
/// passes, seconds.
const JOINED: f64 = 0.010;

/// The shortest stretch worth keeping, seconds.
const SHORTEST: f64 = 0.001;

/// How far from where it was recorded a slice may play and still be of that
/// recording, seconds: a hit is moved by less, a slice pasted somewhere
/// else by more.
const ONE_MOMENT: f64 = 0.5;

/// Slices of two mics whose middles are this close are of one stroke, seconds.
const MOMENT: f64 = 0.02;

/// How much later an item starts, or why it stays (nothing to say of a
/// slice: its recording's reason is enough).
type Fate = Result<f64, Option<String>>;

/// What becomes of every item of the edit groups, and of the groups.
#[derive(Default)]
pub(crate) struct Kits {
    pub(crate) fates: BTreeMap<ItemId, Fate>,
    /// Those that changed: their hits, zones and what a hand decided gone
    /// along.
    pub(crate) groups: Vec<(EditGroupId, EditGroup)>,
}

/// Which of `recorded` the slice `slice` was cut from: the nearest that
/// plays what it does; none, of one pasted somewhere else.
fn cut_from(slice: &Item, recorded: &[(&Item, Fate)]) -> Option<usize> {
    let middle = slice.position + slice.length / 2.0;
    let content = slice.content_time(middle);
    let place = |item: &Item| item.timeline_time(content);
    recorded
        .iter()
        .enumerate()
        .filter(|(_, (item, _))| item.track == slice.track && source_of(item) == source_of(slice))
        .filter(|(_, (item, _))| item.position <= place(item) && place(item) < item.end())
        .filter(|(_, (item, _))| (place(item) - middle).abs() <= ONE_MOMENT)
        .min_by(|(_, (a, _)), (_, (b, _))| (place(a) - middle).abs().total_cmp(&(place(b) - middle).abs()))
        .map(|(n, _)| n)
}

/// How much later what is at `at` on `items` (each with its fate) is: as
/// the item there, or the last before it.
fn later(items: &[(&Item, Fate)], at: f64) -> f64 {
    let there = items.iter().find(|(item, _)| item.position <= at && at < item.end());
    let before = || {
        items
            .iter()
            .filter(|(item, _)| item.position <= at)
            .max_by(|(a, _), (b, _)| a.end().total_cmp(&b.end()))
    };
    there
        .or_else(before)
        .or(items.first())
        .and_then(|(_, fate)| fate.as_ref().ok())
        .copied()
        .unwrap_or(0.0)
}

/// Each pass with something in it that stays stays whole, saying why.
fn kept_together(recorded: &mut [(&Item, Fate)]) {
    recorded.sort_by(|(a, _), (b, _)| a.position.total_cmp(&b.position));
    let mut from = 0;
    while from < recorded.len() {
        let mut end = recorded[from].0.end();
        let mut until = from + 1;
        while recorded.get(until).is_some_and(|(item, _)| item.position < end - JOINED) {
            end = end.max(recorded[until].0.end());
            until += 1;
        }
        let pass = &mut recorded[from..until];
        from = until;
        let Some(why) = pass.iter().find_map(|(_, fate)| fate.clone().err()) else {
            continue;
        };
        for (_, fate) in pass.iter_mut().filter(|(_, fate)| moves(fate)) {
            let because = why.as_deref().unwrap_or("needs a look");
            *fate = Err(Some(format!("stays with what it was recorded with, which {because}")));
        }
    }
}

fn moves(fate: &Fate) -> bool {
    fate.as_ref().is_ok_and(|by| by.abs() > SAME_TIME)
}

/// Where a stretch over `recorded` is now: with what it is over, or, when
/// that went several ways, from the first to the last of it.
fn stretch(recorded: &[(&Item, Fate)], from: f64, until: f64) -> (f64, f64) {
    let over: Vec<(f64, f64, f64)> = recorded
        .iter()
        .filter(|(item, _)| item.position < until - SHORTEST && item.end() > from + SHORTEST)
        .map(|(item, fate)| (item.position, item.end(), fate.as_ref().ok().copied().unwrap_or(0.0)))
        .collect();
    let Some((_, _, by)) = over.first().copied() else {
        let by = later(recorded, from);
        return (from + by, until + by);
    };
    if over.iter().all(|(_, _, other)| (other - by).abs() <= SAME_TIME) {
        return (from + by, until + by);
    }
    let parts = over.iter().map(|(start, end, by)| (start.max(from) + by, end.min(until) + by));
    parts.reduce(|(a, b), (c, d)| (a.min(c), b.max(d))).unwrap_or((from, until))
}

/// How much later a slice pasted away from its recording is: as the middle
/// of it, for it may start a little before the bar it is in.
fn pasted(slice: &Item, layout: &Layout) -> Fate {
    let middle = slice.position + slice.length / 2.0;
    let Some(block) = layout.block_of(middle) else {
        return Err(layout.removed.as_ref().map(|removed| removed.why.clone()));
    };
    Ok(block.place(middle) - middle)
}

impl Kits {
    pub(crate) fn planned(project: &ProjectState, layout: &Layout) -> Kits {
        let mut out = Kits::default();
        for group in project.editing.groups() {
            let on = |cut: bool| {
                group.tracks.iter().flat_map(move |member| {
                    project.items.on(member.track).filter(move |item| match (member.lanes, cut) {
                        (Some(lanes), true) => item.lane == Some(lanes.edit),
                        (Some(lanes), false) => item.lane == Some(lanes.source),
                        (None, true) => false,
                        (None, false) => item_editing::plays(project, item),
                    })
                })
            };
            let fate = |item: &Item| -> Fate {
                match where_it_goes(item, layout).map_err(Some)? {
                    Some(_) if item.locked => Err(Some("is locked, so it stays where it was".into())),
                    to => Ok(to.map_or(0.0, |to| to - item.position)),
                }
            };
            let mut recorded: Vec<(&Item, Fate)> = on(false).map(|item| (item, fate(item))).collect();
            for slice in on(true).filter(|slice| slice.locked) {
                if let Some((_, fate)) = cut_from(slice, &recorded).map(|n| &mut recorded[n])
                    && moves(fate)
                {
                    *fate = Err(Some("has a locked slice, so it stays where it was".into()));
                }
            }
            // The takes on the mics' other lanes, heard by nobody, stay or go
            // together, and hold nothing that plays.
            let sources: BTreeSet<ItemId> = recorded.iter().map(|(item, _)| item.id).collect();
            let cut: BTreeSet<ItemId> = on(true).map(|item| item.id).collect();
            let of_mics = group.tracks.iter().flat_map(|member| project.items.on(member.track));
            let mut others: Vec<(&Item, Fate)> = of_mics
                .filter(|item| !sources.contains(&item.id) && !cut.contains(&item.id))
                .map(|item| (item, fate(item)))
                .collect();
            kept_together(&mut recorded);
            kept_together(&mut others);
            // One pasted on every mic is one thing too: locked on one of
            // them, it stays on all.
            let middle = |item: &Item| item.position + item.length / 2.0;
            let held: Vec<f64> = on(true)
                .filter(|slice| slice.locked && cut_from(slice, &recorded).is_none())
                .map(middle)
                .collect();
            let of_pasted = |slice: &Item| {
                let goes = pasted(slice, layout);
                let is_held = held.iter().any(|at| (at - middle(slice)).abs() < MOMENT);
                if is_held && moves(&goes) {
                    return Err(Some("is pasted with a locked slice, so it stays where it was".into()));
                }
                goes
            };
            let slices: Vec<(&Item, Fate)> = on(true)
                .map(|slice| {
                    let goes = cut_from(slice, &recorded);
                    let goes = goes.map_or_else(|| of_pasted(slice), |n| recorded[n].1.clone().map_err(|_| None));
                    (slice, goes)
                })
                .collect();
            if recorded.iter().chain(&slices).any(|(_, fate)| moves(fate)) {
                // Until the first cut what plays is what was recorded.
                let played = if slices.is_empty() { &recorded } else { &slices };
                let to = |items: &[(&Item, Fate)], at: f64| Moment::At((at + later(items, at)).max(0.0));
                let span = |from: f64, until: f64| Some(stretch(&recorded, from, until));
                out.groups
                    .push((group.id, group.retimed_with(|at| to(&recorded, at), |at| to(played, at), span)));
            }
            let every = recorded.into_iter().chain(others).chain(slices);
            out.fates.extend(every.map(|(item, fate)| (item.id, fate)));
        }
        out
    }
}
