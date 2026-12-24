//! Cutting a group's edit lanes, every track with the same pieces so the
//! group stays phase-locked:
//!
//! 1. **Solve** (`slip-dsp`): every event of the group as it plays now (or,
//!    for a requantize, as recorded), and what the request asks of them
//!    (targets, markers removed, sound deleted, rides), solved at once
//!    into moments (events struck together move together) and how far
//!    each moves; a request that can't be done without a choice is
//!    refused with each conflict said.
//! 2. **Place** (`placement-dsp`): each kept moment as a hit (where it was
//!    recorded, and where it plays minus that), the recording laid out over
//!    the group's whole stretch in pieces, cut only where a shift changes,
//!    gaps filled by the recording's own audio before any stretch.
//! 3. **Delete**: a moment whose sound goes has its slice taken out and the
//!    slice before it drawn on to the next (the old `DRUMS_APPLY` close).
//! 4. **Render** (`slicing-dsp`, the contract's render rule): the same
//!    pieces on each track's edit lane, from its own source lane, as
//!    ordinary item actions.
//!
//! Also here: a stretch put back as recorded, a stretch taken out, and a
//! group's lanes set up.

use std::collections::BTreeSet;

use comping::{Choice, CompingAction, Lane, LaneId};
use editing::{
    EditGroup, EditLanes, EditOutcome, EditingAction, GroupTrack, Report, RequestError, Settings, Song, Span,
    placement::{Cut, Fill, Hit, Piece},
    render::{Joins, TrackLanes, Warp},
};
use item::{ItemAction, ItemId};
use slip_dsp::solve::{self, Edit, Limits, Stroke};

/// A shift smaller than this is no move, s.
pub const NO_MOVE: f64 = 0.000_05;
/// How much of a slice plays as recorded before a delete draws it on, s.
const KEEP: f64 = 0.030;
/// The slowest a slice may be drawn on (`RequestError::RateOutOfRange`).
pub const SLOWEST: f64 = 0.1;
/// The fades a stretch taken out leaves at its ends, s (old `DRUMS_REMOVE`).
const REMOVE_FADE: f64 = 0.002;

/// What a cut starts from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Base {
    /// The edit as it plays now: what isn't asked stays where it plays.
    Now,
    /// The recording: every earlier edit cleared.
    Recorded,
}

/// New item ids: after every id the song has.
#[derive(Debug)]
pub struct Ids(u64);

impl Ids {
    #[must_use]
    pub fn of(song: &Song) -> Ids {
        Ids(song.items.all().iter().map(|i| i.id.0).max().map_or(1, |m| m + 1))
    }

    pub fn take(&mut self) -> ItemId {
        let id = ItemId(self.0);
        self.0 += 1;
        id
    }
}

/// Every event of the group that plays, as the solve reads them.
#[must_use]
pub fn strokes(song: &Song, group: &EditGroup, base: Base) -> Vec<Stroke> {
    let playing = song.playing(group);
    group
        .events
        .iter()
        .filter_map(|e| {
            let now = match base {
                Base::Now => playing.plays(e)?,
                Base::Recorded => e.at,
            };
            Some(Stroke {
                id: e.id.0.clone(),
                class: e.class.0.clone(),
                now,
                recorded: e.at,
                peak_db: e.peak_db,
                pair_with: e.ride.as_ref().map(|r| r.leader.0.clone()),
            })
        })
        .collect()
}

/// The tracks of the group with lanes set up.
fn cut_tracks(group: &EditGroup) -> Vec<(&GroupTrack, EditLanes)> {
    group.tracks.iter().filter_map(|t| Some((t, t.lanes?))).collect()
}

/// The stretch every track's lanes cover, together.
fn whole(song: &Song, tracks: &[(&GroupTrack, EditLanes)]) -> Option<(f64, f64)> {
    tracks
        .iter()
        .flat_map(|(t, lanes)| {
            song.on_lane(t.track, Some(lanes.source))
                .into_iter()
                .chain(song.on_lane(t.track, Some(lanes.edit)))
        })
        .map(|i| (i.position, i.end()))
        .reduce(|(a, b), (c, d)| (a.min(c), b.max(d)))
}

/// How many times an edit's conflicts are gone through: a pair settled can
/// meet the next.
const SETTLING: usize = 8;

/// Played further apart than this, s, two strokes are no loose unison: one
/// was sent to the wrong place, which is for whoever asked to say.
const LOOSE: f64 = 0.120;

