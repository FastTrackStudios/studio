//! A chart's MIDI as a pianist would play it: each chord a bass note (a
//! slash chord's own: its symbol names it, its notes don't) and a
//! close voicing in the middle of the keyboard, every chord's voicing the
//! one nearest the chord before (the voices move as little as they can),
//! the melodies as written. The chart's own MIDI is notation (each chord
//! in root position, its root in octave 4); this is what's heard.

use std::collections::BTreeMap;

use midi_item::{Body, MidiItem, Note, NoteId, TextKind};

use crate::MELODY_CHANNEL;

/// Where a chord's bass note goes: D2 to C#3.
const BASS: std::ops::RangeInclusive<u8> = 38..=49;
/// Where a voicing's lowest note may sit: E3 to E4.
const LOWEST: std::ops::RangeInclusive<u8> = 52..=64;
/// A voicing's top note no higher than this (E5).
const HIGHEST: u8 = 76;
/// Where a first chord's voicing is centred (D4).
const CENTRE: f64 = 62.0;

/// `item` voiced for the piano: its chords (channel 0) as bass and voicing,
/// its melodies (channel [`MELODY_CHANNEL`] on) kept. Muted notes stay
/// silent; nothing but notes is carried.
#[must_use]
pub fn piano(item: &MidiItem) -> MidiItem {
    let mut out = MidiItem::new();
    out.length = item.length;
    let mut chords: BTreeMap<i64, Vec<&Note>> = BTreeMap::new();
    let mut next = 0u64;
    let mut add = |out: &mut MidiItem, note: Note| {
        out.notes.insert(NoteId(next), note);
        next += 1;
    };
    for note in item.notes.values().filter(|note| !note.muted) {
        if note.channel >= MELODY_CHANNEL {
            add(&mut out, Note { spelling: None, ..*note });
        } else {
            chords.entry(note.start).or_default().push(note);
        }
    }
    // Each chord's symbol, where it starts: a slash chord's bass.
    let symbols: BTreeMap<i64, &str> = item
        .events
        .values()
        .filter_map(|event| match &event.body {
            Body::Text {
                kind: TextKind::Text,
                text,
            } => Some((event.at, text.as_str())),
            _ => None,
        })
        .collect();
    let mut last: Option<Vec<u8>> = None;
    for (start, tones) in chords {
        let length = tones.iter().map(|note| note.length).max().unwrap_or(1);
        let velocity = tones.iter().map(|note| note.velocity).max().unwrap_or(80);
        let lowest = tones.iter().map(|note| note.pitch).min().unwrap_or(48);
        let class = symbols.get(&start).and_then(|symbol| slash_bass(symbol)).unwrap_or(lowest % 12);
        let bass = in_range(class, &BASS);
        add(&mut out, Note::new(start, length, bass, scale(velocity, 0.9)));
        let mut classes: Vec<u8> = tones.iter().map(|note| note.pitch % 12).collect();
        classes.sort_unstable();
        classes.dedup();
        let voicing = voice(&classes, last.as_deref());
        for pitch in &voicing {
            add(&mut out, Note::new(start, length, *pitch, scale(velocity, 0.8)));
        }
        last = Some(voicing);
    }
    out
}

/// The pitch class a slash chord's symbol puts in the bass (`G/B`: B,
/// `D/F#`: F#); none for a symbol with no lettered bass.
fn slash_bass(symbol: &str) -> Option<u8> {
    let (_, bass) = symbol.rsplit_once('/')?;
    let mut chars = bass.trim().chars();
    let natural: i8 = match chars.next()? {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let shift: i8 = chars
        .map(|c| match c {
            '#' | '♯' => 1,
            'b' | '♭' => -1,
            _ => 0,
        })
        .sum();
    Some((natural + shift).rem_euclid(12) as u8)
}

/// Pitch class `class` in `range` (its first octave there).
fn in_range(class: u8, range: &std::ops::RangeInclusive<u8>) -> u8 {
    (*range.start()..=*range.end())
        .find(|pitch| pitch % 12 == class)
        .unwrap_or(*range.start())
}

fn scale(velocity: u8, by: f64) -> u8 {
    ((f64::from(velocity) * by).round() as u8).clamp(1, 127)
}

/// The close voicings of `classes` (each pitch class once, stacked upward
/// from each of them in turn, the lowest in [`LOWEST`]), and of those the
/// one nearest `last` (else centred on [`CENTRE`]).
fn voice(classes: &[u8], last: Option<&[u8]>) -> Vec<u8> {
    let mut candidates = Vec::new();
    for first in 0..classes.len() {
        let order: Vec<u8> = classes[first..].iter().chain(&classes[..first]).copied().collect();
        for low in LOWEST {
            if low % 12 != order[0] {
                continue;
            }
            let mut stack = vec![low];
            for class in &order[1..] {
                let below = *stack.last().expect("one at least");
                let next = (below + 1..=below + 12).find(|pitch| pitch % 12 == *class).expect("in an octave");
                stack.push(next);
            }
            if stack.last().is_some_and(|top| *top <= HIGHEST) {
                candidates.push(stack);
            }
        }
    }
    let cost = |voicing: &Vec<u8>| -> f64 {
        match last {
            Some(last) if !last.is_empty() => voicing
                .iter()
                .map(|pitch| {
                    last.iter()
                        .map(|was| (f64::from(*pitch) - f64::from(*was)).abs())
                        .fold(f64::INFINITY, f64::min)
                })
                .sum(),
            _ => (voicing.iter().map(|pitch| f64::from(*pitch)).sum::<f64>() / voicing.len() as f64 - CENTRE).abs(),
        }
    };
    candidates
        .into_iter()
        .min_by(|a, b| cost(a).total_cmp(&cost(b)))
        .unwrap_or_else(|| classes.iter().map(|class| in_range(*class, &LOWEST)).collect())
}
