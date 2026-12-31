//! What each edit comes to, from the project alone.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
    string::String,
    vec,
    vec::Vec,
};

use comping::{Choice, LaneId};
use editing::{EditGroup, EditGroupId};
use item::{Fade, FadeEnd, FadeShape, Item, ItemAction, ItemId, Items, KindData, KindValue};
use project::{InBeats, ProjectState, lanes::Owner};
use track::TrackId;

use crate::edited::{Groups, SHORTEST, gain_of};
use crate::{ArrangeError, ArrangeRequest, Edited, FOUND, FOUND_GAIN, On, Outcome, from_db, reached};
use crate::{Landed, carried, comped, go_along, kits, rides::Rides};

type Done = Result<(), ArrangeError>;

/// What `request` comes to against `project`, as item actions to make as
/// one step: nothing is changed here.
///
/// # Errors
/// Nothing there to edit, a value out of range, what the item contract
/// refuses; [`ArrangeError::Listens`] for an edit that hears first.
pub fn plan(project: &ProjectState, request: &ArrangeRequest) -> Result<Outcome, ArrangeError> {
    plan_scoped(project, request, true)
}

/// As [`plan`], but per-track ripple leaves the song map alone even
/// when all tracks happen to be selected.
///
/// # Errors
/// The same refusals as [`plan`].
pub fn plan_scoped(project: &ProjectState, request: &ArrangeRequest, carry_song: bool) -> Result<Outcome, ArrangeError> {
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
        R::RemoveItems { on, close } => remove(project, to, on, *close, carry_song)?,
        R::InsertTime { at, seconds, tracks } => insert_time(project, to, *at, *seconds, tracks, carry_song)?,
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
        R::PinSound { on, at } => crate::pins::pin(project, to, on, at)?,
        R::UnpinSound { on, at } => crate::pins::unpin(project, to, on, *at)?,
        R::GlueItems { .. }
        | R::PrintEffects { .. }
        | R::NormalizeItems { .. }
        | R::SplitAtAttacks { .. }
        | R::StripSilence { .. }
        | R::CleanUp { .. }
        | R::Tighten { .. }
        | R::ConformToTempo { .. } => {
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
    if cut(to, &crate::reach::at_cuts(project, on, &at)?, &at)? == 0 {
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
    // Keep the original cut index across staggered grouped takes. A
    // local index would put unrelated pieces in the same group.
    let ordered = at.is_sorted();
    cut_each(to, items, |item| {
        let range = if ordered {
            let first = at.partition_point(|&time| time <= item.position);
            let end = at.partition_point(|&time| time < item.end());
            first..end
        } else {
            0..at.len()
        };
        range.map(|i| (i, at[i]))
    })
}

/// [`cut`], each item at places of its own, as many for every one.
fn cut_each<I: IntoIterator<Item = (usize, f64)>>(to: &mut Edited, items: &[Item], at: impl Fn(&Item) -> I) -> Result<u32, ArrangeError> {
    let mut groups = Groups::new();
    let mut cuts = 0;
    for item in items {
        let mut piece = item.id;
        for (n, at) in at(item) {
            let Some(later) = to.split(piece, at)? else { continue };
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

/// Where held items were copied or cut.
#[derive(Debug, Clone, Copy)]
pub struct CopiedFrom<'a> {
    /// The song they were in, as it was then.
    pub project: &'a ProjectState,
    /// Whether it's another one than they are pasted in: the ids of its
    /// items, lanes and comps say nothing there.
    pub elsewhere: bool,
}

/// `items`, held since they were in `from`, put at `at` with the envelopes,
/// effects and choice of take they had there: cut, the project has them no
/// more.
///
/// # Errors
/// Nothing held, a value out of range, what the item contract refuses.
pub fn paste(
    project: &ProjectState,
    from: CopiedFrom<'_>,
    items: &[Item],
    at: f64,
    track: Option<TrackId>,
) -> Result<Outcome, ArrangeError> {
    let mut edited = Edited::new(project);
    edited.copying_from(from);
    put(project, &mut edited, items, at, track)?;
    let along = go_along(project, &edited.landed);
    edited.carried.extend(along);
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
    // What was copied, and what it became.
    let mut became: BTreeMap<ItemId, ItemId> = BTreeMap::new();
    let mut lights: Vec<(ItemId, KindData)> = Vec::new();
    for item in items {
        let landed = row(item.track)
            .and_then(|row| usize::try_from(row as i64 + down).ok())
            .and_then(|row| order.get(row))
            .copied();
        let Some(track) = landed.or(track) else {
            to.leave(item.id, "its track is gone");
            continue;
        };
        let elsewhere = to.is_from_elsewhere();
        let lane = if elsewhere {
            playing_lane(project, track, item.position + by)
        } else {
            landing_lane(project, item, track, item.position + by)
        };
        let group = item.group.map(|group| *groups.entry(group).or_insert_with(|| to.fresh_group()));
        let id = to.fresh();
        if let Some(starts) = starts_in(to.source(), item) {
            to.copied(id, item.id, starts);
        }
        let landed = Item {
            id,
            track,
            lane,
            group,
            beats: None,
            locked: false,
            ..project.in_beats().moved(item, item.position + by)
        };
        // Never taken for the one here that has the id and lane it had there.
        let (its, was_on) = if elsewhere { (id, None) } else { (item.id, item.lane) };
        let was = Item {
            id: its,
            lane: was_on,
            ..item.clone()
        };
        to.landed.push(Landed::copied(&was, &landed));
        became.insert(item.id, id);
        if landed.kind == lighting_item::KIND {
            lights.push((id, landed.data.clone()));
        }
        to.make(ItemAction::AddItem { item: landed })?;
        to.report.made.push(id);
    }
    for (id, data) in lights {
        if let Some(data) = lighting_item::copied(&data, |of| became.get(&of).copied()) {
            to.make(ItemAction::SetItemData { id, data })?;
        }
    }
    Ok(())
}

/// Whether two items' sources name one recording: held for another song, a
/// source is named by its whole path.
fn same_recording(whole: Option<&KindValue>, held: Option<&KindValue>) -> bool {
    let (Some(KindValue::Text(there)), Some(KindValue::Text(held))) = (whole, held) else {
        return whole == held;
    };
    there == held
        || held
            .strip_suffix(there.as_str())
            .is_some_and(|folder| folder.ends_with(['/', '\\']))
}

/// How far into the item it was copied from `held` starts, in seconds; none
/// when that item is gone (cut), or its id is another recording's now.
fn starts_in(project: &ProjectState, held: &Item) -> Option<f64> {
    let whole = project.items.get(held.id)?;
    if whole.kind != held.kind || !same_recording(whole.data.get("source"), held.data.get("source")) {
        return None;
    }
    let there = || project.in_beats().part(whole, held.position, held.end());
    if held.position >= whole.position && held.end() <= whole.end() && there().is_some_and(|there| there.offset == held.offset) {
        return Some(held.position - whole.position);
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

/// The lane `item` is on when it is put on `track` at `at`: its own on its
/// own track, the one that plays there on another.
#[must_use]
pub fn landing_lane(project: &ProjectState, item: &Item, track: TrackId, at: f64) -> Option<LaneId> {
    if track == item.track && has_lane(project, item) {
        return item.lane;
    }
    let named = || {
        let from = project.compings.get(Owner::Track(item.track))?.lane(item.lane?)?;
        if from.name.is_empty() {
            return None;
        }
        let mut matching = project
            .compings
            .get(Owner::Track(track))?
            .lanes()
            .iter()
            .filter(|lane| lane.name == from.name);
        let lane = matching.next()?.id;
        matching.next().is_none().then_some(lane)
    };
    named().or_else(|| playing_lane(project, track, at))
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
        put(project, to, &items, start + first + (end - start) * f64::from(n), None)?;
    }
    Ok(())
}

fn remove(project: &ProjectState, to: &mut Edited, on: &On, close: bool, carry_song: bool) -> Done {
    let items = match reached(project, on) {
        Err(ArrangeError::NothingThere) if close && on.from.is_some() && on.to.is_some() && !on.tracks.is_empty() => Vec::new(),
        result => result?,
    };
    let span = on.span();
    if span.1 - span.0 <= SHORTEST {
        return Err(nothing("that's no stretch of time to take out"));
    }
    if !close {
        let gone = take_out(to, &items, span, &mut Groups::new())?;
        if gone.is_empty() {
            return Err(nothing("none of these is in that stretch"));
        }
        // Taken out of a stretch, it is quiet there; deleted, what it was
        // comped over plays again.
        if on.from.is_none() && on.to.is_none() {
            to.landed = gone.iter().map(Landed::gone).collect();
        }
        return Ok(());
    }
    // Closed up, a group's source lane loses what its edit lane does.
    let tracks: Vec<TrackId> = items.iter().map(|item| item.track).chain(on.tracks.iter().copied()).collect();
    let mut tracks = kits::with_groups(project, &tracks, &items);
    let asked = on.from.is_some() && on.to.is_some();
    // A kit asked for by one of its mics goes whole, though it is quiet there.
    let named = |group: &EditGroup| asked && on.tracks.iter().any(|track| group.has(*track));
    for group in project.editing.groups().iter().filter(|group| named(group)) {
        let mics = group.tracks.iter().map(|member| member.track);
        let more: Vec<TrackId> = mics.filter(|track| !tracks.contains(track)).collect();
        tracks.extend(more);
    }
    // Every lane of a track with comps closes up, what is hidden too.
    let comped: Vec<TrackId> = comped::with_comps(project, &tracks).collect();
    let mut taken = Taken::new();
    let mut kits: Vec<(&EditGroup, Vec<kits::Gone>)> = Vec::new();
    // On the lanes of a group whose edit lane plays another place there,
    // only what plays goes.
    let mut apart: Vec<&EditGroup> = Vec::new();
    for group in project.editing.groups() {
        let of: Vec<&Item> = items.iter().filter(|item| kits::is_on(group, item)).collect();
        let has_lanes = group.tracks.iter().any(|member| member.lanes.is_some());
        if of.is_empty() && !(has_lanes && named(group)) {
            continue;
        }
        let mut spans = if asked {
            vec![span]
        } else {
            merged(of.iter().map(|item| (item.position.max(span.0), item.end().min(span.1))).collect())
        };
        let kit = kits::whole(project, &tracks).find(|kit| kit.group.id == group.id);
        let gone = kit.and_then(|kit| {
            let gone: Option<Vec<kits::Gone>> = spans.iter().map(|span| kit.gone(*span, asked)).collect();
            Some((kit, gone?))
        });
        match gone {
            Some((kit, gone)) => {
                unlocked(project, kit.group, spans.first().map_or(span.0, |first| first.0))?;
                // Slices alone are taken out from the start of one to the
                // start of the next, not to where they have faded out under it.
                if !asked {
                    spans = gone.iter().map(kits::Gone::span).collect();
                }
                kits.push((group, gone));
            }
            // Quiet there: both lanes close up alike.
            None if of.is_empty() => kits.push((group, vec![kits::Gone::alike(span)])),
            None => apart.push(group),
        }
        for member in &group.tracks {
            taken.insert(member.track, spans.clone());
        }
    }
    let kit_of = |item: &Item| kits.iter().find(|(group, _)| kits::is_on(group, item));
    let on_apart = |item: &Item| apart.iter().any(|group| kits::is_on(group, item));
    let rows: BTreeSet<Row> = items.iter().map(|item| (item.track, item.lane)).collect();
    let on_comped = |item: &Item| item.lane.is_some() && comped.contains(&item.track);
    // Time goes from every lane, or a take that doesn't play would be late.
    // A kit before its first cut closes up as one, its hits with it.
    let uncut: Vec<&EditGroup> = {
        let groups = project.editing.groups().iter();
        groups
            .filter(|group| {
                let lanes = group.tracks.iter().any(|member| member.lanes.is_some());
                (named(group) && !lanes) || items.iter().any(|item| kits::is_uncut(project, group, item))
            })
            .collect()
    };
    let of_uncut = |item: &Item| uncut.iter().any(|group| kits::is_uncut(project, group, item));
    let closes = |item: &Item| {
        rows.contains(&(item.track, item.lane))
            || of_uncut(item)
            || (on_comped(item) && !on_apart(item))
            || (asked && tracks.contains(&item.track) && !on_apart(item))
    };
    let loose: Vec<Item> = items.iter().filter(|item| kit_of(item).is_none()).cloned().collect();
    let mut groups = Groups::new();
    let out = take_out(to, &loose, span, &mut groups)?;
    if asked {
        taken = tracks.iter().map(|track| (*track, vec![span])).collect();
    } else {
        for item in out.iter().filter(|item| !on_apart(item)) {
            taken.entry(item.track).or_default().push((item.position, item.end()));
        }
    }
    let mut hits = kits.clone();
    for group in uncut.iter().copied() {
        let mics = || group.tracks.iter().map(|member| member.track);
        let lost = merged(mics().filter_map(|track| taken.get(&track)).flatten().copied().collect());
        let Some((from, _)) = lost.first() else { continue };
        unlocked(project, group, *from)?;
        taken.extend(mics().map(|track| (track, lost.clone())));
        hits.push((group, lost.into_iter().map(kits::Gone::alike).collect()));
    }
    let taken: Taken = taken.into_iter().map(|(track, spans)| (track, merged(spans))).collect();
    let of = |track: TrackId| taken.get(&track).map_or(&[][..], Vec::as_slice);
    for track in &comped {
        if let Some((from, _)) = of(*track).first() {
            comps_unlocked(project, &[*track], *from)?;
        }
    }
    let reached: BTreeSet<ItemId> = items.iter().map(|item| item.id).collect();
    let unreached = |item: &Item| {
        let cut = asked || on_comped(item) || of_uncut(item) || !rows.contains(&(item.track, item.lane));
        cut && closes(item) && !reached.contains(&item.id)
    };
    let mut gone = Vec::new();
    for item in project.items.all().iter().filter(|item| !item.locked) {
        gone.extend(if let Some((group, stretches)) = kit_of(item) {
            kits::cut_out(to, &project.items, group, item, stretches, &mut groups)?
        } else if unreached(item) {
            cut_out(to, item, of(item.track), &mut groups)?
        } else {
            continue;
        });
    }
    to.remove(gone)?;
    let whole = |item: &&Item| item.position >= span.0 - SHORTEST && item.end() <= span.1 + SHORTEST;
    let let_go: Vec<Landed> = loose.iter().filter(whole).map(Landed::gone).collect();
    to.carried.extend(comped::retimed(project, &comped, &let_go, |track, lane, at| {
        let of_track = || of(track).iter().map(|(start, end)| (*start, *end, end - start)).collect();
        let stays = apart.iter().any(|group| kits::has_lane(group, track, lane)) && !rows.contains(&(track, Some(lane)));
        if stays {
            return at;
        }
        closed_up(&kits::gone_on(&kits, (track, lane)).unwrap_or_else(of_track), at)
    }));
    let later: Vec<Item> = to.items.all().iter().filter(|item| !item.locked).cloned().collect();
    for item in later {
        let by: f64 = match kit_of(&item) {
            Some((group, stretches)) => kits::earlier(group, stretches, &item),
            None if closes(&item) => of(item.track).iter().map(|span| moves_up(&item, *span)).sum(),
            None => 0.0,
        };
        if by > 0.0 {
            // The few ms a slice starts before its hit have no place before
            // the song's start.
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
    to.carried.extend(kits::closed(project, &hits));
    to.carried.extend(closed(project, &taken, &to.items, carry_song));
    Ok(())
}

/// A track's lane, or what's on none of its lanes.
type Row = (TrackId, Option<LaneId>);
/// The stretches of time each track loses.
type Taken = BTreeMap<TrackId, Vec<(f64, f64)>>;

/// Take what's between `from` and `until` out of `items`, those across an
/// end cut there: what went. An item that only reaches in by a rounding is
/// beside the stretch, not in it, and stays.
fn take_out(to: &mut Edited, items: &[Item], (from, until): (f64, f64), groups: &mut Groups) -> Result<Vec<Item>, ArrangeError> {
    let mut gone: Vec<Item> = Vec::new();
    for item in items {
        let mut inside = item.id;
        if from > item.position + SHORTEST {
            let Some(later) = to.split(inside, from)? else { continue };
            inside = later;
        } else if until <= item.position + SHORTEST && item.end() > until {
            continue;
        }
        if let Some(later) = to.split(inside, until)? {
            to.regroup(later, item.group, 0, groups)?;
        }
        gone.extend(to.item(inside));
    }
    to.remove(gone.iter().map(|item| item.id).collect())?;
    Ok(gone)
}

/// The tracks' automation closed up over what each lost; and the song's
/// marks and tempo changes, when all of them lost the same.
fn closed(project: &ProjectState, taken: &Taken, items: &Items, carry_song: bool) -> Vec<project::ProjectAction> {
    let mut spans = taken.values();
    let first = spans.next();
    if let Some(alike) = first.filter(|first| spans.all(|other| other == *first)) {
        let tracks: Vec<TrackId> = taken.keys().copied().collect();
        return carried::closed(project, &tracks, alike, items, carry_song);
    }
    let each = taken.iter();
    each.flat_map(|(track, spans)| carried::closed(project, &[*track], spans, items, carry_song))
        .collect()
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
fn cut_out(to: &mut Edited, item: &Item, taken: &[(f64, f64)], groups: &mut Groups) -> Result<Vec<ItemId>, ArrangeError> {
    let mut out = Vec::new();
    let mut piece = item.id;
    let over = |(_, (from, until)): &(usize, &(f64, f64))| {
        item.end() > from + item.fade_out.seconds + SHORTEST && item.position < until - item.fade_in.seconds - SHORTEST
    };
    for (n, (from, until)) in taken.iter().enumerate().filter(over) {
        let inside = to.split(piece, *from)?.unwrap_or(piece);
        out.push(inside);
        match to.split(inside, *until)? {
            Some(later) => {
                to.regroup(later, item.group, n, groups)?;
                piece = later;
            }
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
fn unlocked(project: &ProjectState, kit: &EditGroup, at: f64) -> Done {
    match kits::locked(project, kit, at) {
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

fn insert_time(project: &ProjectState, to: &mut Edited, at: f64, seconds: f64, tracks: &[TrackId], carry_song: bool) -> Done {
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
        unlocked(project, kit.group, at)?;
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

    cut_each(to, &across, |item| [(0, place(item))])?;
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
    to.carried = carried::opened(project, &tracks, at, seconds, &to.items, carry_song);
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
        && a.loop_source == b.loop_source
        && a.takes.len() == b.takes.len()
        && a.stretch_markers.is_empty()
        && b.stretch_markers.is_empty()
        && song.part(a, b.position, b.end()).is_some_and(|there| {
            (there.offset - b.offset).abs() < LINES_UP
                && there.takes.iter().zip(&b.takes).all(|(a, b)| {
                    let mut same = a.clone();
                    same.offset = b.offset;
                    (a.offset - b.offset).abs() < LINES_UP && same == *b
                })
        })
        && plain(a) == plain(b)
        && rides.go_on(a, b)
}

/// Neighbours among `ids` that go on from each other made one, over gaps
/// up to `across`: how many went. On the mics of a kit all of them there or
/// none: one joined alone wouldn't be cut with the others any more.
fn join(project: &ProjectState, to: &mut Edited, ids: impl Iterator<Item = ItemId>, across: f64) -> Result<u32, ArrangeError> {
    let rides = Rides::of(project);
    let rows = to.rows(ids);
    let kit = |item: &Item| project.editing.group_of(item.track).map(|kit| kit.id);
    let is_one = |to: &Edited, a: &Item, b: &Item| {
        b.position - a.end() <= across
            && project.compings.get(Owner::Item(a.id)) == project.compings.get(Owner::Item(b.id))
            && goes_on(to.in_beats(), &rides, a, b)
            && gain_of(a) == gain_of(b)
    };
    let mut apart: BTreeMap<EditGroupId, Vec<f64>> = BTreeMap::new();
    for pair in rows.iter().flat_map(|row| row.windows(2)) {
        if let (Some(kit), false) = (kit(&pair[1]), is_one(to, &pair[0], &pair[1])) {
            apart.entry(kit).or_default().push(pair[1].position);
        }
    }
    apart.values_mut().for_each(|cuts| cuts.sort_by(f64::total_cmp));
    let stays = |item: &Item| {
        let cuts = kit(item).and_then(|kit| apart.get(&kit)).map_or(&[][..], Vec::as_slice);
        let near = cuts.partition_point(|at| *at < item.position - SHORTEST);
        cuts.get(near).is_some_and(|at| *at <= item.position + SHORTEST)
    };
    let mut joined = 0;
    for row in rows {
        let mut kept: Option<Item> = None;
        for item in row {
            let Some(a) = kept.take().filter(|a| !stays(&item) && is_one(to, a, &item)) else {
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
    // A kit's gaps are where none of its mics has anything.
    for row in kits::as_one(project, to.rows(items.iter().map(|item| item.id))) {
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
                to.shift(&item, position)?;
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

pub(crate) fn is_audio(item: &Item) -> bool {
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

/// Move the selected cut and later items without cutting through earlier
/// audio. A negative nudge closes time for the maps, never deletes audio.
/// Kit source and edit lanes use their own seam positions.
///
/// # Errors
/// No selection, a locked follower, or a movement before the start.
pub fn ripple_move(project: &ProjectState, on: &On, by: f64, tracks: &[TrackId], carry_song: bool) -> Result<Outcome, ArrangeError> {
    let selected = reached(project, on)?;
    let at = selected[0].position;
    let by = finite("a move", by)?.max(-at);
    if by.abs() < 1e-10 {
        return Err(nothing("nothing moved"));
    }
    let mut to = Edited::new(project);
    let seams: Vec<_> = kits::whole(project, tracks)
        .map(|kit| {
            let seam = kit.seam(at).unwrap_or(kits::Seam { played: at, recorded: at });
            (kit.group, seam)
        })
        .collect();
    let selected: BTreeSet<_> = selected.iter().map(|i| i.id).collect();
    for item in project.items.all().iter().filter(|i| tracks.contains(&i.track)) {
        if !selected.contains(&item.id) && item.position < kits::place(&seams, item, at) - SHORTEST {
            continue;
        }
        if item.locked || project.tracks.get(item.track).is_some_and(|t| t.edit_locked) || item.position + by < 0.0 {
            return Err(nothing("a later item cannot move"));
        }
        to.make(ItemAction::MoveItem {
            id: item.id,
            track: item.track,
            position: item.position + by,
        })?;
    }
    to.carried = if by < 0.0 {
        carried::closed(project, tracks, &[(at + by, at)], &to.items, carry_song)
    } else {
        carried::opened(project, tracks, at, by, &to.items, carry_song)
    };
    to.carried.extend(kits::opened(project, &seams, by));
    let comped: Vec<_> = comped::with_comps(project, tracks).collect();
    to.carried.extend(comped::retimed(project, &comped, &[], |track, lane, there| {
        if there >= kits::place_on(&seams, (track, lane), at) - SHORTEST {
            there + by
        } else {
            there
        }
    }));
    Ok(to.outcome())
}
