//! Notes made rhythmic slashes, and back (`/`): the rhythm kept, the pitches
//! left to the player.

use std::collections::BTreeSet;

use super::chords::Slot;
use super::input::{Outcome, Pos, Score};
use super::music::{Duration, Event, EventKind, Pitch};
use super::notes::{Pick, drawn, event_of, untie};

/// Whether `pick` is of a melody: of a line written, or of a bar with no
/// chord either, which can have one. Else what is there is the chords'.
#[must_use]
pub fn of_melody(score: &Score, pick: Pick) -> bool {
    let written = score.voice_bars(pick.voice).get(pick.bar).is_some_and(|bar| bar.written);
    let blank = |slot: &Slot| matches!(slot, Slot::Rest | Slot::Space);
    let no_chord = |bar: &super::ChordBar| bar.locked.is_none() && bar.events.iter().all(|event| blank(&event.slot));
    written || (pick.voice == 0 && score.chords.get(pick.bar).is_some_and(no_chord))
}

/// The slash sounding at `at` in the first voice, when one does.
#[must_use]
pub fn slash_at(score: &Score, at: Pos) -> Option<Pick> {
    drawn(score, at, 0, None).filter(|pick| is_slash(score, *pick))
}

fn is_slash(score: &Score, pick: Pick) -> bool {
    event_of(score, pick).is_some_and(|event| event.kind == EventKind::Slash)
}

/// The notes of `picks` made slashes as long; with none, the slashes made
/// notes; with neither, the bars of rest filled with a slash a beat.
///
/// # Errors
/// There is none of them.
pub(super) fn toggle(score: &mut Score, picks: &mut Vec<Pick>) -> Result<Outcome, String> {
    let notes = |pick: &&Pick| event_of(score, **pick).is_some_and(|event| event.pitch().is_some());
    let notes: Vec<Pick> = picks.iter().filter(notes).copied().collect();
    let slashes: Vec<Pick> = picks.iter().filter(|pick| is_slash(score, **pick)).copied().collect();
    let mut changed = BTreeSet::new();
    if !notes.is_empty() {
        for pick in notes {
            replace(score, pick, |event| Event {
                marks: event.marks,
                grace: event.grace,
                ..slash(event.duration)
            });
            changed.insert(pick.bar);
        }
        untie(score, &mut changed);
    } else if !slashes.is_empty() {
        for pick in slashes {
            let pitch = pitch_near(score, pick);
            replace(score, pick, |event| Event {
                marks: event.marks,
                grace: event.grace,
                ..Event::note(pitch, event.duration)
            });
            changed.insert(pick.bar);
        }
    } else {
        changed = fill(score, picks);
    }
    if changed.is_empty() {
        return Err("Select notes, or a whole bar of rest, to make slashes".to_owned());
    }
    Ok(Outcome::bars(changed.into_iter().collect()))
}

/// A slash as long as `duration`.
const fn slash(duration: Duration) -> Event {
    Event {
        kind: EventKind::Slash,
        ..Event::rest(duration)
    }
}

/// The event at `pick` made what `to` makes of it.
fn replace(score: &mut Score, pick: Pick, to: impl Fn(&Event) -> Event) {
    let line = &mut score.line_mut(pick.voice)[pick.bar];
    if let Some(i) = line.index_at(pick.tick) {
        line.events[i] = to(&line.events[i]);
    }
}

/// The pitch a slash at `pick` becomes: the note before it in its bar, else
/// the one after, else the staff's middle line, as the key has it.
fn pitch_near(score: &Score, pick: Pick) -> Pitch {
    let line = &score.voice_bars(pick.voice)[pick.bar];
    let i = line.index_at(pick.tick).unwrap_or(0);
    let (before, after) = line.events.split_at(i);
    before.iter().rev().chain(after).find_map(Event::pitch).unwrap_or_else(|| {
        let middle = score.middle;
        Pitch::new(
            middle.letter,
            score.key_at(pick.bar)[middle.step().rem_euclid(7) as usize],
            middle.octave,
        )
    })
}

/// The bars of nothing but rest that `picks` have all of, filled with a
/// slash a beat, and those picked. The bars that changed.
fn fill(score: &mut Score, picks: &mut Vec<Pick>) -> BTreeSet<usize> {
    let lines: BTreeSet<(usize, u8)> = picks.iter().map(|pick| (pick.bar, pick.voice)).collect();
    let mut filled = BTreeSet::new();
    for (bar, voice) in lines {
        let line = &score.voice_bars(voice)[bar];
        let picked = |tick: u32| picks.iter().any(|pick| (pick.bar, pick.voice, pick.tick) == (bar, voice, tick));
        let beat = Duration::split(line.beat).first().copied();
        let Some(beat) = beat.filter(|_| silent(score, bar) && line.starts().into_iter().all(picked)) else {
            continue;
        };
        let count = line.length / beat.ticks();
        score.line_mut(voice)[bar].write(0, vec![slash(beat); count as usize]);
        picks.extend((0..count).map(|n| Pick {
            bar,
            tick: n * beat.ticks(),
            voice,
            head: None,
        }));
        filled.insert(bar);
    }
    filled
}

/// Whether no voice sounds in `bar`.
fn silent(score: &Score, bar: usize) -> bool {
    let rests = |line: &super::Bar| line.events.iter().all(|event| event.kind == EventKind::Rest);
    (0..4u8).all(|voice| score.voice_bars(voice).get(bar).is_none_or(rests))
}

#[cfg(test)]
mod tests {
    use super::super::notes::Change;
    use super::super::regroup::tests::after;

    fn one(bar: &str) -> String {
        after(&[bar], Change::Slashes).expect("changed").concat()
    }

    #[test]
    fn notes_become_slashes_as_long_and_slashes_notes() {
        assert_eq!(one("C:44~ C:48 <E:4 G:4>8 r4 F:44"), "m{ /4 /8 /8 r4 /4 }");
        assert_eq!(one("/4. /8 /2"), "m{ B:44. B:48 B:42 }");
    }

    #[test]
    fn a_bar_of_rest_is_filled_with_a_slash_a_beat() {
        assert_eq!(one("r1"), "m{ /4 /4 /4 /4 }");
    }
}
