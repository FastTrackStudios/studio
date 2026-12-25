//! A chart's MIDI as a pianist would play it: each chord a bass note (a
//! slash chord's own: its symbol names it, its notes don't) and a
//! close voicing in the middle of the keyboard, every chord's voicing the
//! one nearest the chord before (the voices move as little as they can),
//! the melodies as written. The chart's own MIDI is notation (each chord
//! in root position, its root in octave 4); this is what's heard.

use std::collections::BTreeMap;

use midi_item::{Body, MidiItem, Notation, NotationKind, Note, NoteId, TICKS_PER_QUARTER, TextKind};

use crate::{MELODY_CHANNEL, convention, names};

/// Where a chord's bass note goes: D2 to C#3.
const BASS: std::ops::RangeInclusive<u8> = 38..=49;
/// Where a voicing's lowest note may sit: E3 to E4.
const LOWEST: std::ops::RangeInclusive<u8> = 52..=64;
/// A voicing's top note no higher than this (E5).
const HIGHEST: u8 = 76;
/// Where a first chord's voicing is centred (D4).
const CENTRE: f64 = 62.0;

/// `item` voiced for the piano: its chords (channel 0) as bass and voicing,
/// its melodies (channel [`MELODY_CHANNEL`] on) kept. A staccato is short, a
/// tie one stroke, an off-beat late in swing. Muted notes stay silent;
/// nothing but notes is carried.
#[must_use]
pub fn piano(item: &MidiItem) -> MidiItem {
    let mut out = MidiItem::new();
    out.length = item.length;
    let felt = Swing::of(item);
    let said = |id: &NoteId, name: &str| item.notation.get(id).and_then(|all| all.iter().find(|n| n.name == name));
    let mut chords: BTreeMap<i64, Vec<(&NoteId, &Note)>> = BTreeMap::new();
    let mut played: Vec<Note> = Vec::new();
    // Where each melody's last note on a pitch is among `played`.
    // With whether its token ties it on (`C:42~`).
    let mut held: BTreeMap<(u8, u8), (usize, bool)> = BTreeMap::new();
    let mut melody: Vec<(&NoteId, &Note)> = Vec::new();
    for (id, note) in item.notes.iter().filter(|(_, note)| !note.muted) {
        if note.channel >= MELODY_CHANNEL {
            // Cue notes are another player's.
            if said(id, names::MELODY).is_none_or(|token| token.values.get(2).is_none()) {
                melody.push((id, note));
            }
        } else {
            chords.entry(note.start).or_default().push((id, note));
        }
    }
    melody.sort_by_key(|(_, note)| (note.start, note.pitch));
    for (id, note) in melody {
        let token = said(id, names::MELODY)
            .and_then(|token| token.values.get(1))
            .map_or("", String::as_str);
        let (start, end) = (felt.at(note.start), felt.at(note.end()));
        let tied_on = token.trim_start_matches('~').contains('~');
        // Tied from the one before, on either's token: that one goes on.
        if let Some((n, on)) = held.get_mut(&(note.channel, note.pitch))
            && (token.starts_with('~') || *on)
            && let Some(before) = played.get_mut(*n).filter(|before| before.end() == start)
        {
            before.length = end - before.start;
            *on = tied_on;
            continue;
        }
        let short = if token.contains("-!") {
            4
        } else if token.contains("-.") {
            2
        } else {
            1
        };
        held.insert((note.channel, note.pitch), (played.len(), tied_on));
        played.push(Note {
            spelling: None,
            start,
            length: ((end - start) / short).max(1),
            ..*note
        });
    }
    // Each chord's symbol, where it starts: a slash chord's bass.
    let symbols: BTreeMap<i64, &str> = item
        .events
        .values()
        .filter_map(|event| match &event.body {
            Body::Text {
                kind: TextKind::Text,
                text,
            } if !text.starts_with(convention::KEY_PREFIX) => Some((event.at, text.as_str())),
            _ => None,
        })
        .collect();
    let mut last: Option<Vec<u8>> = None;
    // The chord tied on to the next: where it ends, its symbol, and its first
    // note among `played`.
    let mut tied: Option<(i64, &str, usize)> = None;
    for (at, tones) in chords {
        let (start, end) = (
            felt.at(at),
            felt.at(at + tones.iter().map(|(_, note)| note.length).max().unwrap_or(1)),
        );
        let symbol = symbols.get(&at).copied().unwrap_or_default();
        let on_root = |wanted: &dyn Fn(&Notation) -> bool| {
            tones
                .iter()
                .any(|(id, _)| item.notation.get(id).is_some_and(|all| all.iter().any(wanted)))
        };
        let goes_on = on_root(&|n| n.name == names::RHYTHM && n.values.first().is_some_and(|rhythm| rhythm.ends_with('~')));
        if let Some((until, named, first)) = tied.take()
            && until == start
            && named == symbol
        {
            played[first..].iter_mut().for_each(|note| note.length = end - note.start);
            tied = goes_on.then_some((end, symbol, first));
            continue;
        }
        let length = if on_root(&|n| n.kind == NotationKind::Articulation && n.name == "staccato") {
            ((end - start) / 2).clamp(1, TICKS_PER_QUARTER / 4)
        } else {
            (end - start).max(1)
        };
        let velocity = tones.iter().map(|(_, note)| note.velocity).max().unwrap_or(80);
        let lowest = tones.iter().map(|(_, note)| note.pitch).min().unwrap_or(48);
        let numbered = tones.iter().find_map(|(id, _)| said(id, names::BASS)?.values.first()?.parse().ok());
        let class = slash_bass(symbol).or(numbered).unwrap_or(lowest % 12);
        let first = played.len();
        played.push(Note::new(start, length, in_range(class, &BASS), scale(velocity, 0.9)));
        let pitches: Vec<u8> = tones.iter().map(|(_, note)| note.pitch).collect();
        let voicing = voice(&classes(&pitches), last.as_deref());
        played.extend(voicing.iter().map(|pitch| Note::new(start, length, *pitch, scale(velocity, 0.8))));
        tied = goes_on.then_some((end, symbol, first));
        last = Some(voicing);
    }
    out.notes = (0..).map(NoteId).zip(played).collect();
    out
}

