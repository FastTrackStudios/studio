//! Hearing events: detection over a group's tracks (`hits-dsp`'s kit
//! detector, every class at once: each class's signal track with its key
//! track when it has one, the group's other tracks as bleed to refuse),
//! an event placed by hand snapped to its attack, and the reads that hear
//! the audio (what each track heard around a moment; a class's
//! fundamental).

use std::collections::{BTreeMap, BTreeSet};

use editing::{
    ClassLabel, DetectPatch, DetectSettings, EditGroup, EditingAction, Event, EventId, Flag, GroupTrack, Heard as HeardBy, Origin, Preset,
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

/// The kit detector's settings for these, on a group of `preset`.
pub(crate) fn kit_settings(preset: &Preset, settings: &DetectSettings) -> KitSettings {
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
        mic_retrig_secs: (settings.retrig_ms != DetectSettings::default().retrig_ms).then_some(retrig_secs),
        trust: trust(settings.trust),
        // Percussion is played over: what sounds with it is no bleed.
        alone: preset.name == "percussion",
        sensitivity_db: settings.sensitivity_db,
    }
}

/// The classes a group detects: every class one of its tracks is a source
/// for that its preset detects.
fn classes(group: &EditGroup) -> Vec<ClassLabel> {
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
/// (the whole recording when none), as one detection's result. A mic whose
/// recording isn't there is passed over and said: its class is heard on its
/// next source, and a class with none left keeps the events it has.
/// `next` is asked before each mic is heard.
///
/// # Errors
///
/// No class whose media can be read; a class with no track to hear it on;
/// `next` refused as cancelled.
pub fn detect(
    media: &MediaStoreRef,
    song: &Song,
    group: &EditGroup,
    span: Option<Span>,
    asked: &[ClassLabel],
    patch: &DetectPatch,
    mut next: impl FnMut() -> Result<(), RequestError>,
) -> Result<(EditingAction, Vec<String>), RequestError> {
    analyse(song, group, span, asked, patch, |items, range| {
        next()?;
        audio::hear(media, items, range).map(Some)
    })
}

pub(super) fn analyse(
    song: &Song,
    group: &EditGroup,
    span: Option<Span>,
    asked: &[ClassLabel],
    patch: &DetectPatch,
    mut read: impl FnMut(&[item::Item], (f64, f64)) -> Result<Option<audio::Heard>, RequestError>,
) -> Result<(EditingAction, Vec<String>), RequestError> {
    let Some(whole) = extent(song, group) else {
        let nothing = EditingAction::ReplaceFound {
            passes: None,
            id: group.id,
            span,
            classes: asked.to_vec(),
            events: Vec::new(),
        };
        return Ok((nothing, vec!["nothing plays on its tracks to find hits in".to_string()]));
    };
    let (from, to) = span.map_or(whole, |s| (s.from, s.to));
    let wanted = |class: &ClassLabel| asked.is_empty() || asked.contains(class);
    // Every drum is heard, whichever is asked for: what the others bleed
    // onto its mic is known by them.
    let mut classes = classes(group);
    classes.retain(|class| wanted(class) || group.preset.name != "percussion");
    let others = asked.iter().filter(|class| !classes.contains(class)).cloned().collect::<Vec<_>>();
    classes.extend(others);
    if classes.is_empty() {
        return Err(RequestError::Refused {
            why: "none of the group's tracks is on a drum: set the folder up as a kit, or give its tracks their classes".into(),
        });
    }
    // Each mic that can't be heard, once, with why.
    let mut unheard: BTreeMap<track::TrackId, RequestError> = BTreeMap::new();
    let mut hear = |t: &GroupTrack| match read(&song.source_items(t), (from, to)) {
        Ok(heard) => heard,
        Err(why) => {
            unheard.entry(t.track).or_insert(why);
            None
        }
    };
    let mut signals = Vec::new();
    let mut silent = false;
    for class in &classes {
        if group.sources(class).next().is_none() {
            return Err(RequestError::NothingToHear {
                track: group.tracks.first().map_or(track::TrackId(0), |t| t.track),
            });
        }
        // The heaviest that can be is heard; of equals, the first.
        let mut heaviest = |key: bool| {
            let mut sources: Vec<&GroupTrack> = group.sources(class).filter(|t| t.key == key).collect();
            sources.sort_by(|a, b| b.weight.total_cmp(&a.weight));
            let mut heard: Vec<(&GroupTrack, audio::Heard)> = Vec::new();
            for source in sources {
                // Two shakers are two parts, or one played on in the chorus:
                // each says what it plays, where a kit's drum has one mic
                // that says it best.
                let more = group.preset.name == "percussion" && heard.first().is_none_or(|(first, _)| first.weight == source.weight);
                if heard.is_empty() || (more && !key) {
                    heard.extend(hear(source).map(|heard| (source, heard)));
                }
            }
            heard
        };
        let (mics, mut keys) = (heaviest(false), heaviest(true));
        let trigger = (!keys.is_empty()).then(|| keys.remove(0));
        if mics.is_empty() {
            match trigger {
                Some((on, key)) => signals.push((class, on, key, None)),
                None => silent |= wanted(class),
            }
            continue;
        }
        // The first is heard with the trigger; it is that one's.
        let mut trigger = trigger.map(|(_, heard)| heard);
        signals.extend(mics.into_iter().map(|(on, mic)| (class, on, mic, trigger.take())));
    }
    let mut extra: Vec<audio::Heard> = group
        .tracks
        .iter()
        .filter(|t| !t.key && only_bleeds(group, t))
        .filter_map(hear)
        .collect();
    if unheard.values().any(|why| matches!(why, RequestError::Cancelled)) {
        return Err(RequestError::Cancelled);
    }
    if !signals.iter().any(|(class, ..)| wanted(class))
        && let Some((_, why)) = unheard.pop_first()
    {
        return Err(why);
    }
    let notes = unheard.iter().map(|(track, why)| {
        let name = song
            .tracks
            .get(*track)
            .map_or_else(|| format!("track {}", track.0), |t| t.name.clone());
        format!("{name} wasn't heard: {why}")
    });
    let notes: Vec<String> = notes.collect();
    // Only what was heard is found again.
    let found_of = if silent {
        signals.iter().map(|(class, ..)| (*class).clone()).filter(wanted).collect()
    } else {
        asked.to_vec()
    };
    // Every recording is held at one rate; a mic with nothing here doesn't
    // know which, and is as silent at that one.
    let every = signals
        .iter_mut()
        .flat_map(|(_, _, mic, trigger)| [mic].into_iter().chain(trigger))
        .chain(&mut extra);
    let mut every: Vec<&mut audio::Heard> = every.collect();
    let rate = every
        .iter()
        .map(|heard| heard.rate)
        .find(|rate| *rate != audio::SILENT_RATE)
        .unwrap_or(audio::SILENT_RATE);
    for silent in every.iter_mut().filter(|heard| heard.rate != rate) {
        silent.samples = vec![0.0; ((to - from) * rate).ceil().max(0.0) as usize];
        silent.rate = rate;
    }
    let as_kept = DetectPatch::default();
    let pieces: Vec<Piece<'_>> = signals
        .iter()
        .map(|(class, _, mic, trigger)| Piece {
            mic: &mic.samples,
            trigger: trigger.as_ref().map(|t| t.samples.as_slice()),
            settings: Some(kit_settings(
                &group.preset,
                &group.detect_for(class, if wanted(class) { patch } else { &as_kept }),
            )),
        })
        .collect();
    let extra: Vec<&[f32]> = extra.iter().map(|h| h.samples.as_slice()).collect();
    let found = detect_kit(&pieces, &extra, rate, &kit_settings(&group.preset, &group.detect.with(patch)));
    let mut events = Vec::new();
    for ((class, heard_on, _, _), found) in signals.iter().zip(found).filter(|((class, ..), _)| wanted(class)) {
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
            events.push((event, heard_on.track));
        }
    }
    let found = EditingAction::ReplaceFound {
        passes: None,
        id: group.id,
        span,
        classes: found_of,
        events: one_a_stroke(events),
    };
    Ok((found, notes))
}

