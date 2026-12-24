//! Part of a bar taken out and the gap closed, MuseScore's Ctrl+Delete on a
//! selected range: what follows in its voice moved earlier by the length of
//! what went. The inverse of an insert (`insert`).
//!
//! What moves is what lies before the first run of rests at least as long as
//! what was taken out; that run grows by it, and the music after it stays
//! where it is.

use std::collections::BTreeSet;

use super::input::{Outcome, Pos, Score};
use super::insert::{is_free, push_joined, untied_before};
use super::music::{Duration, Event};
use super::notes::{Pick, drawn, in_bars, lay, mend_slurs, settle, untie};

/// Whether `picks` are all there is in the bars they are in, every voice's:
/// whole bars, not part of one.
#[must_use]
pub fn whole_bars(score: &Score, picks: &[Pick]) -> bool {
    let bars = picks.iter().map(|pick| pick.bar);
    let (Some(from), Some(to)) = (bars.clone().min(), bars.max()) else {
        return false;
    };
    let picked: BTreeSet<(Pos, u8)> = picks.iter().map(|pick| (pick.pos(), pick.voice)).collect();
    in_bars(score, from, to).iter().all(|all| picked.contains(&(all.pos(), all.voice)))
}

/// `picks` taken out (a chord whole, whichever of its notes is picked) and
/// the later notes of their voices moved up to close the gap: all of it, or
/// none, with why. What is there now is picked.
pub fn close_up(score: &mut Score, picks: &mut Vec<Pick>) -> Outcome {
    let (was, was_picks) = (score.clone(), picks.clone());
    // A bar that plays an earlier one again is that one's, where it's written.
    for pick in picks.iter_mut() {
        pick.bar = score.replays.get(pick.bar).copied().flatten().unwrap_or(pick.bar);
    }
    settle(score, picks);
    let Some(first) = picks.first().copied() else {
        return Outcome::refuse("Select the notes to take out");
    };
    let mut changed = BTreeSet::new();
    let voices: BTreeSet<u8> = picks.iter().map(|pick| pick.voice).collect();
    for voice in voices {
        let gone = picks.iter().filter(|pick| pick.voice == voice).map(|pick| pick.pos()).collect();
        match close_voice(score, voice, &gone) {
            Ok(bars) => changed.extend(bars),
            Err(why) => {
                (*score, *picks) = (was, was_picks);
                return Outcome::refuse(why);
            }
        }
    }
    untie(score, &mut changed);
    let mut changed: Vec<usize> = changed.into_iter().collect();
    mend_slurs(&was, score, &mut changed);
    *picks = drawn(score, first.pos(), first.voice, None).into_iter().collect();
    Outcome::bars(changed)
}

/// The notes of `voice` at `gone` taken out and the gap closed; the bars it
/// wrote in.
fn close_voice(score: &mut Score, voice: u8, gone: &BTreeSet<Pos>) -> Result<Vec<usize>, String> {
    let Some(from) = gone.first().copied() else { return Ok(Vec::new()) };
    if cuts_a_tuplet(score, voice, gone) {
        return Err("Part of a tuplet cannot be taken out: select all of it".to_owned());
    }
    let left = left(score, voice, from, gone);
    let mut line = left.line;
    line.extend(Duration::split(left.taken).into_iter().map(Event::rest));
    let mut changed: Vec<usize> = if left.untie {
        untied_before(score, voice, from).into_iter().collect()
    } else {
        Vec::new()
    };
    changed.extend(lay(score, voice, from, &line)?.changed);
    Ok(changed)
}

/// Whether `gone` has some of a tuplet's notes and not the others.
fn cuts_a_tuplet(score: &Score, voice: u8, gone: &BTreeSet<Pos>) -> bool {
    let bars = score.voice_bars(voice);
    gone.iter().any(|at| {
        let bar = &bars[at.bar];
        bar.tuplet_at(at.tick).is_some_and(|(from, to, _)| {
            let mut inside = bar.starts().into_iter().filter(|tick| (from..to).contains(tick));
            inside.any(|tick| !gone.contains(&Pos { tick, ..*at }))
        })
    })
}

/// What a voice's line has left once notes are out of it.
struct Left {
    /// What moves up, from the place of the first note taken.
    line: Vec<Event>,
    /// How long what was taken is, in ticks.
    taken: u32,
    /// Whether the note before was tied to the end of what was taken.
    untie: bool,
}

