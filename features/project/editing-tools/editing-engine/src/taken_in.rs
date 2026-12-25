//! Takes comped into a kit after it was cut: a swipe or a punch over its
//! Edit lane plays another recording there, which the lanes an edit works
//! between know nothing of. Before the kit is heard or quantized again, each
//! such stretch is laid onto both of them, and what was marked of the
//! recording that was there is forgotten.

use comping::{Choice, Comping, CompingAction, Lane, LaneId};
use editing::{EditGroup, EditLanes, EditOutcome, EditingAction, GroupTrack, RequestError, Song, Span};
use item::{Item, ItemAction, ItemId, Items};

use crate::{cut::Ids, judge};

/// The lane made to be cut from; any other name is a take's own lane.
const SOURCE: &str = "Source";
/// Shorter than this is a seam, not a stretch, s.
const SHORTEST: f64 = 0.010;

/// What lays the takes in, and where the kit has another recording now.
pub(crate) struct TakenIn {
    pub outcome: EditOutcome,
    pub spans: Vec<Span>,
}

/// A stretch the comp takes from another lane than the edit's (none:
/// nothing plays there).
type Foreign = (Span, Option<LaneId>);

/// The takes `group`'s mics play beside their edit, laid into it, its Edit
/// lane playing again after. None when each plays its edit, or something
/// with nothing of it: that is no change to the edit.
///
/// # Errors
///
/// A take that plays backwards, which no edit cuts yet.
pub(crate) fn taken_in(song: &Song, group: &EditGroup) -> Result<Option<TakenIn>, RequestError> {
    let mut ids = Ids::of(song);
    let mut outcome = EditOutcome::default();
    let mut spans: Vec<Span> = Vec::new();
    for member in &group.tracks {
        let Some((lanes, comping, foreign)) = beside_the_edit(song, member) else {
            continue;
        };
        for (_, lane) in &foreign {
            let from = lane.map_or_else(Vec::new, |lane| song.on_lane(member.track, Some(lane)));
            judge::forwards(member.track, &from)?;
        }
        let crossfade = group.settings.xfade_ms / 1000.0;
        let edit = song.on_lane(member.track, Some(lanes.edit));
        outcome
            .items
            .extend(lay(song, member, &foreign, lanes.edit, edit, crossfade, &mut ids));
        let recorded: Vec<Foreign> = foreign
            .iter()
            .copied()
            .filter(|(_, lane)| lane.is_some_and(|lane| lane != lanes.source))
            .collect();
        if !recorded.is_empty() {
            let had = song.on_lane(member.track, Some(lanes.source));
            if comping.lane(lanes.source).is_some_and(|lane| lane.name == SOURCE) {
                outcome
                    .items
                    .extend(lay(song, member, &recorded, lanes.source, had, crossfade, &mut ids));
            } else {
                // Cut from a take's own lane, which stays as it was recorded.
                let source = LaneId(comping.lanes().iter().map(|lane| lane.id.0).max().unwrap_or(0) + 1);
                let copies: Vec<Item> = had
                    .into_iter()
                    .map(|item| Item {
                        id: ids.take(),
                        lane: Some(source),
                        ..item
                    })
                    .collect();
                outcome.comping.push((
                    member.track,
                    CompingAction::AddLane {
                        lane: Lane::new(source, SOURCE),
                        at: None,
                    },
                ));
                outcome
                    .items
                    .extend(copies.iter().cloned().map(|item| ItemAction::AddItem { item }));
                outcome
                    .items
                    .extend(lay(song, member, &recorded, source, copies, crossfade, &mut ids));
                outcome.editing.push(EditingAction::SetTrackLanes {
                    id: group.id,
                    track: member.track,
                    lanes: Some(EditLanes { source, ..lanes }),
                });
            }
        }
        outcome.comping.push((member.track, CompingAction::PlayLane { lane: lanes.edit }));
        spans.extend(foreign.iter().filter(|(_, lane)| lane.is_some()).map(|(span, _)| *span));
    }
    if outcome.comping.is_empty() {
        return Ok(None);
    }
    let spans = joined(spans);
    if spans.is_empty() {
        return Ok(Some(TakenIn { outcome, spans }));
    }
    outcome.editing.push(EditingAction::ForgetEvents {
        id: group.id,
        spans: spans.clone(),
    });
    let places: Vec<String> = spans.iter().map(|span| format!("{:.2} to {:.2} s", span.from, span.to)).collect();
    outcome
        .report
        .notes
        .push(format!("comped since it was cut, now part of the edit: {}", places.join(", ")));
    Ok(Some(TakenIn { outcome, spans }))
}

/// The stretches where `member` plays another lane than its edit, when it
/// plays a comp with some of the edit in it.
fn beside_the_edit<'s>(song: &'s Song, member: &GroupTrack) -> Option<(EditLanes, &'s Comping, Vec<Foreign>)> {
    let lanes = member.lanes?;
    let comping = song.lanes.get(&member.track)?;
    let Choice::Comp(comp) = comping.active()? else { return None };
    let areas = &comping.comp(comp)?.areas;
    if !areas.iter().any(|area| area.lane == lanes.edit) {
        return None;
    }
    let edit = song.on_lane(member.track, Some(lanes.edit));
    let till = edit.iter().map(Item::end).fold(0.0, f64::max);
    let mut foreign: Vec<Foreign> = Vec::new();
    let mut at = edit.first().map_or(0.0, |first| first.position);
    let long = |from: f64, to: f64| to - from > SHORTEST;
    for area in areas {
        if long(at, area.start) {
            foreign.push((Span { from: at, to: area.start }, None));
        }
        if area.lane != lanes.edit && long(area.start, area.end) {
            foreign.push((
                Span {
                    from: area.start,
                    to: area.end,
                },
                Some(area.lane),
            ));
        }
        at = at.max(area.end);
    }
    if long(at, till) {
        foreign.push((Span { from: at, to: till }, None));
    }
    (!foreign.is_empty()).then_some((lanes, comping, foreign))
}

/// What makes the lane `onto`, which holds `had`, play each of `foreign`
/// where it is.
fn lay(
    song: &Song,
    member: &GroupTrack,
    foreign: &[Foreign],
    onto: LaneId,
    had: Vec<Item>,
    crossfade: f64,
    ids: &mut Ids,
) -> Vec<ItemAction> {
    let mut actions = Vec::new();
    let mut holds = Items::from_items(had);
    for (span, lane) in foreign {
        let from = lane.map_or_else(Vec::new, |lane| {
            let items = song.on_lane(member.track, Some(lane));
            audio_item::comp::pieces(items.iter().filter(|item| item.kind == audio_item::KIND), None, |item: ItemId| {
                song.takes.get(&item)
            })
        });
        let mut now = holds.all().to_vec();
        now.sort_by(|a, b| a.position.total_cmp(&b.position));
        let laid = slicing_dsp::revert::restore(&now, &from, onto, (span.from, span.to), crossfade, &mut || ids.take());
        for action in &laid.actions {
            holds = holds.apply(action).unwrap_or(holds);
        }
        actions.extend(laid.actions);
    }
    actions
}

/// `spans` in order, those that touch or cross as one.
fn joined(mut spans: Vec<Span>) -> Vec<Span> {
    spans.sort_by(|a, b| a.from.total_cmp(&b.from));
    spans.dedup_by(|next, before| {
        let touches = next.from <= before.to + SHORTEST;
        if touches {
            before.to = before.to.max(next.to);
        }
        touches
    });
    spans
}
