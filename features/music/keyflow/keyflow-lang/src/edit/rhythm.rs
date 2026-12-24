//! A chord line's rhythm from Normal mode: whole bars turned from beat
//! slashes (`G // D //`) into their rhythm (`G_2 D_2`, drawn with stems)
//! and back ([`toggle`]), and a chord struck on a beat for a length, a kick
//! ([`strike`], [`dot`]).

use chord_chart::Chart;

use super::chords::{ChordBar, Slot, Spelling, Written, with_push};
use super::commit::write_bars;
use super::input::{Outcome, Pos, Score};
use super::music::{Duration, Value};

/// What [`toggle`] did: the chart's new text, if any of it changed, and
/// what the person should be told.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Toggled {
    pub text: Option<String>,
    pub said: Option<String>,
}

/// A slot of a bar, the holds after it in it: what, from where, how long.
type Run = (Slot, u32, u32);

/// `bar`'s slots, what is held folded into the chord before it.
fn runs(bar: &ChordBar) -> Vec<Run> {
    let mut at = 0;
    let place = |(slot, ticks): (Slot, u32)| {
        at += ticks;
        (slot, at - ticks, ticks)
    };
    bar.folded().into_iter().map(place).collect()
}

/// The slot sounding at `tick`.
fn run_at(bar: &ChordBar, tick: u32) -> Option<Run> {
    runs(bar).into_iter().find(|(_, at, ticks)| (*at..at + ticks).contains(&tick))
}

/// `ticks` as one value (or a triplet's), when it is one.
fn one_value(ticks: u32) -> Option<Duration> {
    match Duration::split(ticks).as_slice() {
        [one] if one.ticks() == ticks => Some(*one),
        _ => Value::ALL.into_iter().map(Duration::triplet).find(|d| d.ticks() == ticks),
    }
}

/// How `bar` writes a chord at `at` for `ticks`: in its value (`values`),
/// else in slashes. None when that can't be written.
fn spelling(bar: &ChordBar, at: u32, ticks: u32, values: bool) -> Option<Spelling> {
    if values {
        return one_value(ticks).map(|_| Spelling::Value);
    }
    if at == 0 && ticks == bar.length {
        return Some(Spelling::Bare);
    }
    let whole = bar.beat > 0 && ticks.is_multiple_of(bar.beat) && ticks / bar.beat <= 16;
    whole.then(|| Spelling::Slashes {
        count: u8::try_from(ticks / bar.beat).unwrap_or(1),
        dotted: false,
    })
}

/// `bar` with every chord written in its value, or in slashes. None when it
/// has no chord or one of them can't be.
fn spelled(bar: &ChordBar, values: bool) -> Option<ChordBar> {
    let runs = runs(bar);
    if bar.locked.is_some() || !runs.iter().any(|(slot, ..)| matches!(slot, Slot::Chord(_))) {
        return None;
    }
    let mut new = bar.clone();
    for (slot, at, ticks) in runs.into_iter().filter(|(slot, ..)| matches!(slot, Slot::Chord(_))) {
        // Its commands (`!STOP`) stay with it, whatever its length is now.
        let was = bar.written.iter().find(|w| w.slot == slot && w.at == at);
        let tied = was.is_some_and(|w| w.tied && w.ticks == ticks);
        // A slashed chord isn't tied.
        if tied && !values {
            return None;
        }
        if was.is_some_and(|w| w.ticks == ticks && (w.spelling == Spelling::Value) == values) {
            continue;
        }
        let spelling = spelling(bar, at, ticks, values)?;
        let (before, after) = was.map_or_else(Default::default, |w| (w.before.clone(), w.after.clone()));
        new.written.retain(|w| w.at != at);
        new.written.push(Written {
            slot,
            at,
            ticks,
            spelling,
            before,
            after,
            tied,
        });
    }
    // A `%` is written out: it's no longer the bar before as it was.
    new.simile &= new.written == bar.written;
    Some(new)
}

/// Whether a chord sounds at `at`.
#[must_use]
pub fn has_chord(score: &Score, at: Pos) -> bool {
    score
        .chords
        .get(at.bar)
        .and_then(|bar| run_at(bar, at.tick))
        .is_some_and(|(slot, ..)| matches!(slot, Slot::Chord(_)))
}

