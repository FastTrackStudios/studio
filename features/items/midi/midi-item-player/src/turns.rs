//! Whose turn it is among a drum's alternate recordings, for every written
//! note: from the notes around it alone, so the same passage sounds the same
//! wherever playing starts, and an edit is heard nearby only.
//!
//! A key's turns begin again where the pause before a hit is the longest
//! among [`AROUND`] hits on either side: what two alternates can't avoid
//! there, the same one twice, is after a pause. In a steady passage the
//! pauses are equal, and the notes' ids decide.

use std::collections::BTreeMap;

use midi::Turn;

use crate::{NoteSource, Span};

/// How many hits on either side are looked at.
const AROUND: usize = 12;

/// The hits from one beginning to the next at most: what a [`Turn`] holds.
const LONGEST: usize = Turn::LONGEST_RUN;

/// Pauses this close are the same, in microseconds: how evenly a hand plays
/// them.
const SAME: i64 = 20_000;

/// Pauses are told apart this far, in microseconds, before a whole number of
/// [`SAME`]. That is a length music has (a sixteenth at 150), and a frame's
/// rounding would put its pauses now on one side of it and now on the other.
const ASIDE: i64 = 3_137;

/// How a pause compares with another: its length, then the note's own
/// number, then (one bar copied many times has the same notes) its item's.
type Pause = (i64, u64, u64);

/// Give each of `notes` its turn. `rate` is in frames a second.
pub(crate) fn give(notes: &mut [Span], rate: u32) {
    let mut keys: BTreeMap<(u8, u8), Vec<usize>> = BTreeMap::new();
    for (at, note) in notes.iter().enumerate() {
        keys.entry((note.channel, note.pitch)).or_default().push(at);
    }
    for mut hits in keys.into_values() {
        hits.sort_by_key(|&at| (notes[at].start, notes[at].source));
        let begins = begins(&pauses(&hits, notes, rate));
        let mut last: Option<(Turn, u8)> = None;
        for (&at, begins) in hits.iter().zip(begins) {
            let number = number(notes[at].source);
            let turn = match last {
                None => Turn::first(number),
                Some((last, velocity)) => {
                    let next = if begins { None } else { last.next(velocity) };
                    next.unwrap_or_else(|| last.again(velocity, number))
                }
            };
            notes[at].turn = turn;
            last = Some((turn, notes[at].velocity));
        }
    }
}

/// Which hits a key's turns begin again at, from the pause before each.
/// Between two of them it is never less than [`AROUND`] hits, nor more than
/// [`LONGEST`]: a longer stretch is divided evenly.
fn begins(pauses: &[Pause]) -> Vec<bool> {
    let hits = pauses.len();
    let longest = |n: &usize| {
        let around = &pauses[n.saturating_sub(AROUND)..(n + AROUND + 1).min(hits)];
        around.iter().all(|other| *other <= pauses[*n])
    };
    let mut begins = vec![false; hits];
    let mut from = 0;
    for to in (1..hits).filter(longest).chain([hits]) {
        let stretch = to - from;
        let runs = stretch.div_ceil(LONGEST).max(1);
        for run in 0..runs {
            if let Some(begins) = begins.get_mut(from + run * stretch / runs) {
                *begins = true;
            }
        }
        from = to;
    }
    begins
}

fn pauses(hits: &[usize], notes: &[Span], rate: u32) -> Vec<Pause> {
    let before = |n: usize| match n.checked_sub(1) {
        Some(before) => {
            let frames = notes[hits[n]].start - notes[hits[before]].start;
            (frames * 1_000_000 / i64::from(rate.max(1)) + ASIDE) / SAME
        }
        None => i64::MAX,
    };
    let source = |n: usize| notes[hits[n]].source;
    (0..hits.len())
        .map(|n| (before(n), mixed(source(n)), mix(source(n).item)))
        .collect()
}

/// What a run beginning on that note takes turns from.
fn number(source: NoteSource) -> u16 {
    mixed(source) as u16 & 0x0fff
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
