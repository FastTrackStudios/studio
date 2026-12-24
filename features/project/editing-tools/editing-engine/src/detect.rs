//! Hearing events: detection over a group's tracks (`hits-dsp`'s kit
//! detector, every class at once: each class's signal track with its key
//! track when it has one, the group's other tracks as bleed to refuse),
//! an event placed by hand snapped to its attack, and the reads that hear
//! the audio (what each track heard around a moment; a class's
//! fundamental).

use std::collections::BTreeSet;

use editing::{
    ClassLabel, DetectPatch, DetectSettings, EditGroup, EditingAction, Event, EventId, Flag, GroupTrack, Heard as HeardBy, Origin,
    RequestError, Ride, RideKind, Song, Span, TakeKey, Trust,
    service::{Explained, Fundamental, Heard, source_of},
};
use hits_dsp::{
    gate::Gate,
    kit::{Piece, Settings as KitSettings, detect_kit},
};
use media::MediaStoreRef;

use crate::audio::{self, peaks_db};

/// The stretch of the song a group's recordings cover.
#[must_use]
pub fn extent(song: &Song, group: &EditGroup) -> Option<(f64, f64)> {
    group
        .tracks
        .iter()
        .flat_map(|t| song.source_items(t).into_iter().chain(song.edit_items(t)))
        .map(|i| (i.position, i.end()))
        .reduce(|(a, b), (c, d)| (a.min(c), b.max(d)))
}

/// An event's id: its class and the millisecond it was recorded at, so
/// finding it again finds the same id.
#[must_use]
pub fn id_of(class: &ClassLabel, at: f64) -> EventId {
    EventId(format!("{}@{:.1}", class.0, at * 1000.0))
}

fn trust(trust: Trust) -> analysis::Trust {
    match trust {
        Trust::Auto => analysis::Trust::Auto,
        Trust::Key => analysis::Trust::Trigger,
        Trust::Signal => analysis::Trust::Mic,
    }
}

/// Whether a track is a close mic of something that isn't detected (a
/// hi-hat's, a ride's): bleed to refuse. A room or an overhead hears every
/// drum as its own and says nothing of bleed.
fn only_bleeds(group: &EditGroup, track: &GroupTrack) -> bool {
    track
        .classes
        .iter()
        .all(|class| Some(class) != group.preset.fallback.as_ref() && group.preset.class(class).is_some_and(|spec| !spec.detects))
}

/// The kit detector's settings for these.
pub(crate) fn kit_settings(settings: &DetectSettings) -> KitSettings {
    let retrig_secs = settings.retrig_ms / 1000.0;
    KitSettings {
        retrig_secs,
        trigger_under_db: settings.key_under_db,
        gate: settings.threshold_db.map(|threshold_db| Gate {
            threshold_db: threshold_db - settings.sensitivity_db,
            crest_db: settings.crest_db,
            retrig_secs,
        }),
        crest_db: settings.crest_db,
        trust: trust(settings.trust),
        sensitivity_db: settings.sensitivity_db,
    }
}

/// The classes a group detects: those asked, else every class one of its
/// tracks is a source for that its preset detects.
fn classes(group: &EditGroup, asked: &[ClassLabel]) -> Vec<ClassLabel> {
    if !asked.is_empty() {
        return asked.to_vec();
    }
    let mut seen = BTreeSet::new();
    group
        .tracks
        .iter()
        .flat_map(|t| t.classes.iter())
        .filter(|c| group.preset.class(c).is_none_or(|spec| spec.detects))
        .filter(|c| seen.insert((*c).clone()))
        .cloned()
        .collect()
}

