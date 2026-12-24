//! What each edit comes to, from the project alone.

use alloc::{collections::BTreeMap, format, string::String, vec, vec::Vec};

use comping::Choice;
use item::{Fade, FadeEnd, FadeShape, Item, ItemAction, ItemId, KindValue};
use project::{ProjectState, lanes::Owner};
use track::TrackId;

use crate::carried;
use crate::edited::{Groups, SHORTEST, gain_of, room_before};
use crate::{ArrangeError, ArrangeRequest, Edited, FOUND, FOUND_GAIN, On, Outcome, from_db, reached};

type Done = Result<(), ArrangeError>;

/// What `request` comes to against `project`, as item actions to make as
/// one step: nothing is changed here.
///
/// # Errors
/// Nothing there to edit, a value out of range, what the item contract
/// refuses; [`ArrangeError::Listens`] for an edit that hears first.
pub fn plan(project: &ProjectState, request: &ArrangeRequest) -> Result<Outcome, ArrangeError> {
    use ArrangeRequest as R;
    let mut edited = Edited::new(project);
    let to = &mut edited;
    match request {
        R::SplitItems { on, at } => split(project, to, on, at)?,
        R::TrimItems { on, start, end } => trim(project, to, on, *start, *end)?,
        R::NudgeItems { on, by } => nudge(project, to, on, *by)?,
        R::SlipItems { on, by } => slip(project, to, on, *by)?,
        R::DuplicateItems { on, times } => duplicate(project, to, on, *times)?,
        R::CopyItems { on, to: at, track } => put(project, to, &pieces(project, on)?, *at, *track)?,
        R::PasteItems { items, to: at, track } => put(project, to, items, *at, *track)?,
        R::RemoveItems { on, close } => remove(project, to, on, *close)?,
        R::InsertTime { at, seconds, tracks } => insert_time(project, to, *at, *seconds, tracks)?,
        R::CrossfadeItems { on, seconds, shape } => crossfade(project, to, on, *seconds, *shape)?,
        R::FadeItems {
            on,
            fade_in,
            fade_out,
            shape,
            curve,
        } => fade(project, to, on, (*fade_in, *fade_out), *shape, *curve)?,
        R::JoinPieces { on, across } => {
            let items = reached(project, on)?;
            if join(to, items.iter().map(|item| item.id), *across)? == 0 {
                return Err(nothing("no two of these are pieces of one recording that still line up"));
            }
        }
        R::CloseGaps { on, gap } => close_gaps(project, to, on, *gap)?,
        R::ChangeGain { on, by_db } => {
            let ratio = from_db(finite("a gain", *by_db)?);
            gain(project, on, |id| to.turn(id, ratio))?;
        }
        R::SetGain { on, db } => {
            let set = finite("a gain", from_db(*db))?;
            gain(project, on, |id| to.gain(id, set, None))?;
        }
        R::ReverseItems { on } => reverse(project, to, on)?,
        R::RestoreItems { on, across } => restore(project, to, on, *across)?,
        R::NormalizeItems { .. } | R::SplitAtAttacks { .. } | R::StripSilence { .. } | R::CleanUp { .. } | R::Tighten { .. } => {
            return Err(ArrangeError::Listens);
        }
    }
    Ok(edited.outcome())
}

fn nothing(why: &str) -> ArrangeError {
    ArrangeError::NothingToDo { why: String::from(why) }
}

fn finite(what: &str, value: f64) -> Result<f64, ArrangeError> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(ArrangeError::OutOfRange {
            what: String::from(what),
            value,
        })
    }
}

fn positive(what: &str, value: f64) -> Result<f64, ArrangeError> {
    if value > 0.0 {
        finite(what, value)
    } else {
        Err(ArrangeError::OutOfRange {
            what: String::from(what),
            value,
        })
    }
}

fn split(project: &ProjectState, to: &mut Edited, on: &On, at: &[f64]) -> Done {
    let mut at: Vec<f64> = at.iter().copied().filter(|at| at.is_finite()).collect();
    at.sort_by(f64::total_cmp);
    if cut(to, &reached(project, on)?, &at)? == 0 {
        return Err(nothing("none of these times is inside an item"));
    }
    Ok(())
}