/// Where `group` keeps a stroke of another take than the one that plays
/// there now: checked or marked by a hand, then another take comped over it.
/// It is no stroke of what is heard. Only while its own recording is still
/// on one of the group's tracks: a file renamed is the same take.
pub(crate) fn of_other_takes(song: &Song, group: &EditGroup, span: Option<Span>) -> Vec<Span> {
    /// As short as a stretch is, s: the stroke alone.
    const ALONE: f64 = 1e-6;
    let kept: Vec<&Event> = group
        .events
        .iter()
        .filter(|event| !event.replaceable() && !event.take.0.is_empty() && span.is_none_or(|span| span.contains(event.at)))
        .collect();
    if kept.is_empty() {
        return Vec::new();
    }
    let playing: Vec<item::Item> = group.tracks.iter().flat_map(|track| song.source_items(track)).collect();
    let held: BTreeSet<&str> = group
        .tracks
        .iter()
        .flat_map(|track| song.items.on(track.track))
        .filter_map(source_of)
        .collect();
    let elsewhere = |event: &Event| {
        let take = event.take.0.as_str();
        let mut there = playing
            .iter()
            .filter(|item| item.position <= event.at && event.at < item.end())
            .peekable();
        held.contains(take) && there.peek().is_some() && there.all(|item| source_of(item) != Some(take))
    };
    kept.into_iter()
        .filter(|event| elsewhere(event))
        .map(|event| Span {
            from: event.at - ALONE,
            to: event.at + ALONE,
        })
        .collect()
}

