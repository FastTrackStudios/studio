//! Insert mode, MuseScore's Ctrl+Shift+A–G: a note put in before what is
//! there, and what follows it in its voice moved later by its length.
//!
//! What moves is what lies before the first run of rests that is long
//! enough to take the note; the music after those rests stays where it is.

use std::collections::BTreeSet;

use super::input::{Outcome, Pos, Score};
use super::music::{Duration, Event, EventKind};
use super::notes::{editable, lay, mend_slurs, pos_at, ticks_to, untie};

/// Where an inserted note is, and where the place after it is.
pub(super) struct Inserted {
    pub at: Pos,
    pub end: Pos,
}

/// `event` put into `voice` before the note at `at` (into a rest, exactly
/// there), what follows moved later over the barlines. Refused, the score is
/// as it was; [`Outcome::short`] when the chart needs another bar for it.
pub(super) fn insert(score: &mut Score, voice: u8, at: Pos, event: Event) -> Result<(Outcome, Inserted), Outcome> {
    let at = before_the_note(score, voice, at).map_err(Outcome::refuse)?;
    let Some(moved) = moved(score, voice, at, event.duration.ticks()) else {
        return Err(Outcome {
            short: true,
            ..Outcome::refuse("There is no room for it before the end of the chart")
        });
    };
    let was = score.clone();
    let mut changed: BTreeSet<usize> = untied_before(score, voice, at).into_iter().collect();
    let written = lay(score, voice, at, &[event]).and_then(|new| {
        changed.extend(new.changed);
        changed.extend(lay(score, voice, new.end, &moved)?.changed);
        Ok(new.end)
    });
    let end = match written {
        Ok(end) => end,
        Err(why) => {
            *score = was;
            return Err(Outcome::refuse(why));
        }
    };
    untie(score, &mut changed);
    let mut changed = changed.into_iter().collect();
    mend_slurs(&was, score, &mut changed);
    Ok((Outcome::bars(changed), Inserted { at, end }))
}

/// `at`, or the start of the note sounding there: a note is not cut in two.
fn before_the_note(score: &Score, voice: u8, at: Pos) -> Result<Pos, String> {
    let Some(bar) = score.voice_bars(voice).get(at.bar) else {
        return Err("There is no bar there".to_owned());
    };
    let tick = match bar.index_at(at.tick) {
        Some(i) if !is_free(&bar.events[i]) => bar.starts()[i],
        _ => at.tick,
    };
    if bar.tuplet_at(tick).is_some_and(|(from, ..)| from < tick) {
        return Err("A note cannot be inserted inside a tuplet: insert it before the tuplet's first note".to_owned());
    }
    Ok(Pos { tick, ..at })
}

/// Whether `event` is silence a later note may take: a rest of no tuplet.
pub(super) fn is_free(event: &Event) -> bool {
    event.kind == EventKind::Rest && event.marks == 0 && event.duration.tuplet.is_none()
}

/// What moves when `ticks` go in at `at`: everything up to the first run of
/// rests at least that long. None when no run before the chart's end is.
fn moved(score: &Score, voice: u8, at: Pos, ticks: u32) -> Option<Vec<Event>> {
    let mut line: Vec<Event> = Vec::new();
    let mut rests: Vec<Event> = Vec::new();
    let mut room = 0;
    for (bar, music) in score.voice_bars(voice).iter().enumerate().skip(at.bar) {
        let from = if bar == at.bar { at.tick } else { 0 };
        for (event, start) in music.events.iter().zip(music.starts()) {
            let end = start + event.duration.ticks();
            if end <= from {
                continue;
            }
            if !is_free(event) {
                line.append(&mut rests);
                room = 0;
                push_joined(&mut line, *event, start == 0);
                continue;
            }
            // Of a rest `at` is inside, what is after it.
            let left = end - start.max(from);
            rests.extend(Duration::split(left).into_iter().map(Event::rest));
            room += left;
            if room >= ticks {
                return Some(line);
            }
        }
    }
    None
}

/// `event` added to `line`; the second half of a note tied over a barline
/// (`at_barline`) made one with its first again, when one value holds both.
pub(super) fn push_joined(line: &mut Vec<Event>, event: Event, at_barline: bool) {
    let plain = event.duration.tuplet.is_none() && event.marks == 0 && !event.slur_start;
    if at_barline
        && plain
        && let Some(last) = line.last_mut()
        && last.tie
        && last.duration.tuplet.is_none()
        && last.notes() == event.notes()
        && let [whole] = Duration::split(last.duration.ticks() + event.duration.ticks())[..]
    {
        *last = Event {
            duration: whole,
            tie: event.tie,
            slur_stop: last.slur_stop || event.slur_stop,
            ..*last
        };
        return;
    }
    line.push(event);
}

/// The tie into `at` taken off, so a note of the same pitch inserted there
/// is not tied on to; the bar it was in.
pub(super) fn untied_before(score: &mut Score, voice: u8, at: Pos) -> Option<usize> {
    let before = pos_at(score, voice, ticks_to(score, voice, at) - 1)?;
    let replayed = score.replays.get(before.bar).copied().flatten().is_some();
    if replayed || editable(score, voice, before.bar).is_err() {
        return None;
    }
    let bar = &mut score.line_mut(voice)[before.bar];
    let i = bar.index_at(before.tick)?;
    let event = &mut bar.events[i];
    std::mem::take(&mut event.tie).then_some(before.bar)
}
