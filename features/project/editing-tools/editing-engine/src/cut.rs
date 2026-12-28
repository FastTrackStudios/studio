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
//!    ordinary item actions. On top of what plays now, only where they
//!    differ from the pieces that play it: a slice muted, faded, filled or
//!    taken out by hand elsewhere stays as the hand left it.
//!
//! Also here: a stretch put back as recorded, a stretch taken out, and a
//! group's lanes set up.

use std::collections::{BTreeMap, BTreeSet};

use comping::{Choice, CompingAction, Lane, LaneId};
use editing::{
    EditGroup, EditLanes, EditOutcome, EditingAction, GroupTrack, Report, RequestError, Settings, Song, Span,
    placement::{Cut, Fill, Hit, Piece},
    render::{Joins, TrackLanes, Warp},
    service::source_of,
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
    collect_strokes(song, group, base, |_| {})
}

/// All passes of a quantise use the same reading of the original
/// performance. The final edit decides which missing strokes to preserve.
pub(crate) struct Performance<'a> {
    base: Base,
    pub strokes: Vec<Stroke>,
    missing: Vec<&'a editing::Event>,
}

pub(crate) fn performance<'a>(song: &Song, group: &'a EditGroup, base: Base) -> Performance<'a> {
    let mut missing = Vec::new();
    let strokes = collect_strokes(song, group, base, |event| missing.push(event));
    Performance { base, strokes, missing }
}

