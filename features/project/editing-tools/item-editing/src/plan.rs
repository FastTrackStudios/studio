//! What each edit comes to, from the project alone.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
    string::String,
    vec,
    vec::Vec,
};

use comping::{Choice, LaneId};
use editing::EditGroup;
use item::{Fade, FadeEnd, FadeShape, Item, ItemAction, ItemId, KindValue};
use project::{InBeats, ProjectState, lanes::Owner};
use track::TrackId;

use crate::edited::{SHORTEST, gain_of};
use crate::{ArrangeError, ArrangeRequest, Edited, FOUND, FOUND_GAIN, On, Outcome, Piece, from_db, reached};
use crate::{Landed, carried, comped, go_along, kits, rides::Rides};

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
        R::CopyItems { on, to: at, track } => paste(project, to, &pieces(project, on)?, *at, *track)?,
        R::PasteItems { items, to: at, track } => paste(project, to, items, *at, *track)?,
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
            if join(project, to, items.iter().map(|item| item.id), *across)? == 0 {
                return Err(nothing("no two of these are pieces of one recording that still line up"));
            }
        }
        R::CloseGaps { on, gap } => close_gaps(project, to, on, *gap)?,
        R::ChangeGain { on, by_db } => gain(project, to, on, |was| was * from_db(finite("gain", *by_db).unwrap_or(0.0)))?,
        R::SetGain { on, db } => gain(project, to, on, |_| from_db(*db))?,
        R::ReverseItems { on } => reverse(project, to, on)?,
        R::RestoreItems { on, across } => restore(project, to, on, *across)?,
        R::NormalizeItems { .. } | R::SplitAtAttacks { .. } | R::StripSilence { .. } | R::CleanUp { .. } | R::Tighten { .. } => {
            return Err(ArrangeError::Listens);
        }
    }
    let along = go_along(project, &edited.landed);
    edited.carried.extend(along);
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
    cut_each(to, items, |_| at.to_vec())
}

/// [`cut`], each item at places of its own, as many for every one.
fn cut_each(to: &mut Edited, items: &[Item], at: impl Fn(&Item) -> Vec<f64>) -> Result<u32, ArrangeError> {
    let mut groups: BTreeMap<(u32, usize), u32> = BTreeMap::new();
    let mut cuts = 0;
    for item in items {
        let mut piece = item.id;
        for (n, at) in at(item).into_iter().enumerate() {
            let Some(later) = to.split(piece, at)? else { continue };
            cuts += 1;
            if let Some(group) = item.group {
                let group = *groups.entry((group, n)).or_insert_with(|| to.fresh_group());
                to.make(ItemAction::SetItemGroup {
                    id: later,
                    group: Some(group),
                })?;
            }
            piece = later;
        }
    }
    Ok(cuts)
}

fn trim(project: &ProjectState, to: &mut Edited, on: &On, start: Option<f64>, end: Option<f64>) -> Done {
    let mut trimmed = 0;
    for item in reached(project, on)? {
        // Never before its recording starts.
        let (before, after) = project.in_beats().room(&item);
        let from = start.map_or(item.position, |start| start.max(item.position - before).max(0.0));
        let until = end.map_or(item.end(), |end| end.min(item.end() + after));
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
        to.shift(&item, (item.position + by).max(0.0))?;
    }
    Ok(())
}

fn slip(project: &ProjectState, to: &mut Edited, on: &On, by: f64) -> Done {
    let items = reached(project, on)?;
    // All by the same, so what's phase-locked stays so.
    let room = items
        .iter()
        .map(|item| item.room().0.min(item.room().1))
        .fold(f64::INFINITY, f64::min);
    let by = finite("a slip", by)?.max(-room);
    if by == 0.0 {
        return Err(nothing("the recording starts there: there's nothing earlier"));
    }
    for item in items {
        to.make(ItemAction::SlipItem { id: item.id, by })?;
    }
    Ok(())
}

/// What `on` holds, as items of its own: cut to its stretch of time, each
/// with what it has outside itself there.
///
/// # Errors
/// As [`reached`].
pub fn pieces(project: &ProjectState, on: &On) -> Result<Vec<Piece>, ArrangeError> {
    let (from, to) = on.span();
    let mut cropped = Edited::new(project);
    let items = reached(project, on)?;
    for item in &items {
        let (start, end) = (item.position.max(from), item.end().min(to));
        if (start, end) != (item.position, item.end()) {
            cropped.trim(item.id, start, end)?;
        }
    }
    let piece = |item: Item| Piece {
        own: project.own_of(&item),
        item,
    };
    Ok(items.iter().filter_map(|item| cropped.item(item.id)).map(piece).collect())
}

