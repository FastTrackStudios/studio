//! The markers with no hit under them: each listened to on every mic of its
//! class, for a stroke that begins where it is.

use std::collections::BTreeMap;

use editing::{ClassLabel, EditGroup, Event, NoHit, NoHits, Origin, RequestError, Song, Span};
use item::Item;
use media::MediaStoreRef;
use track::TrackId;

use crate::{
    audio::{self, Heard},
    comps, detect, written,
};

/// How far either side of a marker the stroke it was meant for is looked for, s.
const REACH: f64 = 0.060;
/// How far either side of a marker is listened to, s: a stroke at the end of
/// the reach, whole, and what sounded before it.
const AROUND: f64 = 0.090;
/// What is compared around a moment, s from it: what sounded before (over
/// half a turn of a 60 Hz ring, so a kick ringing on is as loud in it), and
/// what sounds once struck. Short enough before for a flam's second stroke,
/// as loud as its first 20 ms ahead, to be one.
const BEFORE: (f64, f64) = (-0.014, -0.005);
const AFTER: (f64, f64) = (-0.005, 0.010);
/// How much louder what's struck is than what sounded before, dB: the sound
/// as it is, and its edge (the difference between samples, where the click
/// of a stroke shows over a low drum still ringing).
const RISE: Loud = Loud { body: 5.0, edge: 6.0 };
/// How far under its class's middle stroke a rise is still a stroke, dB:
/// ghost notes are, the drum across the room in this mic isn't.
const UNDER: Loud = Loud { body: 36.0, edge: 30.0 };
/// How much a stroke rises, dB, that begins in quiet, where its attack can be
/// followed back; one in another's ring can't.
const CLEAR: f64 = 20.0;
/// How far under the loudest stroke near a marker one may be, dB, to be the
/// one it was meant for.
const BESIDE: f64 = 12.0;
/// Two drums struck this near each other, s, are one moment: further apart
/// than the one is heard late in the other's mic.
const TOGETHER: f64 = 0.008;
/// How much louder than a drum mostly is in another's mic, dB, what is heard
/// there is more than that drum.
const OVER: f64 = 6.0;
/// How many strokes of a drum say how loud it mostly is in another's mic.
const ALONE: usize = 9;
/// The least that is heard at all, dB.
const NOTHING: f64 = -90.0;
/// How many are listed unless said.
const LISTED: u32 = 200;

/// How loud a moment is, dB: the sound, and its edge.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Loud {
    body: f64,
    edge: f64,
}

/// The loudest in `from..to` (seconds) of what was heard.
fn loudest(heard: &Heard, from: f64, to: f64) -> Loud {
    let index = |t: f64| ((t - heard.time(0)) * heard.rate).round().max(0.0) as usize;
    let within = heard
        .samples
        .get(index(from)..index(to).min(heard.samples.len()))
        .unwrap_or_default();
    let body = within.iter().fold(0.0_f32, |most, s| most.max(s.abs()));
    let edge = within.windows(2).fold(0.0_f32, |most, pair| most.max((pair[1] - pair[0]).abs()));
    let db = |level: f32| (20.0 * f64::from(level).log10()).max(NOTHING);
    Loud {
        body: db(body),
        edge: db(edge),
    }
}

/// How loud what's struck at `at` is, and by how much it rises over what
/// sounded before.
fn rise(heard: &Heard, at: f64) -> (Loud, Loud) {
    let before = loudest(heard, at + BEFORE.0, at + BEFORE.1);
    let after = loudest(heard, at + AFTER.0, at + AFTER.1);
    let up = Loud {
        body: after.body - before.body,
        edge: after.edge - before.edge,
    };
    (after, up)
}

/// Whether a stroke of a class whose middle one is `usual` begins at `at`.
fn struck(heard: &Heard, at: f64, usual: Loud) -> bool {
    let (loud, up) = rise(heard, at);
    let body = up.body >= RISE.body && loud.body > usual.body - UNDER.body;
    let edge = up.edge >= RISE.edge && loud.edge > usual.edge - UNDER.edge;
    (body || edge) && loud.body > NOTHING
}

/// A stroke heard on a mic: where it begins, and how loud it is.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Stroke {
    at: f64,
    body: f64,
}