#[cfg(test)]
std::thread_local! {
    pub(crate) static STROKE_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn collect_strokes<'a>(song: &Song, group: &'a EditGroup, base: Base, mut missing: impl FnMut(&'a editing::Event)) -> Vec<Stroke> {
    #[cfg(test)]
    STROKE_READS.set(STROKE_READS.get() + 1);
    let playing = (base == Base::Now).then(|| song.playing(group));
    group
        .events
        .iter()
        .filter_map(|e| {
            let now = match &playing {
                Some(playing) => playing.plays(e).or_else(|| {
                    missing(e);
                    None
                })?,
                None => e.at,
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

/// The slices of an edit lane that lay the recording out: all but a copy, a
/// stretch of recording that a slice before it plays already (one pasted
/// past the end, say), which no cut is to lay over.
fn laying(lanes: &TrackLanes) -> impl Iterator<Item = &item::Item> {
    // A pasted slice only matters to the span if it extends the source.
    let end = lanes.source.iter().map(item::Item::end).fold(0.0, f64::max);
    let further = lanes.edit.iter().any(|item| item.end() > end);
    let mut played: BTreeMap<&str, Vec<(f64, f64)>> = BTreeMap::new();
    lanes.edit.iter().filter(move |&slice| {
        if !further {
            return true;
        }
        let Some(file) = source_of(slice) else { return true };
        let (a, b) = (slice.content_time(slice.position), slice.content_time(slice.end()));
        let (from, to) = (a.min(b), a.max(b));
        let before = played.entry(file).or_default();
        let again: f64 = before.iter().map(|(a, b)| (b.min(to) - a.max(from)).max(0.0)).sum();
        before.push((from, to));
        again <= (to - from) / 2.0
    })
}

/// The stretch every track's lanes cover, together, copies aside.
fn whole(lanes: &[TrackLanes]) -> Option<(f64, f64)> {
    lanes
        .iter()
        .flat_map(|lane| lane.source.iter().chain(laying(lane)))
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
/// played at, the lesser of the two riding the other; one of `staying` is
/// never the one that gives way. With what was settled, to say.
#[must_use]
pub fn settled(
    song: &Song,
    group: &EditGroup,
    settings: &Settings,
    edit: Edit,
    base: Base,
    staying: &BTreeSet<String>,
    fallback: &BTreeMap<String, f64>,
) -> (Edit, Vec<String>) {
    let strokes = strokes(song, group, base);
    settle_strokes(&strokes, settings, edit, staying, fallback)
}

pub(crate) fn settle_strokes(
    strokes: &[Stroke],
    settings: &Settings,
    mut edit: Edit,
    staying: &BTreeSet<String>,
    fallback: &BTreeMap<String, f64>,
) -> (Edit, Vec<String>) {
    let of = |id: &str| strokes.iter().find(|s| s.id == id);
    let mut notes = Vec::new();
    for _ in 0..SETTLING {
        let solution = solve::solve(strokes, &edit, limits(settings));
        let refused = solution.conflicts.iter().filter_map(|c| match c.ids.as_slice() {
            [a, b, ..] => Some((of(a)?, of(b)?)),
            _ => None,
        });
        let mut changed = false;
        let pulled = split(&solution);
        let pulled = pulled.iter().filter_map(|(a, b)| Some((of(a)?, of(b)?)));
        for (a, b) in refused.chain(pulled) {
            if (a.now - b.now).abs() > LOOSE {
                for stroke in [a, b] {
                    let head = led_by(strokes, &edit, &stroke.id);
                    if let Some(&planned) = fallback.get(&head)
                        && let Some(line) = edit.targets.get_mut(&head)
                        && *line != planned
                    {
                        *line = planned;
                        notes.push(format!(
                            "{head} kept its planned line: following the reference would reverse strokes"
                        ));
                        changed = true;
                    }
                }
                continue;
            }
            // Whole groups are joined, first stroke to first, so a chain
            // never comes back round on itself.
            let heads = [a, b].map(|s| led_by(strokes, &edit, &s.id));
            // One that stays leads, then the lead class, then the louder.
            let rank = |s: &Stroke, head: &String| {
                (
                    staying.contains(head),
                    settings.lead.as_ref().is_some_and(|c| c.0 == s.class),
                    s.peak_db,
                )
            };
            let [of_a, of_b] = heads;
            let (lead, first, rider, second) = if rank(b, &of_b) > rank(a, &of_a) {
                (b, of_b, a, of_a)
            } else {
                (a, of_a, b, of_b)
            };
            if first == second || staying.contains(&second) {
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
fn guide(tracks: &[(&GroupTrack, EditLanes)]) -> Option<usize> {
    if tracks.len() < 2 {
        return None;
    }
    let hears_all = |t: &GroupTrack| !t.key && t.classes.iter().all(|c| c.0 == "Other");
    tracks
        .iter()
        .position(|(t, _)| hears_all(t))
        .or_else(|| tracks.iter().position(|(t, _)| t.reference))
        .or(Some(0))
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
    cut_performance(song, group, settings, edit, performance(song, group, base), stretching, ids)
}

pub(crate) fn cut_performance(
    song: &Song,
    group: &EditGroup,
    settings: &Settings,
    edit: &Edit,
    performance: Performance<'_>,
    stretching: bool,
    ids: &mut Ids,
) -> Result<EditOutcome, RequestError> {
    let Performance { base, strokes, missing } = performance;
    // The span, guide, missing hits and render all use these same
    // time-ordered lanes. Read them once, in group order.
    let tracks = cut_tracks(group);
    let mut lanes = Vec::with_capacity(tracks.len());
    for (track, pair) in &tracks {
        let source = song.on_lane(track.track, Some(pair.source));
        crate::judge::forwards(track.track, &source)?;
        lanes.push(TrackLanes {
            track: track.track,
            edit_lane: pair.edit,
            edit: song.on_lane(track.track, Some(pair.edit)),
            source,
            guide: Vec::new(),
            ridden: BTreeSet::new(),
        });
    }
    let lead = settings.lead_ms / 1000.0;
    let xfade = settings.xfade_ms / 1000.0;
    let cutting = Cut { lead, ..Cut::default() };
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
    let moves = solution.moments.iter().any(|m| m.deleted || m.by.abs() > NO_MOVE);
    let Some(span) = whole(&lanes).filter(|_| moves || base == Base::Recorded) else {
        return Ok(EditOutcome {
            report,
            ..EditOutcome::default()
        });
    };
    let sorted = |mut hits: Vec<Hit>| {
        hits.sort_by(|a, b| a.at.total_cmp(&b.at));
        hits.dedup_by(|a, b| (a.at - b.at).abs() < 1e-6);
        hits
    };
    let hit = |m: &solve::Moment, by: f64| -> Vec<Hit> {
        let shift = m.now - m.recorded + by;
        // Every stroke of a moment, so that each one's attack is kept
        // whole, not the first's alone.
        let strokes = m.hits.iter().filter_map(|k| solution.strokes.get(*k));
        strokes.map(|s| Hit { at: s.recorded, shift }).collect()
    };
    let mut hits: Vec<Hit> = solution.moments.iter().filter(|m| !m.deleted).flat_map(|m| hit(m, m.by)).collect();
    hits.sort_by(|a, b| a.at.total_cmp(&b.at));
    let unmarked = unmarked(&strokes, edit, &solution, &hits, lead);
    hits.extend(unmarked);
    let hits = sorted(hits);
    // The same, as they play before the edit.
    let hits_now = sorted(
        solution
            .moments
            .iter()
            .flat_map(|m| hit(m, 0.0))
            .chain(strokes.iter().filter(|s| edit.remove.contains(&s.id)).map(|s| Hit {
                at: s.recorded,
                shift: s.now - s.recorded,
            }))
            .collect(),
    );
    let reference = tracks.iter().position(|(track, _)| track.reference).unwrap_or(0);
    let mut takes = slicing_dsp::takes::takes_of(&lanes[reference].source);
    // The last stroke rings for as long as any mic holds it.
    if let Some(last) = takes.iter_mut().max_by(|a, b| a.to.total_cmp(&b.to)) {
        last.to = lanes
            .iter()
            .flat_map(|lane| &lane.source)
            .map(item::Item::end)
            .fold(last.to, f64::max);
    }
    let fill = Fill {
        crossfade: xfade,
        stretch_only: stretching,
        ..Fill::default()
    };
    let lay = |hits: &[Hit]| placement_dsp::placement::place_filled(hits, span, cutting, (None, None), (&takes, fill)).pieces;
    let mut pieces = lay(&hits);
    // What plays now, for the edit to change only what it moves.
    let mut now = lay(&hits_now);
    // What goes: deleted now, and (on top of what plays now) what an
    // earlier edit deleted, which stays out.
    let mut gone: Vec<(f64, bool)> = solution.moments.iter().filter(|m| m.deleted).map(|m| (m.recorded, false)).collect();
    let missing = missing
        .into_iter()
        .filter(|e| !edit.remove.contains(&e.id.0))
        .map(|e| e.at)
        .collect();
    let silenced = silenced(missing, &lanes, &hits_now);
    gone.extend(silenced.deleted.iter().map(|at| (*at, true)));
    gone.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut refused: Vec<(f64, RequestError)> = Vec::new();
    for (recorded, before) in gone {
        if before && let Ok(drawn) = without(now.clone(), recorded, &hits_now, lead, xfade) {
            now = drawn;
        }
        match without(pieces.clone(), recorded, &hits, lead, xfade) {
            Ok(drawn) => pieces = drawn,
            Err(why) if before => refused.push((recorded + shift_at(&hits_now, recorded), why)),
            Err(why) => return Err(why),
        }
    }
    // An earlier delete that can't be drawn again matters only where this
    // edit cuts.
    if !refused.is_empty() {
        let changed = slicing_dsp::render::changed(&now, &pieces, xfade);
        let cut_here = |at: f64| changed.iter().any(|(from, to)| *from <= at && at < *to);
        if let Some((_, why)) = refused.into_iter().find(|(at, _)| cut_here(*at)) {
            return Err(why);
        }
    }
    let joins = Joins { crossfade: xfade };
    let guide = guide(&tracks).map(|index| lanes[index].source.clone()).unwrap_or_default();
    for lane in &mut lanes {
        lane.guide.clone_from(&guide);
        lane.ridden.clone_from(&song.ridden);
    }
    let mut items = Vec::new();
    // What a hand laid over strokes of the kit stays, on every mic.
    let mut kept: Vec<(f64, f64)> = Vec::new();
    if !silenced.replaced.is_empty() {
        let by_hand = lanes
            .iter()
            .flat_map(|lanes| slicing_dsp::render::laid_by_hand(lanes, &now, span, joins));
        kept.extend(by_hand.filter(|(from, to)| silenced.replaced.iter().any(|at| from <= at && at < to)));
        make_room(&mut kept, &hits_now, &hits, lead, xfade);
        report.notes.extend(left_by_hand(&kept));
    }
    for lanes in &lanes {
        let new_id = &mut || ids.take();
        items.extend(match base {
            Base::Now => slicing_dsp::render::render_changed(lanes, &now, &pieces, span, joins, &kept, new_id),
            Base::Recorded => slicing_dsp::render::render(lanes, &pieces, span, joins, new_id),
        });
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

/// `kept` short of the strokes beside them that go into them (played as
/// `was`, then as `now`): those keep their attacks.
fn make_room(kept: &mut Vec<(f64, f64)>, was: &[Hit], now: &[Hit], lead: f64, crossfade: f64) {
    for hit in now {
        let near = was.partition_point(|h| h.at < hit.at - 1e-6);
        let Some(before) = was.get(near).filter(|h| (h.at - hit.at).abs() < 1e-5) else {
            continue;
        };
        let (from, to) = (before.at + before.shift, hit.at + hit.shift);
        for (start, end) in kept.iter_mut() {
            if from < *start + lead {
                *start = start.max(to + INSEPARABLE);
            } else if from - lead >= *end - crossfade - 1e-3 {
                *end = end.min(to - lead - crossfade);
            }
        }
    }
    kept.retain(|(start, end)| end > start);
}

/// What is said of the stretches `kept` as a hand laid them: once each, for
/// all the mics.
fn left_by_hand(kept: &[(f64, f64)]) -> Option<String> {
    let mut places: Vec<(f64, f64)> = kept.to_vec();
    places.sort_by(|a, b| a.0.total_cmp(&b.0));
    places.dedup_by(|next, before| {
        let same = next.0 <= before.1;
        if same {
            before.1 = before.1.max(next.1);
        }
        same
    });
    let places: Vec<String> = places.iter().map(|(from, to)| format!("{from:.2} to {to:.2} s")).collect();
    (!places.is_empty()).then(|| format!("laid there by hand, left as it is: {}", places.join(", ")))
}

/// How far what was recorded at `at` plays from there: as the hit before it
/// does (the first, before any). `hits` by `at`.
fn shift_at(hits: &[Hit], at: f64) -> f64 {
    let after = hits.partition_point(|h| h.at <= at);
    hits.get(after.saturating_sub(1)).map_or(0.0, |h| h.shift)
}

/// Where the strokes that play nowhere now were recorded, or would play.
#[derive(Default)]
struct Silenced {
    /// Recorded: an earlier edit deleted them, the slice before each drawn
    /// on over it.
    deleted: Vec<f64>,
    /// On the timeline: a hand laid something else over them.
    replaced: Vec<f64>,
}

/// Which strokes play nowhere, and why. One whose stretch was taken out
/// (every track silent there) is neither: nothing is drawn over a silence a
/// hand made.
fn silenced(gone: Vec<f64>, lanes: &[TrackLanes], hits_now: &[Hit]) -> Silenced {
    /// How far what is drawn on may be from where the strokes say, s.
    const LEEWAY: f64 = 0.050;
    let mut out = Silenced::default();
    for recorded in gone {
        let at = recorded + shift_at(hits_now, recorded);
        // The strokes that play either side of it.
        let next = hits_now.partition_point(|h| h.at <= recorded);
        let beside = [next.checked_sub(1), Some(next)].map(|k| hits_now.get(k?));
        let from = beside[0].map_or(0.0, |h| h.at);
        let to = beside[1].map_or(recorded, |h| h.at);
        let (mut sounds, mut drawn_on) = (false, false);
        for TrackLanes { edit, source, .. } in lanes {
            let here: Vec<&item::Item> = edit
                .iter()
                .filter(|slice| slice.position <= at + LEEWAY && at < slice.end())
                .collect();
            let Some(slice) = here.iter().find(|slice| slice.position <= at) else {
                continue;
            };
            sounds = true;
            // The recording between the two, whichever take holds it there.
            let between = source
                .iter()
                .filter(|item| source_of(item) == source_of(slice))
                .any(|item| (item.content_time(from) - LEEWAY..item.content_time(to) + LEEWAY).contains(&slice.content_time(at)));
            // Neither of them is heard again here: that would be its beat
            // laid in over this one.
            let again = beside.iter().flatten().any(|hit| {
                let attacks = source.iter().filter(|item| item.position <= hit.at && hit.at < item.end());
                attacks.into_iter().any(|item| {
                    here.iter().any(|slice| {
                        let plays = slice.timeline_time(item.content_time(hit.at));
                        source_of(item) == source_of(slice)
                            && (slice.position..slice.end()).contains(&plays)
                            && (plays - hit.at - hit.shift).abs() > LEEWAY
                    })
                })
            });
            drawn_on |= between && !again;
        }
        if drawn_on {
            out.deleted.push(recorded);
        } else if sounds {
            out.replaced.push(at);
        }
    }
    out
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

/// Refused when a recording of the kit's plays backwards: set up before
/// that was looked at, its slices would start from the wrong places.
///
/// # Errors
///
/// Which one it is.
pub fn forwards(song: &Song, group: &EditGroup) -> Result<(), RequestError> {
    cut_tracks(group)
        .iter()
        .try_for_each(|(track, lanes)| crate::judge::forwards(track.track, &song.on_lane(track.track, Some(lanes.source))))
}

/// How long before a hit an end of a stretch may be and still mean to be at
/// it, and how much of a hit before the stretch stays out of it, seconds.
const AT_A_HIT: f64 = 0.015;
const HEAD: f64 = 0.010;

/// `span` with each end between two hits, wherever the hits play and were
/// recorded: a stretch asked for from a bar line has the hit on it whole,
/// though it was recorded before the line, and none of the one it ends at.
#[must_use]
pub fn between_hits(song: &Song, group: &EditGroup, span: Span) -> Span {
    let playing = song.playing(group);
    let hits: Vec<(f64, f64)> = group
        .events
        .iter()
        .filter_map(|event| Some((event.at, playing.plays(event)?)))
        .collect();
    let lead = group.settings.lead_ms / 1000.0;
    let seam = |at: f64| {
        let (later, earlier): (Vec<_>, Vec<_>) = hits.iter().partition(|(_, plays)| *plays >= at - AT_A_HIT);
        let before = earlier.iter().map(|(a, b)| a.max(*b) + HEAD).fold(at, f64::max);
        later.iter().map(|(a, b)| a.min(*b) - lead).fold(before, f64::min).max(0.0)
    };
    let from = seam(span.from);
    Span {
        from,
        to: seam(span.to).max(from),
    }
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
                (true, false) => out.extend(slicing_dsp::items::trimmed(
                    &item,
                    at,
                    span.from,
                    item.fade_in.seconds,
                    REMOVE_FADE,
                    &mut || ids.take(),
                )),
                (false, true) => out.extend(slicing_dsp::items::trimmed(
                    &item,
                    span.to,
                    till,
                    REMOVE_FADE,
                    item.fade_out.seconds,
                    &mut || ids.take(),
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
                    out.extend(slicing_dsp::items::trimmed(
                        &item,
                        at,
                        span.from,
                        item.fade_in.seconds,
                        REMOVE_FADE,
                        &mut || ids.take(),
                    ));
                }
            }
        }
    }
    out
}

/// How a kit is cut now, by one of its tracks (every track is cut alike).
struct AsCut {
    slices: Vec<item::Item>,
    /// What they are cut from.
    whole: Vec<item::Item>,
    /// What each mic keeps in phase with where it is drawn out.
    guide: Vec<item::Item>,
}

impl AsCut {
    fn of(song: &Song, group: &EditGroup) -> Option<AsCut> {
        let tracks = cut_tracks(group);
        let on = |track: &GroupTrack, lane| song.on_lane(track.track, Some(lane));
        // The mic that holds the most of the song says it for all: one
        // recorded for a verse knows nothing of how the rest was cut.
        let held = |whole: &[item::Item]| whole.iter().map(|i| i.length).sum::<f64>();
        let (slices, whole) = tracks
            .iter()
            .map(|(track, lanes)| (on(track, lanes.edit), on(track, lanes.source)))
            .filter(|(slices, whole)| !slices.is_empty() && !whole.is_empty())
            .reduce(|most, next| if held(&next.1) > held(&most.1) + 1e-3 { next } else { most })?;
        let guide = guide(&tracks).map_or_else(|| whole.clone(), |i| on(tracks[i].0, tracks[i].1.source));
        Some(AsCut { slices, whole, guide })
    }
}

/// Every track of the group given a source lane (the comp that plays,
/// or a new lane holding what it has) and an edit lane holding a copy of
/// it, playing (cut as the others are, where they are cut already); with `reset`, a group already set up has its source
/// copied onto its edit lane again (old `DRUMS_EDIT_LANES`).
#[must_use]
pub fn set_up_lanes(song: &Song, group: &EditGroup, reset: bool, ids: &mut Ids) -> EditOutcome {
    let mut out = EditOutcome::default();
    let cut_already = AsCut::of(song, group);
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
        // A mic that joins a kit already cut is cut as the kit is.
        match cut_already.as_ref().filter(|_| !reset) {
            Some(kit) => out.items.extend(slicing_dsp::items::alike(
                &kit.slices,
                &kit.whole,
                &held,
                edit,
                &kit.guide,
                &mut || ids.take(),
            )),
            None => out.items.extend(copy_onto(edit, &held, ids)),
        }
        out.comping.push((track.track, CompingAction::PlayLane { lane: edit }));
        out.editing.push(EditingAction::SetTrackLanes {
            id: group.id,
            track: track.track,
            lanes: Some(EditLanes { source, edit }),
        });
    }
    out
}
