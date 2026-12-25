//! Note values as the meter wants them: a bar's notes split with ties where
//! its beats group ([`regroup`]), and a note held through the rests after
//! it ([`extend`]).

use std::collections::BTreeSet;

use super::input::{Outcome, Pos, Score};
use super::music::{Bar, Duration, Event, EventKind, TICKS_PER_WHOLE, groups};
use super::notes::{Pick, editable, event_of, tied_on};

/// The bars `picks` are in, their notes and rests written as the meter
/// groups its beats, sounding the same.
///
/// # Errors
/// They are written so already.
pub(super) fn regroup(score: &mut Score, picks: &mut Vec<Pick>) -> Result<Outcome, String> {
    let lines: BTreeSet<(usize, u8)> = picks.iter().map(|pick| (pick.bar, pick.voice)).collect();
    let was: Vec<(Pick, u32)> = picks
        .iter()
        .filter_map(|pick| Some((*pick, pick.tick + event_of(score, *pick)?.duration.ticks())))
        .collect();
    let mut changed = BTreeSet::new();
    for (bar, voice) in lines {
        let line = &mut score.line_mut(voice)[bar];
        if let Some(events) = regrouped(line).filter(|_| line.written) {
            line.events = events;
            changed.insert(bar);
        }
    }
    if changed.is_empty() {
        return Err("The rhythm is grouped by the beat already".to_owned());
    }
    *picks = was.into_iter().flat_map(|(pick, end)| sounding(score, pick, end)).collect();
    Ok(Outcome::bars(changed.into_iter().collect()))
}

/// What sounds from `pick` to `end` in its bar now.
fn sounding(score: &Score, pick: Pick, end: u32) -> Vec<Pick> {
    let line = &score.voice_bars(pick.voice)[pick.bar];
    line.starts()
        .into_iter()
        .zip(&line.events)
        .filter(|(start, event)| *start < end && start + event.duration.ticks() > pick.tick)
        .map(|(tick, _)| Pick { tick, ..pick })
        .collect()
}

/// `line`'s events regrouped; none when they are so already. A tuplet's
/// stay as it has them, and a slash, which can't be tied.
fn regrouped(line: &Bar) -> Option<Vec<Event>> {
    let mut at = 0;
    let mut new = line.clone();
    new.events.clear();
    for (event, ticks) in whole_notes(&line.events) {
        if event.pitch().is_some() && event.duration.tuplet.is_none() {
            new.events.extend(tied(&event, &values(at, ticks, line.beat, line.length)));
        } else {
            new.events.push(event);
        }
        at += ticks;
    }
    new.regroup_rests();
    let lengths = |events: &[Event]| events.iter().map(|event| event.duration).collect::<Vec<_>>();
    let ticks = |events: &[Event]| events.iter().map(|event| event.duration.ticks()).sum::<u32>();
    if lengths(&new.events) == lengths(&line.events) || ticks(&new.events) != ticks(&line.events) {
        return None;
    }
    // A beam by hand was over the old values: the meter's own again.
    for event in &mut new.events {
        event.beam = (false, false);
    }
    Some(new.events)
}

/// `events` with those tied to the next made one, each with its length.
fn whole_notes(events: &[Event]) -> Vec<(Event, u32)> {
    let mut out: Vec<(Event, u32)> = Vec::new();
    for event in events {
        let ticks = event.duration.ticks();
        match out.last_mut() {
            Some((note, length)) if runs_on(note, event) => {
                *length += ticks;
                note.tie = event.tie;
                note.slur_stop = event.slur_stop;
            }
            _ => out.push((*event, ticks)),
        }
    }
    out
}

/// Whether `next` is only more of `note`: tied from it, nothing of its own
/// on it.
fn runs_on(note: &Event, next: &Event) -> bool {
    let plain = note.duration.tuplet.is_none() && next.duration.tuplet.is_none();
    let bare = next.marks == 0 && !next.slur_start && !note.slur_stop;
    note.tie && note.pitch().is_some() && plain && bare && (note.kind, note.above) == (next.kind, next.above)
}

/// `event` as `values` one after another, tied: its marks on the first.
fn tied(event: &Event, values: &[Duration]) -> Vec<Event> {
    let last = values.len().saturating_sub(1);
    values
        .iter()
        .enumerate()
        .map(|(i, duration)| Event {
            duration: *duration,
            tie: i < last || event.tie,
            marks: if i == 0 { event.marks } else { 0 },
            grace: if i == 0 { event.grace } else { [None; 2] },
            slur_start: i == 0 && event.slur_start,
            slur_stop: i == last && event.slur_stop,
            beam: (i == 0 && event.beam.0, i == last && event.beam.1),
            ..*event
        })
        .collect()
}