/// Recorded nearer than this, s, two strokes can't be cut apart: every mic
/// has both in one slice, and the second's attack would sound twice.
const INSEPARABLE: f64 = 0.025;

/// Moved apart (or nearer) by less than this, s, a pair is as played.
const AS_PLAYED: f64 = 0.003;

/// `edit` with what can't be done for the pairs it asks too much of
/// settled: two strokes sent to one place, or past each other, or pulled
/// apart where no cut fits between them, keep the distance they were
/// played at, the lesser of the two riding the other. With what was
/// settled, to say.
#[must_use]
pub fn settled(song: &Song, group: &EditGroup, settings: &Settings, mut edit: Edit, base: Base) -> (Edit, Vec<String>) {
    let strokes = strokes(song, group, base);
    let of = |id: &str| strokes.iter().find(|s| s.id == id);
    let mut notes = Vec::new();
    for _ in 0..SETTLING {
        let solution = solve::solve(&strokes, &edit, limits(settings));
        let refused = solution.conflicts.iter().filter_map(|c| match c.ids.as_slice() {
            [a, b, ..] => Some((of(a)?, of(b)?)),
            _ => None,
        });
        let mut changed = false;
        let pulled = split(&solution);
        let pulled = pulled.iter().filter_map(|(a, b)| Some((of(a)?, of(b)?)));
        for (a, b) in refused.chain(pulled) {
            if (a.now - b.now).abs() > LOOSE {
                continue;
            }
            // The lead class leads, then the louder.
            let rank = |s: &Stroke| (settings.lead.as_ref().is_some_and(|c| c.0 == s.class), s.peak_db);
            let (lead, rider) = if rank(b) > rank(a) { (b, a) } else { (a, b) };
            // Whole groups are joined, first stroke to first, so a chain
            // never comes back round on itself.
            let (first, second) = (led_by(&strokes, &edit, &lead.id), led_by(&strokes, &edit, &rider.id));
            if first == second {
                continue;
            }
            edit.targets.remove(&second);
            edit.rides.insert(second, first);
            notes.push(format!(
                "{} kept {:.0} ms from {}, as played: one line for both",
                rider.id,
                (rider.now - lead.now) * 1000.0,
                lead.id
            ));
            changed = true;
        }
        if !changed {
            break;
        }
    }
    (edit, notes)
}

/// The strokes, by id, that `solution` pulls apart and that were recorded
/// too near each other for a cut between them.
fn split(solution: &solve::Solution) -> Vec<(String, String)> {
    let shift = |m: &solve::Moment| m.lands() - m.recorded;
    let stroke = |k: Option<&usize>| solution.strokes.get(*k?);
    let mut kept: Vec<&solve::Moment> = solution.moments.iter().filter(|m| !m.deleted).collect();
    kept.sort_by(|a, b| a.recorded.total_cmp(&b.recorded));
    kept.windows(2)
        .filter(|w| (shift(w[1]) - shift(w[0])).abs() > AS_PLAYED)
        .filter_map(|w| Some((stroke(w[0].hits.last())?, stroke(w[1].hits.first())?)))
        .filter(|(a, b)| b.recorded - a.recorded < INSEPARABLE)
        .map(|(a, b)| (a.id.clone(), b.id.clone()))
        .collect()
}