/// Two mics' attacks this close, seconds, are one stroke heard on both.
const ON_BOTH: f64 = 0.015;

/// `events`, each with the track it was heard on: a stroke of one class
/// that several heard once, as the loudest heard it.
fn one_a_stroke(mut events: Vec<(Event, track::TrackId)>) -> Vec<Event> {
    events.sort_by(|(a, _), (b, _)| a.class.cmp(&b.class).then(a.at.total_cmp(&b.at)));
    let mut out: Vec<(Event, track::TrackId)> = Vec::new();
    let mut became: BTreeMap<EventId, EventId> = BTreeMap::new();
    for (event, on) in events {
        let Some((kept, _)) = out
            .last_mut()
            .filter(|(kept, heard_on)| *heard_on != on && kept.class == event.class && event.at - kept.at < ON_BOTH)
        else {
            out.push((event, on));
            continue;
        };
        let louder = event.peak_db > kept.peak_db;
        let (goes, stays) = if louder { (&kept.id, &event.id) } else { (&event.id, &kept.id) };
        if goes != stays {
            became.insert(goes.clone(), stays.clone());
        }
        if louder {
            out.pop();
            out.push((event, on));
        }
    }
    let left = |id: &EventId| std::iter::successors(Some(id), |id| became.get(*id)).last().cloned();
    out.into_iter()
        .map(|(mut event, _)| {
            if let Some(ride) = &mut event.ride {
                ride.leader = left(&ride.leader).unwrap_or_else(|| ride.leader.clone());
            }
            if event.ride.as_ref().is_some_and(|ride| ride.leader == event.id) {
                event.ride = None;
                event.flags.remove(&Flag::Pair);
            }
            event
        })
        .collect()
}

