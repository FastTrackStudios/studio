//! A key track made from the signal tracks, where a take's key heard
//! nothing (old `engine-edit/src/trigger_from_mics.rs` at `6985ad98f`,
//! with its tests).
//!
//! A class's key track (a drum's trigger) keys its gate. On a take whose
//! key is dead — a pickup off, a cable out — the gate never opens, and a
//! comp that plays that take silences the class. The events are there all
//! the same: the detector read them off the class's signal tracks (its
//! close mics) and wrote each on every recording of the class, the dead
//! key's too. So the key is made from them.
//!
//! **What changed:** the old engine wrote the made trigger as audio, a WAV
//! of 1 ms clicks in the song's `Media` folder. The owner has decided
//! triggers are MIDI, so a made key is [`GeneratedNote`]s — one a click, on
//! the class's note, [`CLICK_SECS`] long, at the velocity of
//! [`CLICK_PEAK`] — written on the key track through the MIDI item
//! contract. The selection rules are the old ones unchanged.
//!
//! A take may have no key at all (recorded in another session): there the
//! key is made from the take's own sure signal events, and the key track
//! given an item for each of the signal track's it has none for
//! ([`uncovered`]).

use std::path::{Path, PathBuf};

use editing::{Event, Flag, GeneratedNote, Heard, Origin};
use track::TrackId;

/// How sure a signal-only event must be to become a click: below it, an
/// event the detector doubted (bleed it could not refuse) would open the
/// gate on another class.
pub const MIN_CONFIDENCE: f64 = 0.5;

/// A click's length, seconds: long enough for a gate's detector to see,
/// far shorter than any stroke.
pub const CLICK_SECS: f64 = 0.001;

/// A click's peak (of full scale): well over any gate threshold fitted to
/// a key, under full scale. As a note, its velocity ([`click_velocity`]).
pub const CLICK_PEAK: f32 = 0.9;

/// What a made key's file or item is called after the one it stands for
/// (old name kept, so files made before still read as made).
const SUFFIX: &str = " (from mics)";

fn by_key(event: &Event) -> bool {
    matches!(event.heard, Heard::Both | Heard::Key)
}

fn by_signal(event: &Event) -> bool {
    matches!(event.heard, Heard::Both | Heard::Signal)
}

/// Where `class`'s events are in a recording whose key heard none of them:
/// the signal-heard events sure enough to key a gate, in order. `None`
/// when the key heard any (it works here) or the signal tracks heard none
/// (nothing to make).
#[must_use]
pub fn dead_key_events(events: &[Event], class: &str) -> Option<Vec<f64>> {
    let mut heard_by_key = false;
    let mut at: Vec<f64> = Vec::new();
    for event in events.iter().filter(|e| e.class.as_str() == class) {
        heard_by_key |= by_key(event);
        if by_signal(event) && !event.has(Flag::Bleed) && event.confidence >= MIN_CONFIDENCE {
            at.push(event.at);
        }
    }
    if heard_by_key || at.is_empty() {
        return None;
    }
    at.sort_by(f64::total_cmp);
    Some(at)
}

/// A click's velocity: [`CLICK_PEAK`] of 127.
#[must_use]
pub fn click_velocity() -> u8 {
    (f64::from(CLICK_PEAK) * 127.0).round() as u8
}

/// A click at each of `at` (seconds) as a note on `track`, `pitch`:
/// [`CLICK_SECS`] long at [`click_velocity`] — a key's spike, as MIDI.
/// (The old `clicks` wrote the same spikes as audio.)
#[must_use]
pub fn clicks(at: &[f64], track: TrackId, pitch: u8) -> Vec<GeneratedNote> {
    at.iter()
        .filter(|t| **t >= 0.0)
        .map(|&at| GeneratedNote {
            track,
            at,
            length: CLICK_SECS,
            pitch,
            velocity: click_velocity(),
        })
        .collect()
}

/// The name a key made for `source` (a recording, as the project names
/// it) is given: its stem and the suffix.
#[must_use]
pub fn made_name(source: &str) -> String {
    let file = source.rsplit_once('/').map_or(source, |(_, f)| f);
    let stem = file.rsplit_once('.').map_or(file, |(s, _)| s);
    format!("{stem}{SUFFIX}.wav")
}

/// Whether an event is sure enough to key a gate: placed or checked by
/// hand, or heard by a signal track, not bleed, and not doubted.
#[must_use]
pub fn is_sure(event: &Event) -> bool {
    event.origin != Origin::Auto || (by_signal(event) && !event.has(Flag::Bleed) && event.confidence >= MIN_CONFIDENCE)
}

/// `class`'s sure events among `events` (a signal recording's), in order:
/// what a key made for a take that has none clicks at.
#[must_use]
pub fn sure_events(events: &[Event], class: &str) -> Vec<f64> {
    let mut at: Vec<f64> = events
        .iter()
        .filter(|e| e.class.as_str() == class && is_sure(e))
        .map(|e| e.at)
        .collect();
    at.sort_by(f64::total_cmp);
    at
}

/// An item's lane and where it plays: `(lane, from, to)`, seconds.
pub type Placed = (Option<u32>, f64, f64);

/// How much of a signal item the key's items on its lane must cover for
/// it to have a key there.
const COVERED: f64 = 0.9;

/// Which of `signal` (a class's signal track's items) no item of `key`
/// (its key track's) on the same lane covers ([`COVERED`] of its length):
/// where the take that plays has no key.
#[must_use]
pub fn uncovered(signal: &[Placed], key: &[Placed]) -> Vec<usize> {
    signal
        .iter()
        .enumerate()
        .filter(|&(_, &(lane, from, to))| {
            let length = to - from;
            let mut spans: Vec<(f64, f64)> = key
                .iter()
                .filter(|t| t.0 == lane && t.2 > from && t.1 < to)
                .map(|t| (t.1.max(from), t.2.min(to)))
                .collect();
            spans.sort_by(|a, b| a.0.total_cmp(&b.0));
            let covered: f64 = merged(&spans).iter().map(|(a, b)| b - a).sum();
            length > 0.0 && covered < COVERED * length
        })
        .map(|(i, _)| i)
        .collect()
}

/// How far apart two stretches may be and still be one, seconds.
const JOINED: f64 = 0.010;

/// `spans` (in order of start) joined where they meet or overlap.
#[must_use]
pub fn merged(spans: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = Vec::new();
    for &(from, to) in spans {
        match out.last_mut() {
            Some(last) if from <= last.1 + JOINED => last.1 = last.1.max(to),
            _ => out.push((from, to)),
        }
    }
    out
}

/// Where a file called `name` goes in `dir` without writing over one
/// there: `name`, else `<stem> 2.<ext>`, `<stem> 3.<ext>`, … — a made file
/// is never overwritten, so an older version of the song still plays the
/// one it was made with.
#[must_use]
pub fn fresh(dir: &Path, name: &str) -> PathBuf {
    let (stem, ext) = name.rsplit_once('.').unwrap_or((name, "wav"));
    std::iter::once(dir.join(name))
        .chain((2_u32..).map(|n| dir.join(format!("{stem} {n}.{ext}"))))
        .find(|p| !p.exists())
        .unwrap_or_else(|| dir.join(name))
}

#[cfg(test)]
mod tests;