/// Each of `items` cut at every one of `at` (in order) inside it. The
/// pieces after a cut of grouped items are a group of their own.
///
/// # Errors
/// What the item contract refuses.
pub fn cut(to: &mut Edited, items: &[Item], at: &[f64]) -> Result<u32, ArrangeError> {
    let mut groups = Groups::new();
    let mut cuts = 0;
    for item in items {
        let mut piece = item.id;
        for (n, at) in at.iter().enumerate() {
            let Some(later) = to.split(piece, *at)? else { continue };
            cuts += 1;
            to.regroup(later, item.group, n, &mut groups)?;
            piece = later;
        }
    }
    Ok(cuts)
}

fn trim(project: &ProjectState, to: &mut Edited, on: &On, start: Option<f64>, end: Option<f64>) -> Done {
    let mut trimmed = 0;
    for item in reached(project, on)? {
        // Never before its recording starts.
        let from = start.map_or(item.position, |start| start.max(item.position - room_before(&item)).max(0.0));
        let until = end.unwrap_or(item.end());
        if until - from < SHORTEST {
            to.leave(item.id, "nothing of it would be left");
        } else if (from, until) != (item.position, item.end()) {
            to.trim(item.id, from, until)?;
            trimmed += 1;
        }
    }
    if trimmed == 0 {
        Err(nothing("no item there can be trimmed to that"))
    } else {
        Ok(())
    }
}

fn nudge(project: &ProjectState, to: &mut Edited, on: &On, by: f64) -> Done {
    let items = reached(project, on)?;
    let first = items.first().map_or(0.0, |item| item.position);
    let by = finite("a nudge", by)?.max(-first);
    if by == 0.0 {
        return Err(nothing("they start at the song's start already"));
    }
    for item in items {
        to.make(ItemAction::MoveItem {
            id: item.id,
            track: item.track,
            position: (item.position + by).max(0.0),
        })?;
    }
    Ok(())
}

fn slip(project: &ProjectState, to: &mut Edited, on: &On, by: f64) -> Done {
    let items = reached(project, on)?;
    // All by the same, so what's phase-locked stays so.
    let room = items.iter().map(room_before).fold(f64::INFINITY, f64::min);
    let by = finite("a slip", by)?.max(-room);
    if by == 0.0 {
        return Err(nothing("the recording starts there: there's nothing earlier"));
    }
    for item in items {
        to.make(ItemAction::SlipItem { id: item.id, by })?;
    }
    Ok(())
}

/// What `on` holds, as items of its own: cut to its stretch of time.
///
/// # Errors
/// As [`reached`].
pub fn pieces(project: &ProjectState, on: &On) -> Result<Vec<Item>, ArrangeError> {
    let (from, to) = on.span();
    let mut cropped = Edited::new(project);
    let items = reached(project, on)?;
    let mut pieces = Vec::new();
    for item in &items {
        pieces.extend(cropped.crop(item.id, item.position.max(from), item.end().min(to))?);
    }
    Ok(pieces)
}

/// `items`, held since they were in `from`, put at `at` with the envelopes,
/// effects and choice of take they had there: cut, the project has them no
/// more.
///
/// # Errors
/// Nothing held, a value out of range, what the item contract refuses.
pub fn paste(
    project: &ProjectState,
    from: &ProjectState,
    items: &[Item],
    at: f64,
    track: Option<TrackId>,
) -> Result<Outcome, ArrangeError> {
    let mut edited = Edited::new(project);
    edited.copying_from(from);
    put(project, &mut edited, items, at, track)?;
    Ok(edited.outcome())
}

