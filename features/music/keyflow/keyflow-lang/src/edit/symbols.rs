//! One chord symbol of a chart taken out, put on another beat, or moved
//! there: what Normal mode's cut, paste and drag do to a [`Score`].

use std::ops::Range;

use super::chords::{ChordBar, Slot};
use super::input::{Outcome, Pos, Score};

/// Where an edit of `bar` is written: the bar it plays again, or itself.
#[must_use]
pub fn written_bar(score: &Score, bar: usize) -> usize {
    score.replays.get(bar).copied().flatten().unwrap_or(bar)
}

/// The first chord symbol written in `ticks` of `bar`, as it's written, and
/// where that is.
#[must_use]
pub fn symbol_in(score: &Score, bar: usize, ticks: &Range<u32>) -> Option<(Pos, String)> {
    let bar = written_bar(score, bar);
    let line = score.chords.get(bar)?;
    line.starts()
        .into_iter()
        .zip(&line.events)
        .find_map(|(tick, event)| match &event.slot {
            Slot::Chord(token) if ticks.contains(&tick) => Some((Pos { bar, tick }, token.clone())),
            _ => None,
        })
}

/// The chord symbol at `at` taken out: the chord before it carries on, in
/// its bar or from the bar before, or with none before it there is a rest.
pub fn take(score: &mut Score, at: Pos) -> Outcome {
    let sounding = into_bar(score, at.bar);
    let line = match line_of(score, at.bar) {
        Ok(line) => line,
        Err(why) => return Outcome::refuse(why),
    };
    let found = line
        .starts()
        .iter()
        .position(|start| *start == at.tick)
        .filter(|i| matches!(line.events[*i].slot, Slot::Chord(_)));
    let Some(i) = found else { return Outcome::refuse("No chord there") };
    let before = line.events[..i].iter().rev().find(|event| event.slot != Slot::Hold);
    if before.is_some_and(|event| matches!(event.slot, Slot::Chord(_))) {
        line.events[i].slot = Slot::Hold;
    } else {
        let end = next_written(line, at.tick);
        let slot = sounding.filter(|_| before.is_none()).map_or(Slot::Rest, Slot::Chord);
        line.overwrite(at.tick, end - at.tick, &slot);
    }
    Outcome::bars(vec![at.bar])
}

/// The chord symbol `token` put at `at`, in the place of one there, until
/// the next chord or rest.
pub fn put(score: &mut Score, at: Pos, token: &str) -> Outcome {
    let line = match line_of(score, at.bar) {
        Ok(line) => line,
        Err(why) => return Outcome::refuse(why),
    };
    if at.tick >= line.length {
        return Outcome::refuse(format!("Bar {} has no such beat", at.bar + 1));
    }
    let end = next_written(line, at.tick);
    line.overwrite(at.tick, end - at.tick, &Slot::Chord(token.to_owned()));
    Outcome::bars(vec![at.bar])
}

/// The chord symbol at `from` moved to `to`.
pub fn carry(score: &mut Score, from: Pos, to: Pos) -> Outcome {
    let Some((_, token)) = symbol_in(score, from.bar, &(from.tick..from.tick + 1)) else {
        return Outcome::refuse("No chord there");
    };
    // Moved to a bar before, it is what carries on into its old bar.
    let earlier = to.bar < from.bar;
    let put_there = |score: &mut Score| put(score, to, &token);
    let first = if earlier { put_there(score) } else { take(score, from) };
    if first.refused.is_some() {
        return first;
    }
    let mut out = if earlier { take(score, from) } else { put_there(score) };
    if earlier && out.refused.is_none() {
        out.changed.push(to.bar);
        out.changed.sort_unstable();
        return out;
    }
    if out.refused.is_none() && from.bar != to.bar {
        out.changed.push(from.bar);
        out.changed.sort_unstable();
    }
    out
}

/// The chord sounding as `bar` begins, from the bar before: its name, with
/// no push or accent of its own.
fn into_bar(score: &Score, bar: usize) -> Option<String> {
    let line = score.chords.get(written_bar(score, bar.checked_sub(1)?))?;
    match &line.events.iter().rev().find(|event| event.slot != Slot::Hold)?.slot {
        Slot::Chord(token) => Some(token.trim_start_matches(['\'', '"', '>']).to_owned()),
        _ => None,
    }
}

/// Bar `bar`'s chord symbols, or why they can't be edited.
fn line_of(score: &mut Score, bar: usize) -> Result<&mut ChordBar, String> {
    if let Some(why) = score.read_only.get(bar).cloned().flatten() {
        return Err(format!("Bar {} is read-only: {why}", bar + 1));
    }
    let line = score.chords.get_mut(bar).ok_or("There is no such bar")?;
    match &line.locked {
        Some(why) => Err(format!("Bar {}'s chords cannot be edited here: {why}", bar + 1)),
        None => Ok(line),
    }
}

/// Where the chord or rest written after `at` starts, else the bar's end.
fn next_written(line: &ChordBar, at: u32) -> u32 {
    let after = |(start, event): (u32, &super::chords::ChordEvent)| (start > at && event.slot != Slot::Hold).then_some(start);
    line.starts().into_iter().zip(&line.events).find_map(after).unwrap_or(line.length)
}