/// The bar an edit of `bar` is written to: the one it plays again.
fn played(score: &Score, bar: usize) -> usize {
    score.replays.get(bar).copied().flatten().unwrap_or(bar)
}

/// `score` with those of `bars` it can written in values, or in slashes:
/// the bars that changed, and how many can't be.
fn respelled(score: &Score, bars: &[usize], values: bool) -> (Score, Vec<usize>, usize) {
    let (mut new, mut changed, mut left) = (score.clone(), Vec::new(), 0);
    for &bar in bars {
        let editable = score.read_only.get(bar).is_none_or(Option::is_none);
        match score
            .chords
            .get(bar)
            .filter(|_| editable)
            .and_then(|was| spelled(was, values).map(|now| (was, now)))
        {
            Some((was, now)) if *was != now => {
                new.chords[bar] = now;
                changed.push(bar);
            }
            Some(_) => {}
            None => left += 1,
        }
    }
    (new, changed, left)
}

/// `bars` of `chart` (read from `text`) turned from beat slashes into their
/// rhythm; when every one that can be is in it already, back into slashes.
/// The bars that can't be stay as they are, and it says how many.
#[must_use]
pub fn toggle(text: &str, chart: &Chart, score: &Score, bars: &[usize]) -> Toggled {
    let mut bars: Vec<usize> = bars.iter().map(|bar| played(score, *bar)).collect();
    bars.sort_unstable();
    bars.dedup();
    let mut values = true;
    let (mut new, mut changed, mut left) = respelled(score, &bars, values);
    if changed.is_empty() {
        let back = respelled(score, &bars, false);
        // Nothing either way: why it isn't a rhythm is what's said.
        if left == 0 || !back.1.is_empty() {
            values = false;
            (new, changed, left) = back;
        }
    }
    let mut written = if changed.is_empty() {
        None
    } else {
        write_bars(text, chart, &new, &changed).ok()
    };
    if written.is_none() && !changed.is_empty() {
        // One of them doesn't read back: those that do, without it.
        let fit: Vec<usize> = changed
            .iter()
            .copied()
            .filter(|bar| write_bars(text, chart, &new, &[*bar]).is_ok())
            .collect();
        written = if fit.is_empty() {
            None
        } else {
            write_bars(text, chart, &new, &fit).ok()
        };
        left += changed.len() - if written.is_some() { fit.len() } else { 0 };
    }
    Toggled {
        // The page draws chords held whole beats as beat slashes either way.
        said: left_said(left, bars.len(), values)
            .or_else(|| (values && written.is_some()).then(|| "In note values: 1 to 7 on a beat strikes a kick there".to_owned())),
        text: written,
    }
}

/// What is said of the `left` bars, of `all`, that can't be written so.
fn left_said(left: usize, all: usize, values: bool) -> Option<String> {
    let how = if values { "as a rhythm" } else { "in beat slashes" };
    let bars = if left == 1 { "bar" } else { "bars" };
    (left > 0).then(|| format!("{left} {bars} of {all} left as written: the chords there can't be written {how}"))
}

/// The chord sounding at `at` struck there for `duration`, to the barline
/// at most: written in values, what it runs over cut, and a rest after it
/// where it was longer.
pub fn strike(score: &mut Score, at: Pos, duration: Duration) -> Outcome {
    let (index, tick) = (played(score, at.bar), at.tick);
    if let Some(why) = score.read_only.get(index).cloned().flatten() {
        return Outcome::refuse(format!("Bar {} is read-only: {why}", index + 1));
    }
    let Some(bar) = score.chords.get_mut(index) else {
        return Outcome::refuse("There is no bar there");
    };
    if let Some(why) = &bar.locked {
        return Outcome::refuse(format!("Bar {}'s chords cannot be edited here: {why}", index + 1));
    }
    let Some((Slot::Chord(token), from, _)) = run_at(bar, tick) else {
        return Outcome::refuse("No chord there");
    };
    let was = bar.clone();
    // Struck again partway through: on the beat, the push is its start's.
    let struck = if from == tick { token } else { with_push(&token, 0) };
    let len = duration.ticks().min(bar.length - tick);
    let end = tick + len;
    let cut = run_at(bar, end).filter(|(_, from, _)| *from < end);
    bar.overwrite(tick, len, &Slot::Chord(struck));
    if let Some((slot, from, ticks)) = cut {
        let after = match slot {
            // The chord itself, made shorter.
            _ if from <= tick => Slot::Rest,
            Slot::Chord(token) => Slot::Chord(with_push(&token, 0)),
            other => other,
        };
        bar.overwrite(end, from + ticks - end, &after);
    }
    if let Some(new) = spelled(bar, true) {
        *bar = new;
    }
    if *bar == was {
        Outcome::default()
    } else {
        Outcome::bars(vec![index])
    }
}