fn paste(project: &ProjectState, to: &mut Edited, pieces: &[Piece], at: f64, track: Option<TrackId>) -> Done {
    let items = || pieces.iter().map(|piece| &piece.item);
    let Some(first) = items().map(|item| item.position).reduce(f64::min) else {
        return Err(ArrangeError::NothingThere);
    };
    let by = finite("a place", at)?.max(0.0) - first;
    let order: Vec<TrackId> = project.tracks.all().iter().map(|track| track.id).collect();
    let row = |id: TrackId| order.iter().position(|other| *other == id);
    let down = match track {
        None => 0,
        Some(track) => {
            let onto = row(track).ok_or(ArrangeError::NoSuchTrack { id: track })? as i64;
            onto - items().filter_map(|item| row(item.track)).min().map_or(onto, |top| top as i64)
        }
    };
    let mut groups: BTreeMap<u32, u32> = BTreeMap::new();
    for Piece { item, own } in pieces {
        let landed = row(item.track)
            .and_then(|row| usize::try_from(row as i64 + down).ok())
            .and_then(|row| order.get(row))
            .copied();
        let Some(track) = landed.or(track) else {
            to.leave(item.id, "its track is gone");
            continue;
        };
        let lane = landing_lane(project, item, track, item.position + by);
        let group = item.group.map(|group| *groups.entry(group).or_insert_with(|| to.fresh_group()));
        let id = to.fresh();
        let landed = Item {
            id,
            track,
            lane,
            group,
            beats: None,
            locked: false,
            ..project.in_beats().moved(item, item.position + by)
        };
        to.landed.push(Landed::copied(project, item, &landed, own.clone()));
        to.make(ItemAction::AddItem { item: landed })?;
        to.report.made.push(id);
    }
    Ok(())
}

fn has_lane(project: &ProjectState, item: &Item) -> bool {
    item.lane.is_none_or(|lane| {
        project
            .compings
            .get(Owner::Track(item.track))
            .is_some_and(|comping| comping.lane(lane).is_some())
    })
}

/// The lane `item` is on when it is put on `track` at `at`: its own on its
/// own track, the one that plays there on another.
#[must_use]
pub fn landing_lane(project: &ProjectState, item: &Item, track: TrackId, at: f64) -> Option<LaneId> {
    if track == item.track && has_lane(project, item) {
        item.lane
    } else {
        playing_lane(project, track, at)
    }
}

/// The lane that plays on a track at `at`, for what's put there: a comp's
/// is its area's there, else its nearest's; none without lanes.
fn playing_lane(project: &ProjectState, track: TrackId, at: f64) -> Option<LaneId> {
    let comping = project.compings.get(Owner::Track(track))?;
    let away = |area: &comping::Area| (area.start - at).max(at - area.end).max(0.0);
    let comped = || {
        let areas = &comping.active_comp()?.areas;
        areas.iter().min_by(|a, b| away(a).total_cmp(&away(b))).map(|area| area.lane)
    };
    match comping.active() {
        Some(Choice::Lane(lane)) => Some(lane),
        _ => comped().or_else(|| comping.lanes().first().map(|lane| lane.id)),
    }
}

fn duplicate(project: &ProjectState, to: &mut Edited, on: &On, times: u32) -> Done {
    let pieces = pieces(project, on)?;
    if !(1..=1_000).contains(&times) {
        return Err(ArrangeError::OutOfRange {
            what: String::from("how many times"),
            value: f64::from(times),
        });
    }
    let earliest = pieces.iter().map(|piece| piece.item.position).fold(f64::INFINITY, f64::min);
    let latest = pieces.iter().map(|piece| piece.item.end()).fold(0.0, f64::max);
    // A stretch of time copied is as long as the stretch, quiet ends and all.
    let (start, end) = (on.from.unwrap_or(earliest), on.to.unwrap_or(latest));
    let first = earliest - start;
    for n in 1..=times {
        paste(project, to, &pieces, start + first + (end - start) * f64::from(n), None)?;
    }
    Ok(())
}