/// The first track that is a source for `class` and has something recorded
/// at `at`, else its first; a mic before a trigger.
pub(super) fn source_at<'a>(song: &Song, group: &'a EditGroup, class: &'a ClassLabel, at: f64) -> Option<&'a GroupTrack> {
    let mics = || {
        group
            .sources(class)
            .filter(|t| !t.key)
            .chain(group.sources(class).filter(|t| t.key))
    };
    let there = |t: &&GroupTrack| song.source_items(t).iter().any(|item| item.position <= at && at < item.end());
    mics().find(there).or_else(|| mics().next())
}

/// How far either side of a hand's time its attack is looked for, s.
const SNAP_REACH: f64 = 0.030;

/// The recorded time of what plays at `t` now (the edit lane back to its
/// source); `t` before any lanes, or where nothing plays.
#[must_use]
pub fn recorded_at(song: &Song, group: &EditGroup, class: &ClassLabel, t: f64) -> f64 {
    let mut laned = group.sources(class).chain(group.tracks.iter()).filter(|t| t.lanes.is_some());
    let plays = |track| Some((track, song.edit_items(track).into_iter().find(|i| i.position <= t && t < i.end())?));
    let Some((track, playing)) = laned.find_map(plays) else {
        return t;
    };
    let content = playing.content_time(t);
    // The same recording may be laid out more than once: the nearest there.
    song.source_items(track)
        .iter()
        .filter(|s| source_of(s) == source_of(&playing))
        .map(|s| (s, s.timeline_time(content)))
        .filter(|(s, r)| s.position <= *r && *r < s.end())
        .map(|(_, r)| r)
        .min_by(|a, b| (a - t).abs().total_cmp(&(b - t).abs()))
        .unwrap_or(t)
}

/// A hand's event of `class` at `at` (recorded time), snapped to the
/// attack its first source hears near it, nearer than any hit marked.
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
    let Some(track) = source_at(song, group, class, at) else {
        return Ok(at);
    };
    if !snap {
        return Ok(at);
    }
    // No further than halfway to the next hit marked: a soft stroke just
    // before a loud one is what the hand means, not the loud one again.
    let marked = || group.events.iter().filter(|event| event.class == *class).map(|event| event.at);
    let from = marked()
        .filter(|other| *other <= at)
        .fold(at - SNAP_REACH, |from, other| from.max((other + at) / 2.0));
    let to = peak_end(group, class, at);
    let heard = audio::hear(media, &song.source_items(track), (from, to))?;
    let loudest = heard
        .samples
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
        .filter(|(_, s)| s.abs() > 1e-4)
        .map(|(i, _)| i);
    // Loudest where it was cut off is what rang on from before: no attack.
    let start = loudest.map(|i| hits_dsp::attack::attack_start(&heard.samples, heard.rate, i));
    Ok(start.filter(|start| *start > 0).map_or(at, |start| heard.time(start)))
}

/// Stop halfway to the next stroke so a louder neighbour cannot
/// supply this one's peak, whether we snap or just measure.
fn peak_end(group: &EditGroup, class: &ClassLabel, at: f64) -> f64 {
    group
        .events
        .iter()
        .filter(|event| event.class == *class && event.at > at)
        .fold(at + SNAP_REACH, |to, event| to.min((event.at + at) / 2.0))
}

/// How loud a stroke of `class` at `at` (recorded time) is on its first
/// source, dB, as a detector measures it; 0, not measured, where nothing
/// can be heard.
#[must_use]
pub fn peak_at(media: &MediaStoreRef, song: &Song, group: &EditGroup, class: &ClassLabel, at: f64) -> f64 {
    let track = source_at(song, group, class, at);
    let heard = track.and_then(|track| audio::hear(media, &song.source_items(track), (at, peak_end(group, class, at))).ok());
    let peak = heard.map_or(0.0, |heard| heard.samples.iter().fold(0.0_f32, |peak, s| peak.max(s.abs())));
    if peak > 0.0 { 20.0 * f64::from(peak).log10() } else { 0.0 }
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