fn put(project: &ProjectState, to: &mut Edited, items: &[Item], at: f64, track: Option<TrackId>) -> Done {
    let Some(first) = items.iter().map(|item| item.position).reduce(f64::min) else {
        return Err(ArrangeError::NothingThere);
    };
    let by = finite("a place", at)?.max(0.0) - first;
    let order: Vec<TrackId> = project.tracks.all().iter().map(|track| track.id).collect();
    let row = |id: TrackId| order.iter().position(|other| *other == id);
    let down = match track {
        None => 0,
        Some(track) => {
            let onto = row(track).ok_or(ArrangeError::NoSuchTrack { id: track })? as i64;
            onto - items.iter().filter_map(|item| row(item.track)).min().map_or(onto, |top| top as i64)
        }
    };
    let mut groups: BTreeMap<u32, u32> = BTreeMap::new();
    for item in items {
        let landed = row(item.track)
            .and_then(|row| usize::try_from(row as i64 + down).ok())
            .and_then(|row| order.get(row))
            .copied();
        let Some(track) = landed.or(track) else {
            to.leave(item.id, "its track is gone");
            continue;
        };
        let lane = if track == item.track && has_lane(project, item) {
            item.lane
        } else {
            playing_lane(project, track)
        };
        let group = item.group.map(|group| *groups.entry(group).or_insert_with(|| to.fresh_group()));
        let id = to.fresh();
        if let Some(starts) = starts_in(to.source(), item) {
            to.copied(id, item.id, starts);
        }
        let item = Item {
            id,
            track,
            lane,
            group,
            position: item.position + by,
            beats: None,
            locked: false,
            ..item.clone()
        };
        to.make(ItemAction::AddItem { item })?;
        to.report.made.push(id);
    }
    Ok(())
}

/// How far into the item it was copied from `held` starts, in seconds; none
/// when that item is gone (cut), or its id is another recording's now.
fn starts_in(project: &ProjectState, held: &Item) -> Option<f64> {
    let whole = project.items.get(held.id)?;
    if whole.kind != held.kind || whole.data.get("source") != held.data.get("source") {
        return None;
    }
    let cut = (held.offset - whole.offset) / whole.rate;
    // Backwards, what an item starts into its content is cut off its end.
    Some(if whole.reversed { whole.length - held.length - cut } else { cut })
}

fn has_lane(project: &ProjectState, item: &Item) -> bool {
    item.lane.is_none_or(|lane| {
        project
            .compings
            .get(Owner::Track(item.track))
            .is_some_and(|comping| comping.lane(lane).is_some())
    })
}

/// The lane that plays on a track, for what's put there: none without lanes.
fn playing_lane(project: &ProjectState, track: TrackId) -> Option<comping::LaneId> {
    let comping = project.compings.get(Owner::Track(track))?;
    match comping.active() {
        Some(Choice::Lane(lane)) => Some(lane),
        _ => comping.lanes().first().map(|lane| lane.id),
    }
}

fn duplicate(project: &ProjectState, to: &mut Edited, on: &On, times: u32) -> Done {
    let items = pieces(project, on)?;
    if !(1..=1_000).contains(&times) {
        return Err(ArrangeError::OutOfRange {
            what: String::from("how many times"),
            value: f64::from(times),
        });
    }
    let start = items.iter().map(|item| item.position).fold(f64::INFINITY, f64::min);
    let end = items.iter().map(Item::end).fold(0.0, f64::max);
    // A stretch of time copied is as long as the stretch, quiet ends and all.
    let (start, end) = (on.from.unwrap_or(start), on.to.unwrap_or(end));
    let first = items.iter().map(|item| item.position).fold(f64::INFINITY, f64::min) - start;
    for n in 1..=times {
        paste(project, to, &items, start + first + (end - start) * f64::from(n), None)?;
    }
    Ok(())
}

/// Refused where a comp plays: its areas wouldn't move with the items.
fn no_comps(project: &ProjectState, tracks: &[TrackId]) -> Done {
    let comped = tracks.iter().find(|track| {
        project
            .compings
            .get(Owner::Track(**track))
            .is_some_and(|comping| comping.active_comp().is_some())
    });
    match comped.and_then(|track| project.tracks.get(*track)) {
        Some(track) => Err(ArrangeError::NothingToDo {
            why: format!("a comp plays on {}: flatten it before moving time", track.name),
        }),
        None => Ok(()),
    }
}