fn remove(project: &ProjectState, to: &mut Edited, on: &On, close: bool) -> Done {
    let items = reached(project, on)?;
    let (from, until) = on.span();
    let asked = on.from.is_some() && on.to.is_some();
    let mut taken = if asked {
        vec![(from, until)]
    } else {
        merged(items.iter().map(|item| (item.position.max(from), item.end().min(until))).collect())
    };
    let mut tracks: Vec<TrackId> = items.iter().map(|item| item.track).collect();
    tracks.extend(on.tracks.iter().copied());
    // Closed up, a group's source lane loses what its edit lane does.
    let tracks = kits::with_groups(project, &tracks, &items);
    let mut kits: Vec<(&EditGroup, Vec<kits::Gone>)> = Vec::new();
    for kit in kits::whole(project, &tracks).filter(|_| close) {
        if !items.iter().any(|item| kits::is_on(kit.group, item)) {
            continue;
        }
        let gone: Option<Vec<kits::Gone>> = taken.iter().map(|span| kit.gone(*span, asked)).collect();
        // What plays there is of another place: only what plays goes.
        let Some(gone) = gone else { continue };
        unlocked(project, &kit, taken.first().map_or(from, |first| first.0))?;
        kits.push((kit.group, gone));
    }
    // Slices alone are taken out from the start of one to the start of the
    // next, not to where they have faded out under it.
    if let ([(group, gone)], false) = (&kits[..], asked)
        && items.iter().all(|item| kits::is_on(group, item))
    {
        taken = gone.iter().map(kits::Gone::span).collect();
    }
    let kit_of = |item: &Item| kits.iter().find(|(group, _)| kits::is_on(group, item));
    // Only the stretch: cut at its ends, what's inside goes.
    let mut gone: Vec<ItemId> = Vec::new();
    for item in items.iter().filter(|item| kit_of(item).is_none()) {
        let mut inside = item.id;
        if item.position < from {
            match to.split(inside, from)? {
                Some(later) => inside = later,
                // It ends there: none of it is in the stretch.
                None if item.position < from - SHORTEST => continue,
                None => {}
            }
        }
        to.split(inside, until)?;
        gone.push(inside);
    }
    // Every lane of a track with comps closes up, what is hidden too.
    let rows: BTreeSet<(TrackId, Option<LaneId>)> = items.iter().map(|item| (item.track, item.lane)).collect();
    let reached: BTreeSet<ItemId> = items.iter().map(|item| item.id).collect();
    let comped: Vec<TrackId> = comped::with_comps(project, &tracks).filter(|_| close).collect();
    comps_unlocked(project, &comped, taken.first().map_or(from, |first| first.0))?;
    for item in project.items.all().iter().filter(|item| !item.locked) {
        if let Some((group, stretches)) = kit_of(item) {
            gone.extend(kits::cut_out(to, &project.items, group, item, stretches)?);
        } else if comped.contains(&item.track) && item.lane.is_some() && !reached.contains(&item.id) {
            gone.extend(cut_out(to, item, &taken)?);
        }
    }
    let whole = |item: &&Item| kit_of(item).is_none() && item.position >= from - SHORTEST && item.end() <= until + SHORTEST;
    let let_go: Vec<Landed> = items.iter().filter(whole).map(Landed::gone).collect();
    for id in gone {
        to.make(ItemAction::RemoveItem { id })?;
        to.report.made.retain(|made| *made != id);
    }
    if close {
        to.carried = carried::closed(project, &to.items, &tracks, &taken);
        to.carried.extend(kits::closed(project, &kits));
        let from_all: Vec<(f64, f64, f64)> = taken.iter().map(|(start, end)| (*start, *end, end - start)).collect();
        to.carried.extend(comped::retimed(project, &comped, &let_go, |track, lane, at| {
            closed_up(kits::gone_on(&kits, (track, lane)).as_ref().unwrap_or(&from_all), at)
        }));
        let later: Vec<Item> = to.items.all().iter().filter(|item| !item.locked).cloned().collect();
        for item in later {
            let by: f64 = match kit_of(&item) {
                Some((group, stretches)) => kits::earlier(group, stretches, &item),
                None if rows.contains(&(item.track, item.lane)) || (comped.contains(&item.track) && item.lane.is_some()) => {
                    taken.iter().map(|span| moves_up(&item, *span)).sum()
                }
                None => 0.0,
            };
            if by > 0.0 {
                // The few ms a slice starts before its hit have no place
                // before the song's start.
                if by > item.position + 1e-6 {
                    to.trim(item.id, by, item.end())?;
                }
                to.make(ItemAction::MoveItem {
                    id: item.id,
                    track: item.track,
                    position: (item.position - by).max(0.0),
                })?;
            }
        }
    } else if !(on.from.is_some() || on.to.is_some()) {
        // Taken out of a stretch, it is quiet there; deleted, what it was
        // comped over plays again.
        to.landed = let_go;
    }
    Ok(())
}