/// The strokes of a class whose middle one is `usual` that begin near `at`.
fn strokes(heard: &Heard, at: f64, usual: Loud) -> Vec<Stroke> {
    let steps = ((REACH + AFTER.1) / 0.001) as i32;
    let time = |ms: &i32| at + f64::from(*ms) * 0.001;
    let rising: Vec<i32> = (-steps..=steps).filter(|ms| struck(heard, time(ms), usual)).collect();
    // One stroke rises at every moment around it.
    rising
        .chunk_by(|a, b| b - a == 1)
        .filter_map(|run| begins(heard, run.iter().map(time)))
        .filter(|start| (start - at).abs() <= REACH)
        .map(|start| Stroke {
            at: start,
            body: loudest(heard, start + AFTER.0, start + AFTER.1).body,
        })
        .collect()
}

/// Where the stroke begins that rises at each of `moments`.
fn begins(heard: &Heard, moments: impl Iterator<Item = f64> + Clone) -> Option<f64> {
    let (clearest, up, _) = moments
        .clone()
        .map(|t| {
            let (loud, up) = rise(heard, t);
            (t, up, loud.body + up.body.max(up.edge))
        })
        .max_by(|a, b| a.2.total_cmp(&b.2))?;
    if up.body >= CLEAR {
        let start = hits_dsp::attack::attack_start(&heard.samples, heard.rate, heard.index(clearest)?);
        return Some(heard.time(start));
    }
    // It rises until it is itself what sounded before.
    moments.last().map(|last| last + AFTER.0)
}

/// Which of `strokes` a marker at `at` was meant for: the nearest of those
/// about as loud as the loudest.
fn nearest(strokes: &[Stroke], at: f64) -> Option<f64> {
    let loudest = strokes.iter().map(|stroke| stroke.body).max_by(f64::total_cmp)?;
    strokes
        .iter()
        .filter(|stroke| stroke.body >= loudest - BESIDE)
        .map(|stroke| stroke.at)
        .min_by(|a, b| (a - at).abs().total_cmp(&(b - at).abs()))
}

/// How loud what's struck at `at` is on a mic that plays `items`.
fn loud_at(media: &MediaStoreRef, items: &[Item], at: f64) -> Result<Loud, RequestError> {
    let (from, to) = (at + AFTER.0, at + AFTER.1);
    Ok(loudest(&audio::hear(media, items, (from, to))?, from, to))
}

/// How loud the middle one of `events` is on a mic that plays `items`.
fn middle(media: &MediaStoreRef, items: &[Item], events: &[&Event]) -> Result<Loud, RequestError> {
    let loud = events
        .iter()
        .map(|event| loud_at(media, items, event.at))
        .collect::<Result<Vec<_>, _>>()?;
    let middle = |of: fn(&Loud) -> f64| {
        let mut all: Vec<f64> = loud.iter().map(of).filter(|db| *db > NOTHING).collect();
        all.sort_by(f64::total_cmp);
        all.get(all.len() / 2).copied().unwrap_or(NOTHING)
    };
    Ok(Loud {
        body: middle(|l| l.body),
        edge: middle(|l| l.edge),
    })
}

/// A mic of a drum, with what it plays of what was recorded.
struct Mic {
    track: TrackId,
    items: Vec<Item>,
    /// The drum's middle stroke on it.
    usual: Loud,
}

/// A class, its markers and its mics.
struct Drum<'e> {
    events: Vec<&'e Event>,
    mics: Vec<Mic>,
}

impl<'e> Drum<'e> {
    fn of(
        media: &MediaStoreRef,
        song: &Song,
        group: &EditGroup,
        class: &ClassLabel,
        events: Vec<&'e Event>,
    ) -> Result<Drum<'e>, RequestError> {
        let mut mics = Vec::new();
        for track in group.sources(class) {
            let items = song.source_items(track);
            let usual = middle(media, &items, &events)?;
            mics.push(Mic {
                track: track.track,
                items,
                usual,
            });
        }
        Ok(Drum { events, mics })
    }

    /// Its strokes nearest `at` that `beside` isn't struck near.
    fn alone(&self, beside: &[&Event], at: f64) -> Vec<&'e Event> {
        let is_alone = |event: &&Event| beside.iter().all(|other| (other.at - event.at).abs() > REACH);
        let mut alone: Vec<&Event> = self.events.iter().copied().filter(is_alone).collect();
        alone.sort_by(|a, b| (a.at - at).abs().total_cmp(&(b.at - at).abs()));
        alone.truncate(ALONE);
        alone
    }
}

/// A group's drums, to be listened to.
struct Kit<'e> {
    media: &'e MediaStoreRef,
    group: &'e EditGroup,
    drums: BTreeMap<&'e ClassLabel, Drum<'e>>,
}