fn remove(project: &ProjectState, to: &mut Edited, on: &On, close: bool) -> Done {
    let mut items = reached(project, on)?;
    let span = on.span();
    if span.1 - span.0 <= SHORTEST {
        return Err(nothing("that's no stretch of time to take out"));
    }
    if !close {
        return if take_out(to, &items, span)?.is_empty() {
            Err(nothing("none of these is in that stretch"))
        } else {
            Ok(())
        };
    }
    let mut tracks: Vec<TrackId> = items.iter().map(|item| item.track).chain(on.tracks.iter().copied()).collect();
    tracks.sort_unstable();
    tracks.dedup();
    no_comps(project, &tracks)?;
    if on.from.is_some() && on.to.is_some() {
        // Time goes from every lane, or a take that doesn't play would be late.
        items = on_tracks(project, &tracks, span);
        take_out(to, &items, span)?;
        let taken = tracks.iter().map(|track| (*track, vec![span])).collect();
        return close_up(project, to, &taken, None);
    }
    let gone = take_out(to, &items, span)?;
    let mut taken: BTreeMap<TrackId, Vec<(f64, f64)>> = BTreeMap::new();
    for item in &gone {
        taken.entry(item.track).or_default().push((item.position, item.end()));
    }
    let taken = taken.into_iter().map(|(track, spans)| (track, merged(spans))).collect();
    let rows: Vec<Row> = items.iter().map(|item| (item.track, item.lane)).collect();
    close_up(project, to, &taken, Some(&rows))
}

/// A track's lane, or what's on none of its lanes.
type Row = (TrackId, Option<comping::LaneId>);

/// Everything on `tracks` over a stretch of time, the locked left out.
fn on_tracks(project: &ProjectState, tracks: &[TrackId], (from, until): (f64, f64)) -> Vec<Item> {
    let there = |item: &&Item| tracks.contains(&item.track) && !item.locked && item.position < until && item.end() > from;
    project.items.all().iter().filter(there).cloned().collect()
}

/// Take what's between `from` and `until` out of `items`, those across an
/// end cut there: what went. An item that only reaches in by a rounding is
/// beside the stretch, not in it, and stays.
fn take_out(to: &mut Edited, items: &[Item], (from, until): (f64, f64)) -> Result<Vec<Item>, ArrangeError> {
    let mut gone: Vec<Item> = Vec::new();
    let mut groups = Groups::new();
    for item in items {
        let mut inside = item.id;
        if from > item.position + SHORTEST {
            let Some(later) = to.split(inside, from)? else { continue };
            inside = later;
        } else if until <= item.position + SHORTEST && item.end() > until {
            continue;
        }
        if let Some(later) = to.split(inside, until)? {
            to.regroup(later, item.group, 0, &mut groups)?;
        }
        gone.extend(to.item(inside));
    }
    for item in &gone {
        to.make(ItemAction::RemoveItem { id: item.id })?;
        to.report.made.retain(|made| *made != item.id);
    }
    Ok(gone)
}

/// Move up what's later than the stretches `taken` out of each track (on
/// `rows`, or on every lane), with the tracks' automation.
fn close_up(project: &ProjectState, to: &mut Edited, taken: &BTreeMap<TrackId, Vec<(f64, f64)>>, rows: Option<&[Row]>) -> Done {
    let mut spans = taken.values();
    let first = spans.next();
    // Taken out of all of them alike, it may be the whole song's time.
    if let Some(alike) = first.filter(|first| spans.all(|other| other == *first)) {
        let tracks: Vec<TrackId> = taken.keys().copied().collect();
        to.carried = carried::closed(project, &tracks, alike);
    } else {
        to.carried = taken
            .iter()
            .flat_map(|(track, spans)| carried::closed(project, &[*track], spans))
            .collect();
    }
    let later: Vec<Item> = to
        .items
        .all()
        .iter()
        .filter(|item| !item.locked && rows.is_none_or(|rows| rows.contains(&(item.track, item.lane))))
        .cloned()
        .collect();
    for item in later {
        let Some(spans) = taken.get(&item.track) else { continue };
        let by: f64 = spans.iter().map(|(start, end)| (item.position.min(*end) - start).max(0.0)).sum();
        if by > 0.0 {
            to.make(ItemAction::MoveItem {
                id: item.id,
                track: item.track,
                position: item.position - by,
            })?;
        }
    }
    Ok(())
}

/// Stretches of time, those that touch made one.
pub(crate) fn merged(mut spans: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<(f64, f64)> = Vec::new();
    for (start, end) in spans {
        match out.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => out.push((start, end)),
        }
    }
    out
}

