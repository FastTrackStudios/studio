//! Stems turned by hand (`-up`, `-down`), as MuseScore's X.

use std::collections::BTreeSet;
use std::ops::Range;

use chord_chart::chart::melody::{beams, stem_up};

use super::input::{Outcome, Score};
use super::music::{Bar, Event, EventKind, STEMS, TICKS_PER_WHOLE};
use super::notes::{Pick, bits, marked_notes};

/// The stems of `picks` turned the other way: by hand, or by none when that
/// is the way they go by themselves. Notes under one beam turn together, by
/// a mark on the first of them picked.
pub(super) fn flip(score: &mut Score, picks: &[Pick]) -> Result<Outcome, String> {
    let [up, down] = STEMS.map(|name| bits(&[name]));
    let mut turned = BTreeSet::new();
    for (voice, bar, i) in marked_notes(score, picks, "stem")? {
        let group = joined(&score.voice_bars(voice)[bar], i);
        if !turned.insert((voice, bar, group.start)) {
            continue;
        }
        let itself = goes_up(score, voice, bar, group.clone());
        let events = &mut score.line_mut(voice)[bar].events;
        let by_hand = events[group.clone()]
            .iter()
            .map(|event| event.marks & (up | down))
            .find(|stem| *stem != 0);
        let turn_up = !by_hand.map_or(itself, |stem| stem & up != 0);
        for event in &mut events[group] {
            event.marks &= !(up | down);
        }
        if turn_up != itself {
            events[i].marks |= if turn_up { up } else { down };
        }
    }
    let changed: BTreeSet<usize> = turned.into_iter().map(|(_, bar, _)| bar).collect();
    Ok(Outcome::bars(changed.into_iter().collect()))
}

/// Whether the stem over the notes `group` of `voice` goes up by itself: as
/// its voice's do in a bar of several, else by where they are on the staff.
fn goes_up(score: &Score, voice: u8, bar: usize, group: Range<usize>) -> bool {
    let line = &score.voice_bars(voice)[bar];
    let beside = |other: u8| score.voice_bars(other).get(bar).is_some_and(|line| line.written && !line.cue);
    if line.cue {
        return true;
    }
    if voice > 0 {
        return false;
    }
    let middle = score.middle.step();
    let notes = line.events[group].iter().flat_map(Event::notes);
    (1..4).any(beside) || stem_up(notes.map(|pitch| pitch.step() - middle).sum())
}

/// The notes of `bar` under one beam with note `i`, as the page beams them:
/// the beam written by hand, else its beat's.
fn joined(bar: &Bar, i: usize) -> Range<usize> {
    let starts = bar.starts();
    let by_hand = beams(bar.events.iter().map(|event| event.beam));
    let short = |event: &Event| event.kind != EventKind::Rest && event.duration.value.lilypond() >= 8;
    let beam = |n: usize| match by_hand.iter().position(|(first, last)| (*first..=*last).contains(&n)) {
        Some(beam) => (true, beam as u32),
        None => (false, beat_of(bar, &starts, n)),
    };
    let with = |n: &usize| short(&bar.events[*n]) && beam(*n) == beam(i);
    if !with(&i) {
        return i..i + 1;
    }
    let first = (0..i).rev().take_while(with).last().unwrap_or(i);
    let last = (i..bar.events.len()).take_while(with).last().unwrap_or(i);
    first..last + 1
}

/// The beat whose beam note `n` of `bar` is under: half a bar of 6/8, and
/// two beats of plain eighths in half a bar of 4/4 as one.
fn beat_of(bar: &Bar, starts: &[u32], n: usize) -> u32 {
    let eighth = TICKS_PER_WHOLE / 8;
    let beats = bar.length / bar.beat;
    if (beats, bar.beat) == (6, eighth) {
        return starts[n] / (3 * eighth);
    }
    let beat = starts[n] / bar.beat;
    let plain = |beat: u32| {
        let inside: Vec<usize> = (0..starts.len()).filter(|n| starts[*n] / bar.beat == beat).collect();
        let is_eighth = |event: &Event| event.kind != EventKind::Rest && event.duration.ticks() == eighth;
        inside.len() == 2 && starts[inside[0]] == beat * bar.beat && inside.iter().all(|n| is_eighth(&bar.events[*n]))
    };
    // The other beat of its half of the bar.
    let other = beat ^ 1;
    if (beats, bar.beat) == (4, 2 * eighth) && plain(beat) && plain(other) {
        beat.min(other)
    } else {
        beat
    }
}