impl<'e> Kit<'e> {
    fn of(media: &'e MediaStoreRef, song: &Song, group: &'e EditGroup) -> Result<Kit<'e>, RequestError> {
        let mut classes: BTreeMap<&ClassLabel, Vec<&Event>> = BTreeMap::new();
        for event in &group.events {
            classes.entry(&event.class).or_default().push(event);
        }
        let drums = classes
            .into_iter()
            .map(|(class, events)| Ok((class, Drum::of(media, song, group, class, events)?)))
            .collect::<Result<_, RequestError>>()?;
        Ok(Kit { media, group, drums })
    }

    /// The stroke the marker of `event` was meant for, on the first mic of
    /// its drum that has one: `heard` is what each hears around it.
    fn meant(&self, drum: &Drum<'_>, event: &Event, heard: &[Heard]) -> Result<Option<f64>, RequestError> {
        for (mic, heard) in drum.mics.iter().zip(heard) {
            let mut own = Vec::new();
            for stroke in strokes(heard, event.at, mic.usual) {
                // One with a marker already is that marker's.
                let free = self.group.marker_moved(&event.id, stroke.at).is_ok();
                if free && !self.is_bleed(drum, mic, stroke)? {
                    own.push(stroke);
                }
            }
            if let Some(near) = nearest(&own, event.at) {
                return Ok(Some(near));
            }
        }
        Ok(None)
    }

    /// Whether `stroke`, heard on a `mic` of `drum`, is another's: one that
    /// is struck there, louder on a mic of its own, and heard in this one
    /// about as loud when it is alone. Two struck together are louder.
    fn is_bleed(&self, drum: &Drum<'_>, mic: &Mic, stroke: Stroke) -> Result<bool, RequestError> {
        // Percussion is played over: what sounds with it is no bleed.
        if self.group.preset.name == "percussion" {
            return Ok(false);
        }
        let struck_there = |event: &&&Event| (event.at - stroke.at).abs() <= TOGETHER;
        for other in self.drums.values().filter(|other| !std::ptr::eq(*other, drum)) {
            let Some(event) = other.events.iter().find(struck_there) else {
                continue;
            };
            let on_its_own = other
                .mics
                .iter()
                .map(|own| loud_at(self.media, &own.items, event.at))
                .collect::<Result<Vec<_>, _>>()?;
            if on_its_own.iter().all(|loud| loud.body <= stroke.body) {
                continue;
            }
            let alone = other.alone(&drum.events, stroke.at);
            if alone.is_empty() || stroke.body <= middle(self.media, &mic.items, &alone)?.body + OVER {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// The markers of `group` with no hit under them.
///
/// # Errors
///
/// Media that can't be read.
pub fn no_hit(
    media: &MediaStoreRef,
    song: &Song,
    group: &EditGroup,
    span: Option<Span>,
    limit: Option<u32>,
) -> Result<NoHits, RequestError> {
    let as_cut = comps::as_cut(song, group);
    let cut = as_cut.group(group.id)?;
    let playing = song.playing(group);
    let kit = Kit::of(media, &as_cut, cut)?;
    let mut found = NoHits::default();
    for (class, drum) in &kit.drums {
        // Nothing hears this class: there is nothing to say of its markers.
        let Some(first) = drum.mics.first() else {
            continue;
        };
        let asked = drum.events.iter().filter(|event| event.origin != Origin::Approved);
        for event in asked {
            let Some(plays) = playing.plays(event).filter(|t| span.is_none_or(|s| s.contains(*t))) else {
                continue;
            };
            found.heard += 1;
            let around = |mic: &Mic| audio::hear(media, &mic.items, (event.at - AROUND, event.at + AROUND));
            let heard = drum.mics.iter().map(around).collect::<Result<Vec<_>, _>>()?;
            if drum.mics.iter().zip(&heard).any(|(mic, heard)| struck(heard, event.at, mic.usual)) {
                continue;
            }
            let near = kit.meant(drum, event, &heard)?;
            let track = detect::source_at(&as_cut, cut, class, event.at).map_or(first.track, |t| t.track);
            found.markers.push(NoHit {
                event: event.id.clone(),
                class: (*class).clone(),
                track,
                at: event.at,
                plays,
                count: written::counted(song, plays),
                nearest_ms: near.map(|near| (near - event.at) * 1000.0),
            });
        }
    }
    found.markers.sort_by(|a, b| a.plays.total_cmp(&b.plays));
    found.count = u32::try_from(found.markers.len()).unwrap_or(u32::MAX);
    found.markers.truncate(limit.unwrap_or(LISTED) as usize);
    Ok(found)
}