fn insert_time(project: &ProjectState, to: &mut Edited, at: f64, seconds: f64, tracks: &[TrackId]) -> Done {
    let (at, seconds) = (finite("a place", at)?, positive("the room to make", seconds)?);
    let tracks: Vec<TrackId> = if tracks.is_empty() {
        project.tracks.all().iter().map(|track| track.id).collect()
    } else {
        tracks.to_vec()
    };
    no_comps(project, &tracks)?;
    let across: Vec<Item> = project
        .items
        .all()
        .iter()
        .filter(|item| tracks.contains(&item.track) && item.end() > at && !item.locked)
        .cloned()
        .collect();
    if across.is_empty() {
        return Err(nothing("nothing there or later to move on"));
    }
    cut(to, &across, &[at])?;
    let later: Vec<Item> = to
        .items
        .all()
        .iter()
        .filter(|item| tracks.contains(&item.track) && item.position >= at - SHORTEST && !item.locked)
        .cloned()
        .collect();
    for item in later {
        to.make(ItemAction::MoveItem {
            id: item.id,
            track: item.track,
            position: item.position + seconds,
        })?;
    }
    to.carried = carried::opened(project, &tracks, at, seconds);
    Ok(())
}

fn crossfade(project: &ProjectState, to: &mut Edited, on: &On, seconds: f64, shape: FadeShape) -> Done {
    let seconds = positive("a crossfade", seconds)?;
    let items = reached(project, on)?;
    let mut made = 0;
    for row in to.rows(items.iter().map(|item| item.id)) {
        let mut row = row.into_iter();
        let Some(mut a) = row.next() else { continue };
        for b in row {
            // Laid over the middle of the other: a crossfade would drop the other's end.
            if b.end() < a.end() - SHORTEST {
                to.leave(b.id, "it lies inside another, which goes on after it");
                continue;
            }
            if b.position - a.end() <= seconds {
                // About the middle of what's there: the cut, the gap or the overlap.
                to.crossfade(a.id, b.id, (a.end().min(b.end()) + b.position) / 2.0, seconds, shape)?;
                made += 1;
            }
            a = b;
        }
    }
    if made == 0 { Err(nothing("no two of these meet")) } else { Ok(()) }
}

fn fade(
    project: &ProjectState,
    to: &mut Edited,
    on: &On,
    (fade_in, fade_out): (Option<f64>, Option<f64>),
    shape: Option<FadeShape>,
    curve: Option<f64>,
) -> Done {
    if let Some(value) = curve.filter(|curve| !(-1.0..=1.0).contains(curve)) {
        return Err(ArrangeError::OutOfRange {
            what: String::from("a fade's curve"),
            value,
        });
    }
    for item in reached(project, on)? {
        for (end, was, seconds) in [(FadeEnd::In, item.fade_in, fade_in), (FadeEnd::Out, item.fade_out, fade_out)] {
            // A shape alone is for the fades there are.
            if seconds.is_none() && was.seconds == 0.0 {
                continue;
            }
            let fade = Fade {
                seconds: finite("a fade", seconds.unwrap_or(was.seconds))?.max(0.0),
                shape: shape.unwrap_or(was.shape),
                curve: curve.unwrap_or(was.curve),
            };
            to.fade(item.id, end, fade)?;
        }
    }
    Ok(())
}

/// How far apart two pieces' places in the recording may be and still line up.
const LINES_UP: f64 = 0.000_5;

/// Whether `b` goes on where `a` stopped, or would across the gap between:
/// the same recording played the same way, at the same place in it.
fn goes_on(a: &Item, b: &Item) -> bool {
    let plain = |item: &Item| {
        let mut data = item.data.clone();
        for field in ["gain", FOUND, FOUND_GAIN] {
            data.remove(field);
        }
        data
    };
    a.kind == b.kind
        && a.rate == b.rate
        && a.reversed == b.reversed
        && !a.reversed
        && !a.loop_source
        && a.pitch == b.pitch
        && a.preserve_pitch == b.preserve_pitch
        && a.muted == b.muted
        && a.takes.is_empty()
        && b.takes.is_empty()
        && a.stretch_markers.is_empty()
        && b.stretch_markers.is_empty()
        && (a.content_time(b.position) - b.offset).abs() < LINES_UP
        && plain(a) == plain(b)
}