/// How much earlier `item` comes once a stretch is gone. One that only fades
/// in over its end is after it, as far as the rest.
fn moves_up(item: &Item, (start, end): (f64, f64)) -> f64 {
    if item.position > start && item.position + item.fade_in.seconds >= end {
        end - start
    } else {
        (item.position.min(end) - start).max(0.0)
    }
}

/// `item` cut at the ends of every stretch of `taken` (in order) in it: the
/// pieces inside them, to be removed. Where it only fades in or out over an
/// end it is left whole.
fn cut_out(to: &mut Edited, item: &Item, taken: &[(f64, f64)]) -> Result<Vec<ItemId>, ArrangeError> {
    let mut out = Vec::new();
    let mut piece = item.id;
    let over = |(from, until): &&(f64, f64)| {
        item.end() > from + item.fade_out.seconds + SHORTEST && item.position < until - item.fade_in.seconds - SHORTEST
    };
    for (from, until) in taken.iter().filter(over) {
        let inside = to.split(piece, *from)?.unwrap_or(piece);
        out.push(inside);
        match to.split(inside, *until)? {
            Some(later) => piece = later,
            None => break,
        }
    }
    Ok(out)
}

/// Where `at` is once `gone` (stretches in order, each with how much
/// earlier what is after it comes) is taken out.
fn closed_up(gone: &[(f64, f64, f64)], at: f64) -> f64 {
    let mut by = 0.0;
    for (from, until, seconds) in gone {
        if at >= *until {
            by += seconds;
        } else if at > *from {
            return from - by;
        }
    }
    at - by
}

/// Refused where a take after `at` on a track of `comped` is locked: the
/// comp would move on without it.
fn comps_unlocked(project: &ProjectState, comped: &[TrackId], at: f64) -> Done {
    let held = |item: &&Item| item.locked && item.lane.is_some() && item.end() > at && comped.contains(&item.track);
    match project
        .items
        .all()
        .iter()
        .find(held)
        .and_then(|item| project.tracks.get(item.track))
    {
        Some(track) => Err(is_locked(&track.name)),
        None => Ok(()),
    }
}

fn is_locked(track: &str) -> ArrangeError {
    ArrangeError::NothingToDo {
        why: format!("an item on {track} is locked: unlock it before moving time"),
    }
}

/// Refused where an item of `kit` after `at` is locked: it would stay while
/// what is cut from it moves.
fn unlocked(project: &ProjectState, kit: &kits::Kit<'_>, at: f64) -> Done {
    match kit.locked(project, at) {
        Some(track) => Err(is_locked(&track)),
        None => Ok(()),
    }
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
        // A kit goes whole.
        let kits = tracks.iter().filter_map(|track| project.editing.group_of(*track));
        let mics = kits.flat_map(|kit| kit.tracks.iter().map(|member| member.track));
        let all: BTreeSet<TrackId> = tracks.iter().copied().chain(mics).collect();
        all.into_iter().collect()
    };
    let mut seams: Vec<(&EditGroup, kits::Seam)> = Vec::new();
    for kit in kits::whole(project, &tracks) {
        // Where what plays was recorded elsewhere there's no moment to go
        // by: both lanes open there, and the hits with them.
        let seam = kit.seam(at).unwrap_or(kits::Seam { played: at, recorded: at });
        unlocked(project, &kit, at)?;
        seams.push((kit.group, seam));
    }
    let comped: Vec<TrackId> = comped::with_comps(project, &tracks).collect();
    comps_unlocked(project, &comped, at)?;
    let place = |item: &Item| kits::place(&seams, item, at);
    let across: Vec<Item> = project
        .items
        .all()
        .iter()
        .filter(|item| tracks.contains(&item.track) && item.end() > place(item) && !item.locked)
        .filter(|item| !kits::fades_over(&project.items, &seams, item, place(item)))
        .cloned()
        .collect();
    if across.is_empty() {
        return Err(nothing("nothing there or later to move on"));
    }
    cut_each(to, &across, |item| vec![place(item)])?;
    let later: Vec<Item> = to
        .items
        .all()
        .iter()
        .filter(|item| tracks.contains(&item.track) && item.position >= place(item) - SHORTEST && !item.locked)
        .cloned()
        .collect();
    for item in later {
        to.make(ItemAction::MoveItem {
            id: item.id,
            track: item.track,
            position: item.position + seconds,
        })?;
    }
    to.carried = carried::opened(project, &to.items, &tracks, at, seconds);
    to.carried.extend(kits::opened(project, &seams, seconds));
    to.carried.extend(comped::retimed(project, &comped, &[], |track, lane, there| {
        let after = there >= kits::place_on(&seams, (track, lane), at) - SHORTEST;
        if after { there + seconds } else { there }
    }));
    Ok(())
}