/// The chord sounding at `at` dotted, or its dot taken off.
pub fn dot(score: &mut Score, at: Pos) -> Outcome {
    let bar = played(score, at.bar);
    let Some((Slot::Chord(_), tick, ticks)) = score.chords.get(bar).and_then(|chords| run_at(chords, at.tick)) else {
        return Outcome::refuse("No chord there");
    };
    let Some(now) = one_value(ticks).filter(|d| d.tuplet.is_none()) else {
        return Outcome::refuse("It isn't one note value long: it can't be dotted");
    };
    let dotted = Duration {
        dots: u8::from(now.dots == 0),
        ..now
    };
    if tick + dotted.ticks() > score.chords[bar].length {
        return Outcome::refuse("Dotted, it would go over the barline");
    }
    strike(score, Pos { bar, tick }, dotted)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A chart of `line`: its text, it, and its bars.
    fn read(line: &str) -> (String, Chart, Score) {
        let text = format!("Song\n#C 120bpm 4/4\n\nVS\n{line}\n");
        let (chart, _) = crate::text::chart::parse_document(&text).expect("a chart");
        let score = Score::from_text(&text, &chart);
        (text, chart, score)
    }

    fn line(text: &str) -> String {
        text.lines().last().unwrap_or_default().to_owned()
    }

    #[test]
    fn slashes_become_a_rhythm_and_go_back() {
        let (text, chart, score) = read("| G // D // | C / F /// |");
        let there = toggle(&text, &chart, &score, &[0, 1]);
        assert!(there.said.is_some_and(|said| said.contains("kick")));
        let there = there.text.expect("written");
        assert!(there.contains("G_2 D_2") && there.contains("C_4 F_2."), "{there}");
        let (chart, _) = crate::text::chart::parse_document(&there).expect("reads");
        let back = toggle(&there, &chart, &Score::from_text(&there, &chart), &[0, 1])
            .text
            .expect("written");
        assert!(back.contains("G // D //") && back.contains("C / F ///"), "{back}");
    }

    #[test]
    fn a_bar_with_hits_off_the_beat_is_left_and_counted() {
        let (text, chart, score) = read("| G_8 G_8 D_2. | C_2 F_2 |");
        let out = toggle(&text, &chart, &score, &[0, 1]);
        let written = line(&out.text.expect("the other bar is written"));
        assert!(written.contains("G_8 G_8 D_2.") && written.contains("C // F //"), "{written}");
        assert!(out.said.is_some_and(|said| said.starts_with("1 bar of 2 left")));
    }

    #[test]
    fn a_chord_struck_on_a_beat_takes_its_length_and_a_rest_after() {
        let quarter = Duration::new(Value::Quarter);
        let bar = |line: &str, at: u32, length: Duration| {
            let (_, _, mut score) = read(line);
            let out = strike(
                &mut score,
                Pos {
                    bar: 0,
                    tick: at * quarter.ticks(),
                },
                length,
            );
            assert_eq!(out.refused, None);
            score.chords[0].to_text().expect("written")
        };
        assert_eq!(bar("| G //// |", 3, quarter), "G_2. G_4");
        assert_eq!(bar("| G // D // |", 0, Duration::dotted(Value::Half)), "G_2. D_4");
        assert_eq!(bar("| G // D // |", 0, Duration::new(Value::Eighth)), "G_8 r8 r4 D_2");
    }
}
