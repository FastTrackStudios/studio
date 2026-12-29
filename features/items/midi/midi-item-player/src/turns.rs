//! Whose turn it is among a drum's alternate samples, for every written
//! note: from the notes around it alone, so the same passage sounds the same
//! wherever playing starts, and an edit is heard nearby only.
//!
//! The turns of one key count up from hit to hit. They start again where
//! the pause before a hit is the longest among [`AROUND`] hits on either
//! side: a repeat there, which two alternates can't always avoid, is after a
//! pause. In a steady passage the pauses are equal, and the notes' ids decide.

use std::collections::BTreeMap;

use midi::Turn;

use crate::{NoteSource, Span};

/// How many hits on either side are looked at. Two starts are further apart
/// than this.
const AROUND: usize = 12;

/// Pauses this close are the same: how evenly a hand, or a tempo's rounding,
/// plays them. In parts of a second.
const SAME: i64 = 50;

/// How a pause compares with another: its length, then the note's own
/// number, then (one bar copied many times has the same notes) its item's.
type Pause = (i64, u64, u64);

/// The turn of each of `notes`, in their order. `rate` is in frames a second.
pub(crate) fn turns(notes: &[Span], rate: u32) -> Vec<Turn> {
    let mut keys: BTreeMap<(u8, u8), Vec<usize>> = BTreeMap::new();
    for (at, note) in notes.iter().enumerate() {
        keys.entry((note.channel, note.pitch)).or_default().push(at);
    }
    let mut turns = vec![Turn::default(); notes.len()];
    for mut hits in keys.into_values() {
        hits.sort_by_key(|&at| (notes[at].start, notes[at].source));
        let pauses = pauses(&hits, notes, rate);
        let mut last: Option<u16> = None;
        for (n, &at) in hits.iter().enumerate() {
            let around = &pauses[n.saturating_sub(AROUND)..(n + AROUND + 1).min(pauses.len())];
            let turn = match last {
                Some(last) if around.iter().any(|other| *other > pauses[n]) => Turn::next(last.wrapping_add(1)),
                // The id's low bits: any pool takes a different one of its
                // alternates for each.
                last => Turn::again(mixed(notes[at].source) as u16 & 0x0fff, last),
            };
            last = Some(turn.number());
            turns[at] = turn;
        }
    }
    turns
}

fn pauses(hits: &[usize], notes: &[Span], rate: u32) -> Vec<Pause> {
    let same = (i64::from(rate) / SAME).max(1);
    let before = |n: usize| match n.checked_sub(1) {
        Some(before) => (notes[hits[n]].start - notes[hits[before]].start) / same,
        None => i64::MAX,
    };
    let source = |n: usize| notes[hits[n]].source;
    (0..hits.len())
        .map(|n| (before(n), mixed(source(n)), mix(source(n).item)))
        .collect()
}

/// A number of the note's own that says nothing of its place: not its item's
/// id, which a cut changes, nor when it plays, which a ripple does.
fn mixed(source: NoteSource) -> u64 {
    mix(source.note ^ mix(source.lap as u64))
}

/// Every bit of `of` in every bit of the result (splitmix64).
fn mix(of: u64) -> u64 {
    let mut x = of.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}
