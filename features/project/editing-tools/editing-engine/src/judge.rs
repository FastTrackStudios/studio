//! How an edit stands: every event against its line ([`measured`]), and
//! the places worth a listen ([`judge`]): events off their lines or moved
//! far, sound lost, doubled or silent, slices drawn, detections unsure.
//! And a request tried on a copy of the song, before and after
//! ([`preview`]). The gaps it lists are the ones [`fill_gaps`] fills.

use std::collections::{BTreeMap, BTreeSet};

use editing::{
    ClassLabel, EditGroup, EditOutcome, Event, Flag, GroupTrack, Judged, Moved, Origin, Patch, Playing, Previewed, RequestError, Settings,
    Song, Span, Spot, SpotKind, Timing, Where, ZoneKind,
};
use item::{Item, ItemAction};
use media::MediaStoreRef;
use slicing_dsp::{
    items::plays_backwards,
    seams::{self, Mic},
};
use track::TrackId;

use crate::{cut, lines::Lines, written};

/// How many places a read lists unless told.
const MOST_SPOTS: usize = 50;
/// An event this far off its line is worth a listen, ms; at the second it
/// matters as much as anything can.
const OFF: (f64, f64) = (8.0, 40.0);
/// A move this long may have gone to the line beside, as a share of the
/// grid's step.
const FAR_MOVE: f64 = 0.35;
/// A slice this much slower or faster than recorded can be heard.
const STRETCHED: f64 = 0.10;

/// One event against its line.
pub struct Measured<'g> {
    pub event: &'g Event,
    pub plays: f64,
    pub line: f64,
}

impl Measured<'_> {
    fn off_ms(&self) -> f64 {
        (self.plays - self.line) * 1000.0
    }
}

/// What is judged, and against which lines.
pub struct Against<'a> {
    pub place: &'a Where,
    pub settings: &'a Settings,
    pub lines: &'a Lines,
}

impl Against<'_> {
    fn spans(&self, song: &Song) -> Result<Vec<Span>, RequestError> {
        if self.place.is_everywhere() {
            Ok(vec![Span {
                from: f64::NEG_INFINITY,
                to: f64::INFINITY,
            }])
        } else {
            song.spans(self.place)
        }
    }
}

/// Every event that plays and moves on its own, with its line: a protected
/// stretch and one ridden by another left out.
///
/// # Errors
///
/// A section the song hasn't.
pub fn measured<'g>(
    song: &Song,
    group: &'g EditGroup,
    playing: &Playing,
    against: &Against<'_>,
) -> Result<Vec<Measured<'g>>, RequestError> {
    let spans = against.spans(song)?;
    Ok(group
        .events
        .iter()
        .filter(|e| e.ride.is_none() && spans.iter().any(|s| s.contains(e.at)))
        .filter_map(|event| {
            let zone = group.zones.iter().find(|z| z.holds() && z.start <= event.at && event.at < z.end);
            if zone.is_some_and(|z| z.kind == ZoneKind::Protect) {
                return None;
            }
            let plays = playing.plays(event)?;
            let grid = zone
                .filter(|z| z.kind == ZoneKind::Grid)
                .and_then(|z| z.grid)
                .unwrap_or(against.settings.grid);
            // Which line is the recording's to say; how far, the edit's.
            let line = against.lines.of(song, against.settings, grid, event)?;
            Some(Measured { event, plays, line })
        })
        .collect())
}