/// Every event of `classes` (all the group detects when none) over `span`
/// (the whole recording when none), as one detection's result.
///
/// # Errors
///
/// Media that can't be read; a class with no track to hear it on.
pub fn detect(
    media: &MediaStoreRef,
    song: &Song,
    group: &EditGroup,
    span: Option<Span>,
    asked: &[ClassLabel],
    patch: &DetectPatch,
) -> Result<EditingAction, RequestError> {
    let Some(whole) = extent(song, group) else {
        return Ok(EditingAction::ReplaceFound {
            id: group.id,
            span,
            classes: asked.to_vec(),
            events: Vec::new(),
        });
    };
    let (from, to) = span.map_or(whole, |s| (s.from, s.to));
    let classes = classes(group, asked);
    let hear = |t: &GroupTrack| audio::hear(media, &song.source_items(t), (from, to));
    let mut signals = Vec::new();
    for class in &classes {
        // The heaviest is heard; of equals, the first.
        let heaviest = |key: bool| {
            group
                .sources(class)
                .filter(|t| t.key == key)
                .reduce(|best, t| if t.weight > best.weight { t } else { best })
        };
        let (signal, key) = (heaviest(false), heaviest(true));
        let Some(heard_on) = signal.or(key) else {
            return Err(RequestError::NothingToHear {
                track: group.tracks.first().map_or(track::TrackId(0), |t| t.track),
            });
        };
        let mic = hear(heard_on)?;
        let trigger = match (signal, key) {
            (Some(_), Some(key)) => Some(hear(key)?),
            _ => None,
        };
        signals.push((class, heard_on, mic, trigger));
    }
    let extra: Vec<audio::Heard> = group
        .tracks
        .iter()
        .filter(|t| !t.key && only_bleeds(group, t))
        .map(hear)
        .collect::<Result<_, _>>()?;
    let rate = signals.first().map_or(audio::SILENT_RATE, |(_, _, mic, _)| mic.rate);
    let pieces: Vec<Piece<'_>> = signals
        .iter()
        .map(|(class, _, mic, trigger)| Piece {
            mic: &mic.samples,
            trigger: trigger.as_ref().map(|t| t.samples.as_slice()),
            settings: Some(kit_settings(&group.detect_for(class, patch))),
        })
        .collect();
    let extra: Vec<&[f32]> = extra.iter().map(|h| h.samples.as_slice()).collect();
    let found = detect_kit(&pieces, &extra, rate, &kit_settings(&group.detect.with(patch)));
    let mut events = Vec::new();
    for ((class, heard_on, _, _), found) in signals.iter().zip(found) {
        let source = song.source_items(heard_on);
        let at_of = |sample: usize| from + sample as f64 / rate;
        let ids: Vec<EventId> = found.hits.iter().map(|h| id_of(class, at_of(h.at))).collect();
        for (k, hit) in found.hits.iter().enumerate() {
            let at = at_of(hit.at);
            let mut event = Event::new(ids[k].clone(), (*class).clone(), at);
            event.peak_db = if hit.peak > 0.0 {
                20.0 * f64::from(hit.peak).log10()
            } else {
                -120.0
            };
            event.confidence = hit.confidence.clamp(0.0, 1.0);
            event.heard = match (hit.from_trigger, hit.from_mic) {
                (true, true) => HeardBy::Both,
                (true, false) => HeardBy::Key,
                (false, true) => HeardBy::Signal,
                (false, false) => HeardBy::Unknown,
            };
            event.take = TakeKey(
                source
                    .iter()
                    .find(|i| i.position <= at && at < i.end())
                    .and_then(source_of)
                    .unwrap_or_default()
                    .to_string(),
            );
            if hit.ghost {
                event.flags.insert(Flag::Ghost);
            }
            if event.confidence < 0.5 {
                event.flags.insert(Flag::Unsure);
            }
            // A pair: the quieter rides the louder.
            if let Some(other) = hit.flam_with.and_then(|o| found.hits.get(o).map(|h| (o, h))) {
                if other.1.peak > hit.peak || (other.1.peak == hit.peak && other.0 < k) {
                    event.ride = Some(Ride {
                        leader: ids[other.0].clone(),
                        kind: RideKind::Pair,
                    });
                }
                event.flags.insert(Flag::Pair);
            }
            events.push(event);
        }
    }
    Ok(EditingAction::ReplaceFound {
        id: group.id,
        span,
        classes: asked.to_vec(),
        events,
    })
}

/// How far either side of a hand's time its attack is looked for, s.
const SNAP_REACH: f64 = 0.030;

/// The recorded time of what plays at `t` now (the edit lane back to its
/// source); `t` before any lanes, or where nothing plays.
#[must_use]
pub fn recorded_at(song: &Song, group: &EditGroup, class: &ClassLabel, t: f64) -> f64 {
    let track = group.sources(class).chain(group.tracks.iter()).find(|t| t.lanes.is_some());
    let Some(track) = track else { return t };
    let Some(playing) = song.edit_items(track).into_iter().find(|i| i.position <= t && t < i.end()) else {
        return t;
    };
    let content = playing.content_time(t);
    song.source_items(track)
        .iter()
        .filter(|s| source_of(s) == source_of(&playing))
        .map(|s| s.timeline_time(content))
        .find(|r| song.source_items(track).iter().any(|s| s.position <= *r && *r < s.end()))
        .unwrap_or(t)
}