/// A note of `ticks` from `at` as values to tie, in a bar `length` long of
/// `beat`s: one where it reads (the whole bar, a dotted half from beat 1 of
/// 4/4, whole groups of beats), else split where the meter groups its beats.
fn values(at: u32, ticks: u32, beat: u32, length: u32) -> Vec<Duration> {
    let beat = beat.max(1);
    let ends: Vec<u32> = groups(length / beat, TICKS_PER_WHOLE / beat)
        .into_iter()
        .scan(0, |end, beats| {
            *end += beats * beat;
            Some(*end)
        })
        .collect();
    let bound = |tick: u32| tick == 0 || ends.contains(&tick);
    if let Some(one) = one_value(ticks) {
        let from_one = at == 0 && one.dots > 0 && 2 * one.value.ticks() == length;
        let whole_groups = at.is_multiple_of(ticks) && bound(at) && bound(at + ticks);
        if from_one || whole_groups {
            return vec![one];
        }
    }
    let mut out = Vec::new();
    let mut from = 0;
    for to in ends {
        let (start, end) = (at.max(from), (at + ticks).min(to));
        if start < end {
            out.extend(in_group(start, end - start, beat, length));
        }
        from = to;
    }
    if out.iter().map(|value| value.ticks()).sum::<u32>() == ticks {
        out
    } else {
        Duration::split(ticks)
    }
}

/// `ticks` from `at` inside one group of beats: one value where it is
/// written so, within a beat or off the beat (♪ ♩ ♪, ♪ ♩.), else as a rest
/// there is split ([`Duration::split_from`]).
fn in_group(at: u32, ticks: u32, beat: u32, length: u32) -> Vec<Duration> {
    let end = at + ticks;
    if let Some(one) = one_value(ticks) {
        let within = at / beat == (end - 1) / beat;
        let off_beat = one.value.ticks() == beat
            && match one.dots {
                0 => (2 * at).is_multiple_of(beat),
                _ => end.is_multiple_of(2 * beat),
            };
        if within || off_beat {
            return vec![one];
        }
    }
    Duration::split_from(at, ticks, beat, length)
}

/// `ticks` as one plain value, when it is one.
fn one_value(ticks: u32) -> Option<Duration> {
    match Duration::split(ticks).as_slice() {
        [one] if one.ticks() == ticks => Some(*one),
        _ => None,
    }
}

/// Each note of `picks` held through the rests after it, up to the next
/// note of its voice, tied over the barline (MuseScore's Alt+W). With no
/// note after it, to the end of its bar.
///
/// # Errors
/// There is no note in `picks`, or no rest after any.
pub(super) fn extend(score: &mut Score, picks: &[Pick]) -> Result<Outcome, String> {
    let notes: BTreeSet<Pick> = picks
        .iter()
        .filter(|pick| event_of(score, **pick).is_some_and(|event| event.pitch().is_some()))
        .map(|pick| Pick {
            head: None,
            ..tied_on(score, *pick)
        })
        .collect();
    if notes.is_empty() {
        return Err("Select a note first".to_owned());
    }
    let mut changed = BTreeSet::new();
    for note in notes {
        changed.extend(hold(score, note)?);
    }
    if changed.is_empty() {
        return Err("There is no rest after it to take".to_owned());
    }
    Ok(Outcome::bars(changed.into_iter().collect()))
}

/// The note at `pick`, tied to nothing, held to where the next starts: the
/// bars that changed.
fn hold(score: &mut Score, pick: Pick) -> Result<Vec<usize>, String> {
    editable(score, pick.voice, pick.bar)?;
    let Some(event) = event_of(score, pick) else {
        return Ok(Vec::new());
    };
    let end = next_start(score, pick, &event);
    if end.bar == pick.bar && end.tick <= pick.tick + event.duration.ticks() {
        return Ok(Vec::new());
    }
    // Its values, each with the bar it is in.
    let mut held: Vec<(usize, Duration)> = Vec::new();
    for bar in pick.bar..=end.bar {
        let from = if bar == pick.bar { pick.tick } else { 0 };
        let line = &score.voice_bars(pick.voice)[bar];
        let to = if bar == end.bar { end.tick } else { line.length };
        let ticks = to - from;
        let values = match event.duration.tuplet {
            Some(ratio) => Duration::split_tuplet(ticks, ratio),
            None => values(from, ticks, line.beat, line.length),
        };
        if values.iter().map(|value| value.ticks()).sum::<u32>() != ticks {
            return Err("No note value is as long as that".to_owned());
        }
        held.extend(values.into_iter().map(|value| (bar, value)));
    }
    let lengths: Vec<Duration> = held.iter().map(|(_, value)| *value).collect();
    let events = tied(&Event { tie: false, ..event }, &lengths);
    let bars: BTreeSet<usize> = held.iter().map(|(bar, _)| *bar).collect();
    for bar in &bars {
        let from = if *bar == pick.bar { pick.tick } else { 0 };
        let here = held.iter().zip(&events).filter(|((at, _), _)| at == bar).map(|(_, event)| *event);
        score.line_mut(pick.voice)[*bar].write(from, here.collect());
    }
    Ok(bars.into_iter().collect())
}

