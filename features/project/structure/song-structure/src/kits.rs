//! A kit's recordings, the slices cut from them and the hits found in them
//! go together in a structure edit, or stay together: a mic or a slice left
//! where the others went from would play out of step with them.

use std::collections::BTreeMap;

use editing::{EditGroup, EditGroupId, Moment, service::source_of};
use item::{Item, ItemId};
use project::ProjectState;

use crate::{layout::Layout, where_it_goes};

/// How long two recordings side by side may sound together and still be two
/// passes, seconds.
const JOINED: f64 = 0.010;

/// The shortest stretch worth keeping, seconds.
const SHORTEST: f64 = 0.001;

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
/// plays what it does.
fn cut_from(slice: &Item, recorded: &[(&Item, Fate)]) -> Option<usize> {
    let middle = slice.position + slice.length / 2.0;
    let content = slice.content_time(middle);
    let place = |item: &Item| item.timeline_time(content);
    recorded
        .iter()
        .enumerate()
        .filter(|(_, (item, _))| item.track == slice.track && source_of(item) == source_of(slice))
        .filter(|(_, (item, _))| item.position <= place(item) && place(item) < item.end())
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
        let mut end = f64::NEG_INFINITY;
        let apart = recorded[from..].iter().position(|(item, _)| {
            let next = end > f64::NEG_INFINITY && item.position >= end - JOINED;
            end = end.max(item.end());
            next
        });
        let pass = from..apart.map_or(recorded.len(), |n| from + n);
        from = pass.end;
        let why = recorded[pass.clone()].iter().find_map(|(_, fate)| fate.clone().err());
        let Some(why) = why else { continue };
        for (_, fate) in recorded[pass].iter_mut().filter(|(_, fate)| fate.is_ok()) {
            let because = why.as_deref().unwrap_or("needs a look");
            *fate = Err(Some(format!("stays with what it was recorded with, which {because}")));
        }
    }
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
                if item.locked {
                    return Err(Some("is locked, so it stays where it was".into()));
                }
                let to = where_it_goes(item, layout).map_err(Some)?;
                Ok(to.map_or(0.0, |to| to - item.position))
            };
            let mut recorded: Vec<(&Item, Fate)> = on(false).map(|item| (item, fate(item))).collect();
            let moves = |fate: &Fate| fate.as_ref().is_ok_and(|by| *by != 0.0);
            for slice in on(true).filter(|slice| slice.locked) {
                if let Some((_, fate)) = cut_from(slice, &recorded).map(|n| &mut recorded[n])
                    && moves(fate)
                {
                    *fate = Err(Some("has a locked slice, so it stays where it was".into()));
                }
            }
            kept_together(&mut recorded);
            let slices: Vec<(&Item, Fate)> = on(true)
                .map(|slice| {
                    let goes = cut_from(slice, &recorded).map_or_else(|| fate(slice), |n| recorded[n].1.clone().map_err(|_| None));
                    (slice, goes)
                })
                .collect();
            if recorded.iter().chain(&slices).any(|(_, fate)| moves(fate)) {
                // Until the first cut what plays is what was recorded.
                let played = if slices.is_empty() { &recorded } else { &slices };
                let to = |items: &[(&Item, Fate)], at: f64| Moment::At((at + later(items, at)).max(0.0));
                // A stretch ends with what is before its end.
                let span = |from: f64, until: f64| {
                    let (from, until) = (from + later(&recorded, from), until + later(&recorded, until - SHORTEST));
                    (until - from >= SHORTEST).then_some((from, until))
                };
                out.groups
                    .push((group.id, group.retimed_with(|at| to(&recorded, at), |at| to(played, at), span)));
            }
            out.fates
                .extend(recorded.into_iter().chain(slices).map(|(item, fate)| (item.id, fate)));
        }
        out
    }
}