fn crossfade(project: &ProjectState, to: &mut Edited, on: &On, seconds: f64, shape: FadeShape) -> Done {
    let seconds = positive("a crossfade", seconds)?;
    let items = reached(project, on)?;
    let mut made = 0;
    for row in to.rows(items.iter().map(|item| item.id)) {
        for pair in row.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            if b.position - a.end() > seconds {
                continue;
            }
            // About the middle of what's there: the cut, the gap or the overlap.
            to.crossfade(a.id, b.id, (a.end().min(b.end()) + b.position) / 2.0, seconds, shape)?;
            made += 1;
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
/// the same recording played the same way, at the same place in it, under
/// the same `rides`. One muted and one not don't: joined, both would be
/// what the first is.
fn goes_on(song: InBeats<'_>, rides: &Rides<'_>, a: &Item, b: &Item) -> bool {
    let plain = |item: &Item| {
        let mut data = item.data.clone();
        for field in ["gain", FOUND, FOUND_GAIN] {
            data.remove(field);
        }
        data
    };
    a.kind == b.kind
        && a.muted == b.muted
        && a.rate == b.rate
        && a.preserve_pitch == b.preserve_pitch
        && a.reversed == b.reversed
        && !a.reversed
        && !a.loop_source
        && a.pitch == b.pitch
        && a.takes.is_empty()
        && b.takes.is_empty()
        && a.stretch_markers.is_empty()
        && b.stretch_markers.is_empty()
        && song
            .part(a, b.position, b.end())
            .is_some_and(|there| (there.offset - b.offset).abs() < LINES_UP)
        && plain(a) == plain(b)
        && rides.go_on(a, b)
}

/// Neighbours among `ids` that go on from each other made one, over gaps
/// up to `across`: how many went.
fn join(project: &ProjectState, to: &mut Edited, ids: impl Iterator<Item = ItemId>, across: f64) -> Result<u32, ArrangeError> {
    let rides = Rides::of(project);
    let mut joined = 0;
    for row in to.rows(ids) {
        let mut kept: Option<Item> = None;
        for item in row {
            let Some(a) = kept
                .take()
                .filter(|a| item.position - a.end() <= across && goes_on(to.in_beats(), &rides, a, &item) && gain_of(a) == gain_of(&item))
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
    for row in to.rows(items.iter().map(|item| item.id)) {
        let mut end: Option<f64> = None;
        for item in row {
            let position = end.map_or(
                item.position,
                |end| if item.position > end + gap { end + gap } else { item.position },
            );
            if position != item.position {
                to.shift(&item, position)?;
            }
            end = Some(end.unwrap_or(0.0).max(position + item.length));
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

fn gain(project: &ProjectState, to: &mut Edited, on: &On, change: impl Fn(f64) -> f64) -> Done {
    for item in reached(project, on)?.into_iter().filter(is_audio) {
        let gain = change(gain_of(&item));
        finite("a gain", gain)?;
        to.gain(item.id, gain, None)?;
    }
    if to.actions.is_empty() {
        Err(nothing("none of these is a recording"))
    } else {
        Ok(())
    }
}

fn reverse(project: &ProjectState, to: &mut Edited, on: &On) -> Done {
    for item in reached(project, on)? {
        // Notes and pictures have no way to play backwards.
        if !is_audio(&item) {
            to.leave(item.id, "only a recording plays backwards");
            continue;
        }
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
    if to.actions.is_empty() {
        return Err(nothing("none of these is a recording"));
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
    join(project, to, items.iter().map(|item| item.id), across)?;
    if to.actions.is_empty() {
        Err(nothing("nothing here was cut or turned down"))
    } else {
        Ok(())
    }
}