fn timing(measured: &[Measured<'_>]) -> Timing {
    Timing::of(&measured.iter().map(Measured::off_ms).collect::<Vec<_>>())
}

/// Between 0 at `from` and 1 at `to`.
fn between(x: f64, (from, to): (f64, f64)) -> f64 {
    ((x - from) / (to - from)).clamp(0.0, 1.0)
}

/// The places worth a listen, the worst first.
fn spots(
    song: &Song,
    group: &EditGroup,
    playing: &Playing,
    measured: &[Measured<'_>],
    against: &Against<'_>,
) -> Result<Vec<Spot>, RequestError> {
    let (spans, grid) = (against.spans(song)?, against.settings.grid);
    let inside = |t: f64| spans.iter().any(|s| s.contains(t));
    let spot = |kind: SpotKind, at: f64, amount: f64, weight: f64| Spot {
        kind,
        at,
        count: written::counted(song, at),
        event: None,
        class: None,
        track: None,
        amount,
        weight,
        other: None,
        why: String::new(),
    };
    let of = |event: &Event, spot: Spot| Spot {
        event: Some(event.id.clone()),
        class: Some(event.class.clone()),
        ..spot
    };
    let judged = |e: &Event| e.origin != Origin::Auto || e.placed.is_some();
    let mut out = Vec::new();
    for m in measured.iter().filter(|m| !judged(m.event)) {
        let off = m.off_ms();
        if off.abs() > OFF.0 {
            out.push(of(m.event, spot(SpotKind::Off, m.plays, off, 0.3 + 0.6 * between(off.abs(), OFF))));
        }
        let moved = (m.plays - m.event.at) * 1000.0;
        let step = 60_000.0 / song.tempo.tempo_at(time::Seconds(m.event.at)).max(1.0) * crate::lines::step(grid);
        if moved.abs() > step * FAR_MOVE {
            out.push(of(
                m.event,
                spot(
                    SpotKind::FarMove,
                    m.plays,
                    moved,
                    0.4 + 0.4 * between(moved.abs(), (step * FAR_MOVE, step)),
                ),
            ));
        }
    }
    for event in group.events.iter().filter(|e| inside(e.at) && !judged(e)) {
        let plays = playing.plays_all(event.at, &event.class);
        // Two items sounding one moment at one time are a crossfade.
        let places = plays.iter().fold(Vec::<f64>::new(), |mut places, t| {
            if places.last().is_none_or(|last| t - last > 0.002) {
                places.push(*t);
            }
            places
        });
        match places.as_slice() {
            [] => out.push(of(event, spot(SpotKind::Lost, event.at, 0.0, 0.95))),
            [_] => {}
            [first, second, ..] if second - first < 0.25 => {
                out.push(of(event, spot(SpotKind::Doubled, *second, (second - first) * 1000.0, 0.9)))
            }
            // The take laid out twice in the recording itself.
            [_, _, ..] => {}
        }
        if event.has(Flag::Unsure) {
            let doubt = 1.0 - event.confidence;
            out.push(of(
                event,
                spot(
                    SpotKind::Unsure,
                    plays.first().copied().unwrap_or(event.at),
                    event.confidence,
                    0.2 + 0.4 * doubt,
                ),
            ));
        }
    }
    for doubt in against.lines.planned.iter().flat_map(|plan| &plan.doubts) {
        let id = editing::EventId(doubt.id.clone());
        let Some(event) = group.event(&id).filter(|e| inside(e.at) && !judged(e)) else {
            continue;
        };
        let apart = (doubt.candidates[1] - doubt.candidates[0]) * 1000.0;
        let at = playing.plays(event).unwrap_or(event.at);
        out.push(Spot {
            other: Some(doubt.candidates[1]),
            why: doubt.why.clone(),
            ..of(
                event,
                spot(SpotKind::Choice, at, apart, 0.35 + 0.35 * between(apart.abs(), (0.0, 100.0))),
            )
        });
    }
    // Every track is cut alike, so the slices of one stand for all; a gap
    // is one track's, listed once for where it is.
    if let Some(reference) = group
        .tracks
        .iter()
        .find(|t| t.reference && t.lanes.is_some())
        .or(group.tracks.iter().find(|t| t.lanes.is_some()))
    {
        for item in song
            .edit_items(reference)
            .iter()
            .filter(|i| inside(i.position) && (i.rate - 1.0).abs() > STRETCHED)
        {
            let weight = 0.25 + 0.6 * between((1.0 - item.rate).abs(), (STRETCHED, 0.6));
            out.push(spot(SpotKind::Stretched, item.position, item.rate, weight));
        }
    }
    let mut silent = BTreeSet::new();
    for track in group.tracks.iter().filter(|t| t.lanes.is_some()) {
        let (source, edit) = (song.source_items(track), song.edit_items(track));
        let mic = Mic {
            edit: &edit,
            source: &source,
        };
        for (a, b) in mic.gaps() {
            if inside(a) && silent.insert((a * 1000.0) as i64) {
                let ms = (b - a) * 1000.0;
                out.push(Spot {
                    track: Some(track.track),
                    ..spot(SpotKind::Gap, a, ms, 0.6 + 0.4 * between(ms, (3.0, 50.0)))
                });
            }
        }
    }
    out.retain(|spot| !group.accepted.iter().any(|place| place.is(spot)));
    out.sort_by(|a, b| b.weight.total_cmp(&a.weight).then(a.at.total_cmp(&b.at)));
    Ok(out)
}

/// The gaps the edit left inside `spans` (anywhere, when none) filled on
/// the tracks that have them, and how many: the very gaps [`judge`] lists,
/// but those with a stop of the recording inside.
///
/// # Errors
///
/// A track that plays something backwards, which isn't cut yet.
pub fn fill_gaps(song: &Song, group: &EditGroup, spans: &[Span], ids: &mut cut::Ids) -> Result<(Vec<ItemAction>, usize), RequestError> {
    let tracks: Vec<&GroupTrack> = group.tracks.iter().filter(|t| t.lanes.is_some()).collect();
    let lanes: Vec<(Vec<Item>, Vec<Item>)> = tracks.iter().map(|t| (song.edit_items(t), song.source_items(t))).collect();
    for (track, (edit, source)) in tracks.iter().zip(&lanes) {
        forwards(track.track, edit)?;
        forwards(track.track, source)?;
    }
    let mics: Vec<Mic> = lanes.iter().map(|(edit, source)| Mic { edit, source }).collect();
    let playing = song.playing(group);
    let mut hits: Vec<f64> = group.events.iter().filter_map(|event| playing.plays(event)).collect();
    hits.sort_by(f64::total_cmp);
    let recorded: Vec<f64> = group.events.iter().map(|event| event.at).collect();
    // What's drawn out keeps in phase with one that hears the whole kit.
    let hears_all = |t: &&GroupTrack| !t.key && t.classes.iter().all(|class| class.0 == "Other");
    let leads = tracks
        .iter()
        .position(|t| hears_all(t))
        .or_else(|| tracks.iter().position(|t| t.reference))
        .unwrap_or(0);
    let spans: Vec<(f64, f64)> = spans.iter().map(|span| (span.from, span.to)).collect();
    Ok(seams::gaps_filled(&mics, &spans, (&hits, &recorded), leads, &mut || ids.take()))
}

/// Refused when one of `items`, on `track`, plays backwards: a slice of it
/// would start from the wrong place.
///
/// # Errors
///
/// Which one it is.
pub fn forwards(track: TrackId, items: &[Item]) -> Result<(), RequestError> {
    match plays_backwards(items) {
        None => Ok(()),
        Some(item) => Err(RequestError::Refused {
            why: format!(
                "track {} plays backwards from {:.2} s, which can't be cut yet: bounce it to a new recording first",
                track.0, item.position
            ),
        }),
    }
}

fn counted(spots: &[Spot]) -> BTreeMap<SpotKind, u32> {
    let mut counts = BTreeMap::new();
    for spot in spots {
        *counts.entry(spot.kind).or_insert(0) += 1;
    }
    counts
}

/// How many moves a preview tells when it isn't said: an agent reads the
/// answer whole, and a song has thousands.
const MOST_MOVES: u32 = 40;

/// Only the `most` that go furthest, in the order they were in.
fn furthest(moved: &mut Vec<Moved>, most: usize) {
    if moved.len() <= most {
        return;
    }
    // One that starts or stops playing goes further than any that moves.
    let far = |m: &Moved| m.from.zip(m.to).map_or(f64::INFINITY, |(from, to)| (to - from).abs());
    let mut order: Vec<usize> = (0..moved.len()).collect();
    order.sort_by(|a, b| far(&moved[*b]).total_cmp(&far(&moved[*a])));
    let kept: BTreeSet<usize> = order.into_iter().take(most).collect();
    let mut at = 0..;
    moved.retain(|_| at.next().is_some_and(|n| kept.contains(&n)));
}

fn most(limit: Option<u32>) -> usize {
    limit.map_or(MOST_SPOTS, |n| n as usize)
}

/// How the group's edit stands.
///
/// # Errors
///
/// A section the song hasn't.
pub fn judge(
    song: &Song,
    group: &EditGroup,
    against: &Against<'_>,
    kinds: &[SpotKind],
    limit: Option<u32>,
) -> Result<Judged, RequestError> {
    let playing = song.playing(group);
    let measured = measured(song, group, &playing, against)?;
    let mut by_class: BTreeMap<ClassLabel, Vec<f64>> = BTreeMap::new();
    for m in &measured {
        by_class.entry(m.event.class.clone()).or_default().push(m.off_ms());
    }
    let mut spots = spots(song, group, &playing, &measured, against)?;
    let counts = counted(&spots);
    spots.retain(|s| kinds.is_empty() || kinds.contains(&s.kind));
    spots.truncate(most(limit));
    Ok(Judged {
        timing: timing(&measured),
        classes: by_class.into_iter().map(|(class, off)| (class, Timing::of(&off))).collect(),
        spots,
        counts,
    })
}

/// What `outcome` would come to on `group`.
///
/// # Errors
///
/// An action the document refuses; a section the song hasn't.
pub fn preview(
    song: &Song,
    group: &EditGroup,
    outcome: EditOutcome,
    against: &Against<'_>,
    items: bool,
    limit: Option<u32>,
    moves: Option<u32>,
) -> Result<Previewed, RequestError> {
    let after = song.after(&outcome)?;
    let changed = after.group(group.id)?;
    let (was, is) = (song.playing(group), after.playing(changed));
    let before = timing(&measured(song, group, &was, against)?);
    let there = measured(&after, changed, &is, against)?;
    let mut spots = spots(&after, changed, &is, &there, against)?;
    let counts = counted(&spots);
    spots.truncate(most(limit));
    let same = |a: Option<f64>, b: Option<f64>| match (a, b) {
        (Some(a), Some(b)) => (a - b).abs() < cut::NO_MOVE,
        (None, None) => true,
        _ => false,
    };
    let mut moved: Vec<Moved> = changed
        .events
        .iter()
        .map(|e| Moved {
            id: e.id.clone(),
            class: e.class.clone(),
            from: group.event(&e.id).and_then(|e| was.plays(e)),
            to: is.plays(e),
        })
        .filter(|m| !same(m.from, m.to))
        .collect();
    furthest(&mut moved, moves.unwrap_or(MOST_MOVES) as usize);
    Ok(Previewed {
        before,
        after: timing(&there),
        moves: moved,
        spots,
        counts,
        items: if items { outcome.items } else { Vec::new() },
        report: outcome.report,
    })
}

/// What a request's own settings and stretch measure it by.
#[must_use]
pub fn terms(request: &editing::EditRequest) -> (Where, Patch) {
    match request {
        editing::EditRequest::QuantizeEvents { place, settings, .. } => (place.clone(), settings.clone()),
        editing::EditRequest::Plan { place, .. } | editing::EditRequest::Revert { place, .. } => (place.clone(), Patch::default()),
        _ => (Where::everywhere(), Patch::default()),
    }
}

/// The lines the group's settings, with `patch` over them, give.
///
/// # Errors
///
/// As [`Lines::read`].
pub fn lines(media: &MediaStoreRef, song: &Song, group: &EditGroup, settings: &Settings) -> Result<Lines, RequestError> {
    Lines::read(media, song, group, settings, &[])
}