/// Neighbours among `ids` that go on from each other made one, over gaps
/// up to `across`: how many went.
fn join(to: &mut Edited, ids: impl Iterator<Item = ItemId>, across: f64) -> Result<u32, ArrangeError> {
    let mut joined = 0;
    for row in to.rows(ids) {
        let mut kept: Option<Item> = None;
        for item in row {
            let Some(a) = kept
                .take()
                .filter(|a| item.position - a.end() <= across && goes_on(a, &item) && gain_of(a) == gain_of(&item))
            else {
                kept = Some(item);
                continue;
            };
            let end = a.end().max(item.end());
            to.make(ItemAction::RemoveItem { id: item.id })?;
            to.report.made.retain(|made| *made != item.id);
            to.fade(a.id, FadeEnd::Out, Fade::NONE)?;
            to.trim(a.id, a.position, end)?;
            to.fade(a.id, FadeEnd::Out, item.fade_out)?;
            joined += 1;
            kept = to.item(a.id);
        }
    }
    Ok(joined)
}

fn close_gaps(project: &ProjectState, to: &mut Edited, on: &On, gap: f64) -> Done {
    let gap = finite("a gap", gap)?.max(0.0);
    let items = reached(project, on)?;
    let tracks: Vec<TrackId> = items.iter().map(|item| item.track).collect();
    no_comps(project, &tracks)?;
    for row in to.rows(items.iter().map(|item| item.id)) {
        // Where what's before ended, and where it ends now.
        let mut ends: Option<(f64, f64)> = None;
        for item in row {
            let position = match ends {
                None => item.position,
                Some((was, now)) if item.position > was + gap => now + gap,
                // It touches what's before: they move as one, their crossfade kept.
                Some((was, now)) => item.position - (was - now),
            };
            if position != item.position {
                to.make(ItemAction::MoveItem {
                    id: item.id,
                    track: item.track,
                    position,
                })?;
            }
            let (was, now) = ends.unwrap_or_default();
            ends = Some((was.max(item.end()), now.max(position + item.length)));
        }
    }
    if to.actions.is_empty() {
        Err(nothing("there are no gaps between them"))
    } else {
        Ok(())
    }
}

fn is_audio(item: &Item) -> bool {
    matches!(item.data.get("source"), Some(KindValue::Text(_)))
}

/// `change` made to each recording among the items.
fn gain(project: &ProjectState, on: &On, mut change: impl FnMut(ItemId) -> Result<(), item::ItemError>) -> Done {
    let items = reached(project, on)?;
    let recordings: Vec<ItemId> = items.iter().filter(|item| is_audio(item)).map(|item| item.id).collect();
    if recordings.is_empty() {
        return Err(nothing("none of these is a recording"));
    }
    for id in recordings {
        change(id)?;
    }
    Ok(())
}

fn reverse(project: &ProjectState, to: &mut Edited, on: &On) -> Done {
    for item in reached(project, on)? {
        to.make(ItemAction::SetReverse {
            id: item.id,
            reversed: !item.reversed,
        })?;
        // Turned round, its start is its end: the fades change places.
        to.make(ItemAction::SetFades {
            id: item.id,
            fade_in: item.fade_out.seconds,
            fade_out: item.fade_in.seconds,
        })?;
        to.fade(item.id, FadeEnd::In, item.fade_out)?;
        to.fade(item.id, FadeEnd::Out, item.fade_in)?;
    }
    Ok(())
}

/// Every found sound among them back at the gain it had, then the pieces
/// that still line up joined, the cuts between them undone.
fn restore(project: &ProjectState, to: &mut Edited, on: &On, across: f64) -> Done {
    let items = reached(project, on)?;
    for item in &items {
        if let Some(KindValue::Number(was)) = item.data.get(FOUND_GAIN) {
            let mut data = item.data.clone();
            data.insert(String::from("gain"), KindValue::Number(*was));
            data.remove(FOUND);
            data.remove(FOUND_GAIN);
            to.make(ItemAction::SetItemData { id: item.id, data })?;
        }
    }
    join(to, items.iter().map(|item| item.id), across)?;
    if to.actions.is_empty() {
        Err(nothing("nothing here was cut or turned down"))
    } else {
        Ok(())
    }
}