/// The track every other keeps in phase with where it is drawn out: one
/// that hears the whole kit (it is no one drum's), else the reference.
fn guide<'t>(tracks: &'t [(&'t GroupTrack, EditLanes)]) -> Option<&'t (&'t GroupTrack, EditLanes)> {
    if tracks.len() < 2 {
        return None;
    }
    let hears_all = |t: &GroupTrack| !t.key && t.classes.iter().all(|c| c.0 == "Other");
    tracks
        .iter()
        .find(|(t, _)| hears_all(t))
        .or_else(|| tracks.iter().find(|(t, _)| t.reference))
        .or(tracks.first())
}

/// The stroke that leads `id`: what it rides, followed to the end.
fn led_by(strokes: &[Stroke], edit: &Edit, id: &str) -> String {
    let mut seen = BTreeSet::from([id]);
    let mut at = id;
    while let Some(next) = edit.rides.get(at).map(String::as_str).or_else(|| {
        let stroke = strokes.iter().find(|s| s.id == at)?;
        let main = strokes.iter().find(|s| Some(&s.id) == stroke.pair_with.as_ref())?;
        (main.peak_db >= stroke.peak_db).then_some(main.id.as_str())
    }) {
        if !seen.insert(next) {
            break;
        }
        at = next;
    }
    at.to_owned()
}

/// How near two moments may be cut with these settings.
fn limits(settings: &Settings) -> Limits {
    let (lead, xfade) = (settings.lead_ms / 1000.0, settings.xfade_ms / 1000.0);
    Limits {
        apart: lead + xfade + 0.002,
        guard: Cut::default().guard + xfade,
        ..Limits::drums()
    }
}

/// What `edit` comes to on the group's edit lanes.
///
/// # Errors
///
/// The solve's conflicts; a delete that would draw a slice slower than
/// a tenth of its speed.
pub fn cut(
    song: &Song,
    group: &EditGroup,
    settings: &Settings,
    edit: &Edit,
    base: Base,
    ids: &mut Ids,
) -> Result<EditOutcome, RequestError> {
    cut_with(song, group, settings, edit, base, false, ids)
}

/// [`cut`], each gap a move leaves drawn from the slice before when
/// `stretching` (the slices either side stretched, `EditRequest::Stretch`),
/// else filled (the placement's gap fill).
pub fn cut_with(
    song: &Song,
    group: &EditGroup,
    settings: &Settings,
    edit: &Edit,
    base: Base,
    stretching: bool,
    ids: &mut Ids,
) -> Result<EditOutcome, RequestError> {
    let lead = settings.lead_ms / 1000.0;
    let xfade = settings.xfade_ms / 1000.0;
    let cutting = Cut { lead, ..Cut::default() };
    let strokes = strokes(song, group, base);
    let solution = solve::solve(&strokes, edit, limits(settings));
    let mut report = Report {
        events: strokes.len() as u32,
        moved: solution.moved() as u32,
        ..Report::default()
    };
    if !solution.conflicts.is_empty() {
        return Err(RequestError::Conflicts {
            conflicts: solution
                .conflicts
                .iter()
                .map(|c| format!("{} at {:.3} s ({}): {}", c.kind, c.at, c.ids.join(", "), c.why))
                .collect(),
        });
    }
    if !solution.unknown.is_empty() {
        report
            .notes
            .push(format!("not playing, left alone: {}", solution.unknown.join(", ")));
    }
    let tracks = cut_tracks(group);
    let moves = solution.moments.iter().any(|m| m.deleted || m.by.abs() > NO_MOVE);
    let Some(span) = whole(song, &tracks).filter(|_| moves || base == Base::Recorded) else {
        return Ok(EditOutcome {
            report,
            ..EditOutcome::default()
        });
    };
    let mut hits: Vec<Hit> = solution
        .moments
        .iter()
        .filter(|m| !m.deleted)
        // Every stroke of a moment, so that each one's attack is kept
        // whole, not the first's alone.
        .flat_map(|m| {
            let shift = m.now - m.recorded + m.by;
            m.hits
                .iter()
                .filter_map(|k| solution.strokes.get(*k))
                .map(move |s| Hit { at: s.recorded, shift })
        })
        .collect();
    hits.sort_by(|a, b| a.at.total_cmp(&b.at));
    let unmarked = unmarked(&strokes, edit, &solution, &hits, lead);
    hits.extend(unmarked);
    hits.sort_by(|a, b| a.at.total_cmp(&b.at));
    hits.dedup_by(|a, b| (a.at - b.at).abs() < 1e-6);
    let reference = tracks.iter().find(|(t, _)| t.reference).or(tracks.first());
    let takes = reference.map_or_else(Vec::new, |(t, lanes)| {
        slicing_dsp::takes::takes_of(&song.on_lane(t.track, Some(lanes.source)))
    });
    let fill = Fill {
        crossfade: xfade,
        stretch_only: stretching,
        ..Fill::default()
    };
    let placed = placement_dsp::placement::place_filled(&hits, span, cutting, (None, None), (&takes, fill));
    let mut pieces = placed.pieces;
    // What goes: deleted now, and (on top of what plays now) what an
    // earlier edit took out, which stays out.
    let mut gone: Vec<f64> = solution.moments.iter().filter(|m| m.deleted).map(|m| m.recorded).collect();
    if base == Base::Now {
        let removed: BTreeSet<&str> = edit.remove.iter().map(String::as_str).collect();
        let playing = song.playing(group);
        gone.extend(
            group
                .events
                .iter()
                .filter(|e| !removed.contains(e.id.0.as_str()) && playing.plays(e).is_none())
                .map(|e| e.at),
        );
    }
    gone.sort_by(f64::total_cmp);
    for recorded in gone {
        pieces = without(pieces, recorded, &hits, lead, xfade)?;
    }
    let joins = Joins { crossfade: xfade };
    let guide = guide(&tracks).map_or_else(Vec::new, |(track, lanes)| song.on_lane(track.track, Some(lanes.source)));
    let mut items = Vec::new();
    for (track, lanes) in &tracks {
        let lanes = TrackLanes {
            track: track.track,
            edit_lane: lanes.edit,
            edit: song.on_lane(track.track, Some(lanes.edit)),
            source: song.on_lane(track.track, Some(lanes.source)),
            guide: guide.clone(),
        };
        items.extend(slicing_dsp::render::render(&lanes, &pieces, span, joins, &mut || ids.take()));
    }
    report.pieces = pieces.len() as u32;
    report.rates = pieces
        .iter()
        .map(|p| Warp::of(p).map_or(1.0, |w| w.rate))
        .fold(None, |r: Option<(f64, f64)>, rate| {
            Some(r.map_or((rate, rate), |(lo, hi)| (lo.min(rate), hi.max(rate))))
        });
    Ok(EditOutcome {
        items,
        report,
        ..EditOutcome::default()
    })
}

/// The strokes with no cut of their own (their marker removed: a false
/// double) as hits all the same: their attack is in the recording, and a
/// slice reaching back over it would sound it twice. Each goes with the
/// slice it sounds in: the one before it, or the one after when it is
/// inside that one's `lead`.
fn unmarked(strokes: &[Stroke], edit: &Edit, solution: &solve::Solution, hits: &[Hit], lead: f64) -> Vec<Hit> {
    let deleted = |at: f64| {
        let before = solution
            .moments
            .iter()
            .filter(|m| m.recorded <= at)
            .max_by(|a, b| a.recorded.total_cmp(&b.recorded));
        before.is_some_and(|m| m.deleted)
    };
    strokes
        .iter()
        .filter(|s| edit.remove.contains(&s.id) && !deleted(s.recorded))
        .filter_map(|s| {
            let after = hits.partition_point(|h| h.at <= s.recorded);
            let next = hits.get(after).filter(|h| h.at - s.recorded <= lead);
            let with = next.or_else(|| hits.get(after.checked_sub(1)?))?;
            Some(Hit {
                at: s.recorded,
                shift: with.shift,
            })
        })
        .collect()
}

/// `pieces` with the stroke recorded at `recorded` taken out: its slice
/// gone, the slice before drawn on to where the next attack's piece
/// starts.
fn without(mut pieces: Vec<Piece>, recorded: f64, hits: &[Hit], lead: f64, xfade: f64) -> Result<Vec<Piece>, RequestError> {
    let Some(k) = pieces
        .iter()
        .position(|p| p.start - p.shift <= recorded && recorded < p.end - p.shift)
    else {
        return Ok(pieces);
    };
    let p = pieces[k];
    let attack = recorded + p.shift - lead;
    // Where the next attack in this piece starts (or its end).
    let next = hits
        .iter()
        .map(|h| h.at + p.shift - lead)
        .find(|t| *t > attack + 1e-6 && *t < p.end - 1e-6)
        .unwrap_or(p.end);
    // Drawn from just past the attack before the deleted one (its body
    // plays as recorded), never from further back: a piece that moves
    // nothing runs over many strokes.
    let draw = |before: Piece, from_attack: f64, to: f64| -> Result<Piece, RequestError> {
        let prior = hits
            .iter()
            .map(|h| h.at + before.shift)
            .rfind(|t| *t >= before.start - 1e-6 && *t < from_attack - 1e-6)
            .map_or(before.start, |t| t + KEEP);
        let from = prior.max(before.start).min(from_attack - 0.001);
        let rate = (from_attack - from) / (to - from);
        if rate < SLOWEST {
            return Err(RequestError::RateOutOfRange { rate });
        }
        Ok(Piece {
            end: from_attack,
            drawn_to: Some(to),
            drawn_from: Some(from),
            ..before
        })
    };
    if attack <= p.start + 1e-6 {
        // The slice is the deleted stroke's own: the one before plays on.
        let Some(before) = k.checked_sub(1).map(|b| pieces[b]) else {
            pieces.remove(k);
            return Ok(pieces);
        };
        pieces[k - 1] = draw(before, before.end, next)?;
        if next < p.end - 1e-6 {
            pieces[k] = Piece {
                start: next,
                crossfade: Some(xfade),
                ..p
            };
        } else {
            pieces.remove(k);
        }
        return Ok(pieces);
    }
    let drawn = draw(p, attack, next)?;
    if next < p.end - 1e-6 {
        let after = Piece {
            start: next,
            crossfade: Some(xfade),
            ..p
        };
        pieces.splice(k..=k, [drawn, after]);
    } else {
        pieces[k] = Piece {
            drawn_to: Some(p.end),
            ..drawn
        };
    }
    Ok(pieces)
}

/// Each track's edit lane over `spans` made what its source lane is there.
#[must_use]
pub fn revert(song: &Song, group: &EditGroup, spans: &[Span], xfade: f64, ids: &mut Ids) -> Vec<ItemAction> {
    let mut items = Vec::new();
    for (track, lanes) in cut_tracks(group) {
        // Each stretch against the lane as the ones before left it.
        let mut edit = song.on_lane(track.track, Some(lanes.edit));
        let source = song.on_lane(track.track, Some(lanes.source));
        for span in spans {
            let restored = slicing_dsp::revert::restore(&edit, &source, lanes.edit, (span.from, span.to), xfade, &mut || ids.take());
            let mut lane = item::Items::from_items(edit.clone());
            for action in &restored.actions {
                lane = lane.apply(action).unwrap_or(lane);
            }
            edit = lane.all().to_vec();
            edit.sort_by(|a, b| a.position.total_cmp(&b.position));
            items.extend(restored.actions);
        }
    }
    items
}

/// The gaps the edit left inside `spans` (anywhere, when none) filled on
/// every track, and how many: not the recording's own stops.
#[must_use]
pub fn fill_gaps(song: &Song, group: &EditGroup, spans: &[Span], ids: &mut Ids) -> (Vec<ItemAction>, usize) {
    let tracks = cut_tracks(group);
    let edit: Vec<Vec<item::Item>> = tracks.iter().map(|(t, lanes)| song.on_lane(t.track, Some(lanes.edit))).collect();
    let source: Vec<Vec<item::Item>> = tracks.iter().map(|(t, lanes)| song.on_lane(t.track, Some(lanes.source))).collect();
    let mics: Vec<&[item::Item]> = edit.iter().map(Vec::as_slice).collect();
    let recorded = |(from, to): (f64, f64)| {
        source.iter().any(|items| {
            let sounds = |at: f64| items.iter().any(|i| i.position <= at && at < i.end());
            sounds(from) || sounds((from + to) / 2.0) || sounds(to)
        })
    };
    let everywhere = [Span {
        from: f64::NEG_INFINITY,
        to: f64::INFINITY,
    }];
    let mut gaps: Vec<(f64, f64)> = if spans.is_empty() { &everywhere[..] } else { spans }
        .iter()
        .flat_map(|span| slicing_dsp::seams::gaps(&mics, (span.from, span.to)))
        .filter(|gap| recorded(*gap))
        .collect();
    gaps.sort_by(|a, b| a.0.total_cmp(&b.0));
    gaps.dedup();
    let playing = song.playing(group);
    let mut hits: Vec<f64> = group.events.iter().filter_map(|event| playing.plays(event)).collect();
    hits.sort_by(f64::total_cmp);
    let leads = guide(&tracks)
        .and_then(|(lead, _)| tracks.iter().position(|(t, _)| t.track == lead.track))
        .unwrap_or(0);
    (
        slicing_dsp::seams::filled(&mics, &hits, &gaps, leads, &mut || ids.take()),
        gaps.len(),
    )
}

/// `span` taken out of some tracks' edit lanes (all the group's when
/// none): cut at both ends, the ends faded over 2 ms.
#[must_use]
pub fn remove_span(song: &Song, group: &EditGroup, span: Span, only: &[track::TrackId], ids: &mut Ids) -> Vec<ItemAction> {
    let mut out = Vec::new();
    for (track, lanes) in cut_tracks(group)
        .into_iter()
        .filter(|(t, _)| only.is_empty() || only.contains(&t.track))
    {
        for item in song.on_lane(track.track, Some(lanes.edit)) {
            let (at, till) = (item.position, item.end());
            if till <= span.from || at >= span.to {
                continue;
            }
            let (head, tail) = (at < span.from, till > span.to);
            match (head, tail) {
                (false, false) => out.push(ItemAction::RemoveItem { id: item.id }),
                (true, false) => out.extend(slicing_dsp::items::trimmed(&item, at, span.from, item.fade_in.seconds, REMOVE_FADE)),
                (false, true) => out.extend(slicing_dsp::items::trimmed(
                    &item,
                    span.to,
                    till,
                    REMOVE_FADE,
                    item.fade_out.seconds,
                )),
                (true, true) => {
                    out.push(slicing_dsp::items::part(
                        &item,
                        span.to,
                        till,
                        REMOVE_FADE,
                        item.fade_out.seconds,
                        &mut || ids.take(),
                    ));
                    out.extend(slicing_dsp::items::trimmed(&item, at, span.from, item.fade_in.seconds, REMOVE_FADE));
                }
            }
        }
    }
    out
}

/// Every track of the group given a source lane (the comp that plays,
/// or a new lane holding what it has) and an edit lane holding a copy of
/// it, playing; with `reset`, a group already set up has its source
/// copied onto its edit lane again (old `DRUMS_EDIT_LANES`).
#[must_use]
pub fn set_up_lanes(song: &Song, group: &EditGroup, reset: bool, ids: &mut Ids) -> EditOutcome {
    let mut out = EditOutcome::default();
    for track in &group.tracks {
        let copy_onto = |lane: LaneId, from: &[item::Item], ids: &mut Ids| -> Vec<ItemAction> {
            from.iter()
                .map(|source| {
                    let mut copy = source.clone();
                    copy.id = ids.take();
                    copy.lane = Some(lane);
                    ItemAction::AddItem { item: copy }
                })
                .collect()
        };
        if let Some(lanes) = track.lanes {
            if reset {
                out.items.extend(
                    song.on_lane(track.track, Some(lanes.edit))
                        .iter()
                        .map(|i| ItemAction::RemoveItem { id: i.id }),
                );
                out.items
                    .extend(copy_onto(lanes.edit, &song.on_lane(track.track, Some(lanes.source)), ids));
            }
            continue;
        }
        let comping = song.lanes.get(&track.track);
        let existing: Vec<LaneId> = comping.map_or_else(Vec::new, |c| c.lanes().iter().map(|l| l.id).collect());
        let mut next = existing.iter().map(|l| l.0).max().map_or(1, |m| m + 1);
        let mut fresh = |name: &str, out: &mut EditOutcome| {
            let id = LaneId(next);
            next += 1;
            out.comping.push((
                track.track,
                CompingAction::AddLane {
                    lane: Lane::new(id, name),
                    at: None,
                },
            ));
            id
        };
        // A comp that plays is laid out on a lane of its own to cut from.
        let mut comped = None;
        let source = match (existing.first(), comping.and_then(comping::Comping::active)) {
            (_, Some(Choice::Lane(playing))) => playing,
            (Some(_), Some(Choice::Comp(_))) => {
                let lane = fresh("Source", &mut out);
                let audio = song.items.on(track.track).filter(|i| i.kind == audio_item::KIND);
                let laid = comping.map_or_else(Vec::new, |c| audio_item::comp::flatten(audio, c, |_| None, lane, || ids.take()));
                out.items.extend(laid.iter().cloned().map(|item| ItemAction::AddItem { item }));
                comped = Some(laid);
                lane
            }
            (Some(first), _) => *first,
            (None, _) => {
                let lane = fresh("Source", &mut out);
                out.items
                    .extend(song.on_lane(track.track, None).iter().map(|i| ItemAction::SetItemLane {
                        id: i.id,
                        lane: Some(lane),
                    }));
                lane
            }
        };
        let mut held = if let Some(laid) = comped {
            laid
        } else if existing.is_empty() {
            song.on_lane(track.track, None)
                .into_iter()
                .map(|mut i| {
                    i.lane = Some(source);
                    i
                })
                .collect()
        } else {
            song.on_lane(track.track, Some(source))
        };
        // Items in no lane sound whatever lane plays: they are cut with the
        // rest, or they would stay behind when it moves.
        if !existing.is_empty() {
            for mut loose in song.on_lane(track.track, None) {
                out.items.push(ItemAction::SetItemLane {
                    id: loose.id,
                    lane: Some(source),
                });
                loose.lane = Some(source);
                held.push(loose);
            }
            held.sort_by(|a, b| a.position.total_cmp(&b.position));
        }
        let edit = fresh("Edit", &mut out);
        out.items.extend(copy_onto(edit, &held, ids));
        out.comping.push((track.track, CompingAction::PlayLane { lane: edit }));
        out.editing.push(EditingAction::SetTrackLanes {
            id: group.id,
            track: track.track,
            lanes: Some(EditLanes { source, edit }),
        });
    }
    out
}