/// A hand's event of `class` at `at` (recorded time), snapped to the
/// attack its first source hears near it.
///
/// # Errors
///
/// Media that can't be read.
pub fn snapped(
    media: &MediaStoreRef,
    song: &Song,
    group: &EditGroup,
    class: &ClassLabel,
    at: f64,
    snap: bool,
) -> Result<f64, RequestError> {
    let Some(track) = group.sources(class).find(|t| !t.key).or_else(|| group.sources(class).next()) else {
        return Ok(at);
    };
    if !snap {
        return Ok(at);
    }
    let heard = audio::hear(media, &song.source_items(track), (at - SNAP_REACH, at + SNAP_REACH))?;
    let loudest = heard
        .samples
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
        .filter(|(_, s)| s.abs() > 1e-4)
        .map(|(i, _)| i);
    Ok(loudest.map_or(at, |i| heard.time(hits_dsp::attack::attack_start(&heard.samples, heard.rate, i))))
}

/// An event made by a hand: its own, kept by every detection.
#[must_use]
pub fn by_hand(class: &ClassLabel, at: f64, note: &str) -> Event {
    let mut event = Event::new(id_of(class, at), class.clone(), at);
    event.origin = Origin::Manual;
    event.note = note.to_string();
    event
}

/// What every track of the group heard around `at` (recorded time).
///
/// # Errors
///
/// Media that can't be read.
pub fn explain(
    media: &MediaStoreRef,
    song: &Song,
    group: &EditGroup,
    event: Option<EventId>,
    at: f64,
    window_ms: f64,
    points: u32,
) -> Result<Explained, RequestError> {
    let reach = window_ms.max(1.0) / 1000.0;
    let (from, to) = (at - reach, at + reach);
    let tracks = group
        .tracks
        .iter()
        .map(|t| {
            let heard = audio::hear(media, &song.source_items(t), (from, to))?;
            Ok(Heard {
                track: t.track,
                peaks_db: peaks_db(&heard.samples, points.max(1) as usize),
            })
        })
        .collect::<Result<_, RequestError>>()?;
    Ok(Explained {
        event,
        at,
        from,
        to,
        tracks,
    })
}

/// How long after an attack a fundamental is read, and for how long, s.
const RING: (f64, f64) = (0.010, 0.200);

/// The frequency in `band` with the most power in `samples` (Goertzel,
/// half-hertz steps), Hz.
fn strongest(samples: &[f32], rate: f64, (low, high): (f64, f64)) -> Option<f64> {
    let mut best: Option<(f64, f64)> = None;
    let mut f = low;
    while f <= high {
        let w = 2.0 * std::f64::consts::PI * f / rate;
        let coeff = 2.0 * w.cos();
        let (mut s1, mut s2) = (0.0_f64, 0.0_f64);
        for &x in samples {
            let s = f64::from(x) + coeff * s1 - s2;
            s2 = s1;
            s1 = s;
        }
        let power = s1 * s1 + s2 * s2 - coeff * s1 * s2;
        if best.is_none_or(|(_, p)| power > p) {
            best = Some((f, power));
        }
        f += 0.5;
    }
    best.filter(|(_, p)| *p > 1e-9).map(|(f, _)| f)
}

/// `class`'s fundamental: after each of its events, `sources` summed,
/// the strongest frequency in its band; the median of those.
///
/// # Errors
///
/// Media that can't be read; a class with no band.
pub fn fundamental(
    media: &MediaStoreRef,
    song: &Song,
    group: &EditGroup,
    class: &ClassLabel,
    sources: &[track::TrackId],
    band: Option<(f64, f64)>,
) -> Result<Fundamental, RequestError> {
    let band = band
        .or_else(|| group.preset.class(class).and_then(|c| c.band_hz))
        .ok_or_else(|| RequestError::NoBand { class: class.clone() })?;
    let mut heard_at = Vec::new();
    for event in group.events.iter().filter(|e| &e.class == class) {
        let window = (event.at + RING.0, event.at + RING.1);
        let mut sum: Option<audio::Heard> = None;
        for track in group.tracks.iter().filter(|t| sources.contains(&t.track)) {
            let heard = audio::hear(media, &song.source_items(track), window)?;
            match &mut sum {
                None => sum = Some(heard),
                Some(total) => total.samples.iter_mut().zip(&heard.samples).for_each(|(a, b)| *a += b),
            }
        }
        if let Some(f) = sum.and_then(|h| strongest(&h.samples, h.rate, band)) {
            heard_at.push(f);
        }
    }
    heard_at.sort_by(f64::total_cmp);
    Ok(Fundamental {
        class: class.clone(),
        hz: heard_at.get(heard_at.len() / 2).copied(),
        events: heard_at.len() as u32,
        band_hz: band,
    })
}