/// What [`piano`] plays of the chord starting at tick `at` of `item`: its bass
/// and its voicing, led to from the chords before it. Empty: no chord starts there.
#[must_use]
pub fn chord_at(item: &MidiItem, at: i64) -> Vec<u8> {
    let mut chords: BTreeMap<i64, Vec<u8>> = BTreeMap::new();
    for note in item.notes.values() {
        if !note.muted && note.channel < MELODY_CHANNEL && note.start <= at {
            chords.entry(note.start).or_default().push(note.pitch);
        }
    }
    let Some(tones) = chords.get(&at) else { return Vec::new() };
    let symbol = item.events.values().find_map(|event| match &event.body {
        Body::Text {
            kind: TextKind::Text,
            text,
        } if event.at == at && !text.starts_with(convention::KEY_PREFIX) => Some(text.as_str()),
        _ => None,
    });
    let lowest = tones.iter().min().copied().unwrap_or(48);
    let numbered = || {
        let its = |id: &NoteId| {
            item.notes
                .get(id)
                .is_some_and(|note| note.start == at && note.channel < MELODY_CHANNEL)
        };
        let bass = item.notation.iter().filter(|(id, _)| its(id)).flat_map(|(_, all)| all);
        bass.filter(|n| n.name == names::BASS).find_map(|n| n.values.first()?.parse().ok())
    };
    let class = symbol.and_then(slash_bass).or_else(numbered).unwrap_or(lowest % 12);
    let voicing = chords
        .values()
        .fold(None, |last: Option<Vec<u8>>, tones| Some(voice(&classes(tones), last.as_deref())));
    std::iter::once(in_range(class, &BASS)).chain(voicing.unwrap_or_default()).collect()
}

/// The pitch classes of `pitches`, each once, upward from C.
fn classes(pitches: &[u8]) -> Vec<u8> {
    let mut classes: Vec<u8> = pitches.iter().map(|pitch| pitch % 12).collect();
    classes.sort_unstable();
    classes.dedup();
    classes
}

/// Where the chart swings (`\swing = 0.66`): an off-beat eighth is that far
/// into its beat, where a beat is a quarter.
struct Swing {
    share: Option<f64>,
    /// Where it changes, and to what: none is straight.
    changes: Vec<(i64, Option<f64>)>,
    /// Where each bar starts, and whether its beat is a quarter.
    bars: Vec<(i64, bool)>,
}

impl Swing {
    fn of(item: &MidiItem) -> Swing {
        let mut swing = Swing {
            share: None,
            changes: Vec::new(),
            bars: Vec::new(),
        };
        for event in item.events.values() {
            let Body::Notation { notation } = &event.body else { continue };
            match (notation.name.as_str(), notation.values.as_slice()) {
                (names::SETTING, [name, value]) if name == "swing" => {
                    swing.share = value.parse().ok().filter(|share| *share > 0.5 && *share < 1.0)
                }
                (names::FEEL, [share]) => swing.changes.push((event.at, share.parse().ok())),
                (names::BAR, [meter, ..]) => swing.bars.push((event.at, meter.ends_with("/4"))),
                _ => {}
            }
        }
        swing.bars.sort_unstable();
        swing.changes.sort_by_key(|(from, _)| *from);
        swing
    }

    /// Where what is written at `at` is played.
    fn at(&self, at: i64) -> i64 {
        let changed = self.changes.iter().rev().find(|(from, _)| *from <= at);
        let Some(share) = changed.map_or(self.share, |(_, share)| *share) else {
            return at;
        };
        // A later pass of a bar has no event: it is on the same clock.
        let (bar, quarters) = self
            .bars
            .partition_point(|(from, _)| *from <= at)
            .checked_sub(1)
            .map_or((0, true), |n| self.bars[n]);
        let into = (at - bar).rem_euclid(TICKS_PER_QUARTER);
        if quarters && into == TICKS_PER_QUARTER / 2 {
            at - into + (share * TICKS_PER_QUARTER as f64).round() as i64
        } else {
            at
        }
    }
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
