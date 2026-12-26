//! Takes comped into a kit after it was cut: a swipe or a punch over its
//! Edit lane plays another recording there, which the lanes an edit works
//! between know nothing of. Before the kit is heard or quantized again, each
//! such stretch is laid onto both of them, and what was marked of the
//! recording that was there is forgotten.

use std::collections::BTreeMap;

use comping::{Choice, Comping, CompingAction, Lane, LaneId};
use editing::{
    ClassLabel, EditGroup, EditLanes, EditOutcome, EditingAction, Event, EventId, GroupTrack, RequestError, Song, Span, service::source_of,
};
use item::{Item, ItemAction, ItemId, Items};

use crate::{cut::Ids, judge};

/// The lane made to be cut from; any other name is a take's own lane.
const SOURCE: &str = "Source";
/// Shorter than this is a seam, not a stretch, s.
const SHORTEST: f64 = 0.010;

/// What lays the takes in, and what is to be heard again: each stretch of
/// the recording that is another one now, with the classes heard on its mics.
pub(crate) struct TakenIn {
    pub outcome: EditOutcome,
    pub heard: Vec<(Span, Vec<ClassLabel>)>,
    pub replaced: Vec<(Span, track::TrackId)>,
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
    let mut changed: BTreeMap<ClassLabel, Vec<Span>> = BTreeMap::new();
    let mut put_back: Vec<Span> = Vec::new();
    let mut replaced = Vec::new();
    let mut places: Vec<Span> = Vec::new();
    let strokes = Strokes::of(song, group);
    let crossfade = group.settings.xfade_ms / 1000.0;
    let members: Vec<_> = group
        .tracks
        .iter()
        .filter_map(|member| Some((member, beside_the_edit(song, member)?)))
        .collect();
    // Where the edit moved the kit further than a stretch is long, the
    // recording has no room for it: left as it is comped, and said.
    let fits = |(_, (_, _, foreign)): &(&GroupTrack, Beside<'_>)| foreign.iter().all(|(span, _)| strokes.recorded(*span).is_some());
    if !members.iter().all(fits) {
        return Ok(None);
    }
    for (member, (lanes, comping, foreign)) in members {
        for (_, lane) in &foreign {
            judge::forwards(member.track, &on(song, member, *lane))?;
        }
        let edit = song.on_lane(member.track, Some(lanes.edit));
        outcome
            .items
            .extend(lay(song, member, &foreign, lanes.edit, edit, crossfade, &mut ids));
        places.extend(foreign.iter().map(|(span, _)| *span));
        let had = song.on_lane(member.track, Some(lanes.source));
        // The recording as it was, put back: its strokes are the same.
        let (same, other): (Vec<Foreign>, Vec<Foreign>) = foreign
            .into_iter()
            .filter(|(_, lane)| lane.is_some())
            .partition(|(span, lane)| *lane == Some(lanes.source) || same_recording(&on(song, member, *lane), &had, *span));
        put_back.extend(same.iter().map(|(span, _)| *span));
        let recorded: Vec<Foreign> = other
            .into_iter()
            .filter_map(|(span, lane)| Some((strokes.recorded(span)?, lane)))
            .collect();
        replaced.extend(recorded.iter().map(|(span, _)| (*span, member.track)));
        for class in member
            .classes
            .iter()
            .filter(|c| group.preset.class(c).is_none_or(|spec| spec.detects))
        {
            let spans = recorded.iter().map(|(span, _)| *span);
            changed.entry(class.clone()).or_default().extend(spans);
        }
        if !recorded.is_empty() {
            let spans = || recorded.iter().map(|(span, _)| *span);
            let named = comping.lane(lanes.source).is_some_and(|lane| lane.name == SOURCE);
            if named && spans().all(|span| held_elsewhere(song, member, (lanes, comping), &had, span)) {
                outcome
                    .items
                    .extend(lay(song, member, &recorded, lanes.source, had, crossfade, &mut ids));
            } else {
                // The one place this recording is: that lane stays as it is,
                // and the kit is cut from another.
                let source = LaneId(comping.lanes().iter().map(|lane| lane.id.0).max().unwrap_or(0) + 1);
                let copies: Vec<Item> = had
                    .into_iter()
                    .map(|item| Item {
                        id: ids.take(),
                        lane: Some(source),
                        ..item
                    })
                    .collect();
                if named {
                    let taken = |name: &String| comping.lanes().iter().any(|lane| lane.name == *name);
                    let name = std::iter::once("Recorded".to_owned())
                        .chain((2_u32..).map(|n| format!("Recorded {n}")))
                        .find(|name| !taken(name))
                        .unwrap_or_default();
                    outcome
                        .comping
                        .push((member.track, CompingAction::RenameLane { id: lanes.source, name }));
                }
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
    }
    if outcome.comping.is_empty() {
        return Ok(None);
    }
    let heard = heard_again(changed);
    outcome
        .editing
        .extend(heard.iter().map(|(span, classes)| EditingAction::ForgetEvents {
            id: group.id,
            spans: vec![*span],
            classes: classes.clone(),
        }));
    // What a hand placed there plays as recorded again.
    let placed: BTreeMap<EventId, Option<f64>> = strokes
        .played
        .iter()
        .filter(|(event, plays)| event.placed.is_some() && put_back.iter().any(|span| span.contains(*plays)))
        .filter(|(event, _)| {
            let gone = |(span, classes): &(Span, Vec<ClassLabel>)| span.contains(event.at) && classes.contains(&event.class);
            !heard.iter().any(gone)
        })
        .map(|(event, _)| (event.id.clone(), None))
        .collect();
    if !placed.is_empty() {
        outcome.editing.push(EditingAction::SetPlaced { id: group.id, placed });
    }
    let places: Vec<String> = joined(places)
        .iter()
        .map(|span| format!("{:.2} to {:.2} s", span.from, span.to))
        .collect();
    outcome
        .report
        .notes
        .push(format!("comped since it was cut, now part of the edit: {}", places.join(", ")));
    Ok(Some(TakenIn { outcome, heard, replaced }))
}

/// The kit's strokes, each with where the edit plays it.
struct Strokes<'g> {
    played: Vec<(&'g Event, f64)>,
    lead: f64,
}

impl<'g> Strokes<'g> {
    fn of(song: &Song, group: &'g EditGroup) -> Strokes<'g> {
        let playing = song.playing(group);
        Strokes {
            played: group
                .events
                .iter()
                .filter_map(|event| Some((event, playing.plays(event)?)))
                .collect(),
            lead: group.settings.lead_ms / 1000.0,
        }
    }

    /// The stretch of the recording to replace for `span` of the timeline:
    /// all of the strokes the edit plays inside it, and none it plays
    /// outside, which were recorded a little apart from where they play.
    /// None when that leaves nothing.
    fn recorded(&self, span: Span) -> Option<Span> {
        /// From an attack to where its sound can be cut, s.
        const ATTACK: f64 = 0.025;
        let at = |inside: &dyn Fn(f64) -> bool| -> Vec<f64> {
            let there = self.played.iter().filter(|(_, plays)| inside(*plays));
            there.map(|(event, _)| event.at).collect()
        };
        let first = |of: Vec<f64>| of.into_iter().fold(f64::INFINITY, f64::min) - self.lead;
        let last = |of: Vec<f64>| of.into_iter().fold(f64::NEG_INFINITY, f64::max) + ATTACK;
        let within = |plays: f64| (span.from..span.to).contains(&plays);
        let from = span.from.min(first(at(&within))).max(last(at(&|plays| plays < span.from)));
        let to = span.to.max(last(at(&within))).min(first(at(&|plays| plays >= span.to)));
        (to - from > SHORTEST).then_some(Span { from, to })
    }
}

/// Each stretch of a class, with every class it is of.
fn heard_again(changed: BTreeMap<ClassLabel, Vec<Span>>) -> Vec<(Span, Vec<ClassLabel>)> {
    let mut heard: Vec<(Span, Vec<ClassLabel>)> = Vec::new();
    for (class, spans) in changed {
        for span in joined(spans) {
            let same = |(other, _): &&mut (Span, Vec<ClassLabel>)| {
                (other.from - span.from).abs() < SHORTEST && (other.to - span.to).abs() < SHORTEST
            };
            if let Some((_, classes)) = heard.iter_mut().find(same) {
                classes.push(class.clone());
            } else {
                heard.push((span, vec![class.clone()]));
            }
        }
    }
    heard
}

/// Whether all `source` holds over `span` is on another of the mic's lanes
/// too, where a take lies as it was recorded: it can be laid over.
fn held_elsewhere(song: &Song, member: &GroupTrack, (lanes, comping): (EditLanes, &Comping), source: &[Item], span: Span) -> bool {
    let others: Vec<Vec<Item>> = comping
        .lanes()
        .iter()
        .filter(|lane| lane.id != lanes.source && lane.id != lanes.edit)
        .map(|lane| on(song, member, Some(lane.id)))
        .collect();
    let parts = source.iter().map(|item| Span {
        from: item.position.max(span.from),
        to: item.end().min(span.to),
    });
    parts
        .filter(|part| part.to - part.from > SHORTEST)
        .all(|part| others.iter().any(|lane| same_recording(lane, source, part)))
}

/// Whether `take` plays over `span` what `source` does.
fn same_recording(take: &[Item], source: &[Item], span: Span) -> bool {
    let mut edges: Vec<f64> = take
        .iter()
        .chain(source)
        .flat_map(|item| [item.position, item.end()])
        .filter(|at| (span.from..span.to).contains(at))
        .chain([span.from, span.to])
        .collect();
    edges.sort_by(f64::total_cmp);
    let at = |items: &[Item], at: f64| {
        let item = items.iter().find(|item| item.position <= at && at < item.end())?;
        Some((source_of(item).map(str::to_owned), item.content_time(at)))
    };
    let long = edges.windows(2).filter(|edges| edges[1] - edges[0] > SHORTEST);
    long.map(|edges| f64::midpoint(edges[0], edges[1]))
        .all(|middle| match (at(take, middle), at(source, middle)) {
            (Some((a, from)), Some((b, to))) => a == b && (from - to).abs() < 1e-3,
            (None, None) => true,
            _ => false,
        })
}

/// What `member` plays on `lane`, each item as the take heard in it.
fn on(song: &Song, member: &GroupTrack, lane: Option<LaneId>) -> Vec<Item> {
    let items = lane.map_or_else(Vec::new, |lane| song.on_lane(member.track, Some(lane)));
    let audio = items.iter().filter(|item| item.kind == audio_item::KIND);
    audio_item::comp::pieces(audio, None, |item: ItemId| song.takes.get(&item))
}

/// The lanes of a mic, its comping, and what it plays beside its edit.
type Beside<'s> = (EditLanes, &'s Comping, Vec<Foreign>);

/// The stretches where `member` plays another lane than its edit, when it
/// plays a comp with some of the edit in it.
fn beside_the_edit<'s>(song: &'s Song, member: &GroupTrack) -> Option<Beside<'s>> {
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
        let from = on(song, member, *lane);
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
