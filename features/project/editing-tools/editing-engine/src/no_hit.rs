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
/// A stroke begins at a marker when it begins this near it, s.
const AT: f64 = 0.006;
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

/// Where the clearest stroke near `at` begins that no marker of `others` is
/// on already.
fn nearest(heard: &Heard, at: f64, usual: Loud, others: &[f64]) -> Option<f64> {
    let steps = (REACH / 0.001) as i32;
    let best = (-steps..=steps)
        .map(|ms| at + f64::from(ms) * 0.001)
        .filter(|t| struck(heard, *t, usual))
        .map(|t| {
            let (loud, up) = rise(heard, t);
            (t, loud.body + up.body.max(up.edge))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))?
        .0;
    let start = hits_dsp::attack::attack_start(&heard.samples, heard.rate, heard.index(best)?);
    let start = heard.time(start);
    others.iter().all(|other| (other - start).abs() > AT).then_some(start)
}

/// A class's mics, with what each plays of what was recorded.
struct Mics {
    on: Vec<(TrackId, Vec<Item>)>,
    /// Its middle stroke on each.
    usual: Vec<Loud>,
}

impl Mics {
    fn of(media: &MediaStoreRef, song: &Song, group: &EditGroup, class: &ClassLabel, events: &[&Event]) -> Result<Mics, RequestError> {
        let on: Vec<(TrackId, Vec<Item>)> = group.sources(class).map(|t| (t.track, song.source_items(t))).collect();
        let mut usual = Vec::new();
        for (_, items) in &on {
            let mut loud = Vec::new();
            for event in events {
                let heard = audio::hear(media, items, (event.at + AFTER.0, event.at + AFTER.1))?;
                loud.push(loudest(&heard, event.at + AFTER.0, event.at + AFTER.1));
            }
            let middle = |of: fn(&Loud) -> f64| {
                let mut all: Vec<f64> = loud.iter().map(of).filter(|db| *db > NOTHING).collect();
                all.sort_by(f64::total_cmp);
                all.get(all.len() / 2).copied().unwrap_or(NOTHING)
            };
            usual.push(Loud {
                body: middle(|l| l.body),
                edge: middle(|l| l.edge),
            });
        }
        Ok(Mics { on, usual })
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
    let mut classes: BTreeMap<&ClassLabel, Vec<&Event>> = BTreeMap::new();
    for event in &cut.events {
        classes.entry(&event.class).or_default().push(event);
    }
    let mut found = NoHits::default();
    for (class, events) in classes {
        let mics = Mics::of(media, &as_cut, cut, class, &events)?;
        // Nothing hears this class: there is nothing to say of its markers.
        if mics.on.is_empty() {
            continue;
        }
        let asked = events.iter().filter(|event| event.origin != Origin::Approved);
        for event in asked {
            let Some(plays) = playing.plays(event).filter(|t| span.is_none_or(|s| s.contains(*t))) else {
                continue;
            };
            found.heard += 1;
            let around = |items: &[Item]| audio::hear(media, items, (event.at - REACH - 0.030, event.at + REACH + 0.030));
            let heard = mics.on.iter().map(|(_, items)| around(items)).collect::<Result<Vec<_>, _>>()?;
            let each = || heard.iter().zip(&mics.usual);
            if each().any(|(heard, usual)| struck(heard, event.at, *usual)) {
                continue;
            }
            let others: Vec<f64> = events.iter().filter(|other| other.id != event.id).map(|other| other.at).collect();
            let near = each().find_map(|(heard, usual)| nearest(heard, event.at, *usual, &others));
            let track = detect::source_at(&as_cut, cut, class, event.at).map_or(mics.on[0].0, |t| t.track);
            found.markers.push(NoHit {
                event: event.id.clone(),
                class: class.clone(),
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