/// Where what sounds after `event` at `pick` starts: a note, a slash or a
/// tuplet. With none before a bar that has no notes of its own (chords
/// alone, one played again, the chart's end), its own bar's end; for a note
/// in a tuplet, the tuplet's at the most.
fn next_start(score: &Score, pick: Pick, event: &Event) -> Pos {
    let lines = score.voice_bars(pick.voice);
    let own = &lines[pick.bar];
    let from = pick.tick + event.duration.ticks();
    let first = |line: &Bar, from: u32, tuplet: bool| {
        let sounds = |event: &Event| event.kind != EventKind::Rest || (!tuplet && event.duration.tuplet.is_some());
        line.starts()
            .into_iter()
            .zip(&line.events)
            .find(|(start, event)| *start >= from && sounds(event))
            .map(|(start, _)| start)
    };
    if event.duration.tuplet.is_some() {
        let end = own.tuplet_at(pick.tick).map_or(from, |(_, end, _)| end);
        let tick = first(own, from, true).map_or(end, |start| start.min(end));
        return Pos { bar: pick.bar, tick };
    }
    for (bar, line) in lines.iter().enumerate().skip(pick.bar) {
        let played_again = score.replays.get(bar).copied().flatten().is_some();
        if bar > pick.bar && (!line.written || played_again || editable(score, pick.voice, bar).is_err()) {
            break;
        }
        if let Some(tick) = first(line, if bar == pick.bar { from } else { 0 }, false) {
            return Pos { bar, tick };
        }
    }
    Pos {
        bar: pick.bar,
        tick: own.length,
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::notes::{Change, change, in_bars};
    use super::*;

    /// 4/4 bars of melody in C, all of them selected and changed.
    pub fn after(bars: &[&str], how: Change) -> Result<Vec<String>, String> {
        let line: Vec<String> = bars.iter().map(|bar| format!("<< C ; m{{ {bar} }} >>")).collect();
        let text = format!("Song\n120bpm 4/4 #C\n\nvs {}\n| {} |\n", bars.len(), line.join(" | "));
        let (chart, _) = crate::text::chart::parse_document(&text).expect("a chart");
        let mut score = Score::from_text(&text, &chart);
        let mut picks = in_bars(&score, 0, bars.len() - 1);
        let out = change(&mut score, &mut picks, how);
        out.refused.map_or_else(|| Ok(score.bars.iter().map(Bar::to_melody).collect()), Err)
    }

    #[test]
    fn a_rhythm_is_split_at_the_middle_of_the_bar_and_no_more() {
        let one = |bar: &str| after(&[bar], Change::Regroup).map(|bars| bars.concat());
        assert_eq!(
            one("C:48 D:44 E:44 F:44 G:48").as_deref(),
            Ok("m{ C:48 D:44 E:48~ E:48 F:44 G:48 }")
        );
        // Tied values that are one, and a half over the middle.
        assert_eq!(one("C:48~ C:48 D:42 E:44").as_deref(), Ok("m{ C:44 D:44~ D:44 E:44 }"));
        assert!(one("C:42. D:44").is_err(), "a dotted half from beat 1 stays");
    }

    #[test]
    fn a_note_takes_the_rests_up_to_the_next_over_the_barline() {
        assert_eq!(
            after(&["C:44 D:44 r2", "r4 E:44 r2"], Change::Extend),
            Ok(vec!["m{ C:44 D:44~ D:42~ }".to_owned(), "m{ D:44 E:44~ E:42 }".to_owned()])
        );
        assert!(after(&["C:42 D:42"], Change::Extend).is_err(), "no rest to take");
    }
}