/// `voice`'s line from `from` on without the notes at `gone`, up to the
/// first run of rests after them as long as they were, or the chart's end.
fn left(score: &Score, voice: u8, from: Pos, gone: &BTreeSet<Pos>) -> Left {
    let mut left = Left {
        line: Vec::new(),
        taken: 0,
        untie: false,
    };
    let mut rests: Vec<Event> = Vec::new();
    let mut room = 0;
    for (bar, music) in score.voice_bars(voice).iter().enumerate().skip(from.bar) {
        for (event, tick) in music.events.iter().zip(music.starts()) {
            let at = Pos { bar, tick };
            if at < from {
                continue;
            }
            let out = gone.contains(&at);
            if !out && is_free(event) {
                rests.push(*event);
                room += event.duration.ticks();
                if gone.last() < Some(&at) && room >= left.taken {
                    return left;
                }
                continue;
            }
            left.line.append(&mut rests);
            room = 0;
            if !out {
                push_joined(&mut left.line, *event, tick == 0);
                continue;
            }
            left.taken += event.duration.ticks();
            // A tie through it goes on to the note after; one that ended
            // on it is no tie now.
            if !event.tie {
                match left.line.last_mut() {
                    Some(before) => before.tie = false,
                    None => left.untie = true,
                }
            }
        }
    }
    left
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::TICKS_PER_WHOLE;

    /// The melodies of `bars` with the notes at `gone` (bar, quarters into
    /// it) closed up, or why not; and where the note then picked is.
    fn closed(bars: &[&str], gone: &[(usize, u32)]) -> Result<(Vec<String>, Vec<Pos>), String> {
        let bars: Vec<String> = bars.iter().map(|bar| format!("<< C ; m{{ {bar} }} >>")).collect();
        let text = format!("Song\n120bpm 4/4 #C\n\nvs {}\n| {} |\n", bars.len(), bars.join(" | "));
        let (chart, _) = crate::text::chart::parse_document(&text).expect("a chart");
        let mut score = Score::from_text(&text, &chart);
        let mut picks: Vec<Pick> = gone
            .iter()
            .map(|(bar, quarter)| Pick {
                bar: *bar,
                tick: quarter * TICKS_PER_WHOLE / 4,
                voice: 0,
                head: None,
            })
            .collect();
        let was = score.bars.clone();
        let out = close_up(&mut score, &mut picks);
        if let Some(why) = out.refused {
            assert_eq!(score.bars, was, "refused, nothing changed");
            return Err(why);
        }
        let shown = |bar: &crate::edit::Bar| {
            let line = bar.to_melody();
            line.trim_start_matches("m{ ").trim_end_matches(" }").to_owned()
        };
        Ok((
            score.bars.iter().map(shown).collect(),
            picks.iter().map(|pick| pick.pos()).collect(),
        ))
    }

    #[test]
    fn later_notes_move_up_to_the_first_rests_long_enough() {
        let (bars, picked) = closed(&["C:44 D:44 E:44 F:44", "G:44 r4 A:42"], &[(0, 1)]).expect("closed up");
        assert_eq!(bars, ["C:44 E:44 F:44 G:44", "r2 A:42"]);
        assert_eq!(
            picked,
            [Pos {
                bar: 0,
                tick: TICKS_PER_WHOLE / 4
            }]
        );
    }

    #[test]
    fn a_note_then_over_a_barline_is_tied_and_the_chart_ends_in_rest() {
        let (bars, _) = closed(&["C:44 D:44 E:42", "F:42 G:42"], &[(0, 1)]).expect("closed up");
        assert_eq!(bars, ["C:44 E:42 F:44~", "F:44 G:42 r4"]);
    }

    #[test]
    fn part_of_a_tuplet_stays_and_whole_bars_are_known() {
        assert!(closed(&["C:48t D:48t E:48t F:44 r2"], &[(0, 0)]).is_err());
        let text = "Song\n120bpm 4/4 #C\n\nvs 1\n| << C ; m{ C:42 D:42 } >> |\n";
        let (chart, _) = crate::text::chart::parse_document(text).expect("a chart");
        let score = Score::from_text(text, &chart);
        let all = in_bars(&score, 0, 0);
        assert!(whole_bars(&score, &all) && !whole_bars(&score, &all[..1]));
    }
}
