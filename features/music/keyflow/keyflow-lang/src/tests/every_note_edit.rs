//! Every note edit there is, thrown at random: none panics, what it makes is
//! written and reads back the same, and the bars it doesn't name stay.

use std::collections::BTreeMap;

use crate::edit::commit::{bars_text, music, written_bars};
use crate::edit::notes::{self, Pick, change, copy, paste, repeat};
use crate::edit::{Bar, Change, EventKind, InputState, Mode, Op, Outcome, Pos, Score, TICKS_PER_WHOLE, Target, Value, bars};
use crate::text::chart::parse_chart;
use crate::text::chart::types::{Measure, RhythmElement};
use crate::text::time::MusicalDuration;

const CHARTS: [&str; 6] = [
    "New Chart\n#C 120bpm 4/4\n\nVS 4\nr1\nr1\nr1\nr1\n",
    "Tune\n#G 100bpm 4/4 treble\n\nVS 4\n<< G ; m{ G:44 A:48 B:48 D:52 } >>\nC // D //\nm{ F#:42 G:42~ }\nm{ G:41 }\n\nCH 2\nEm\nD\n",
    "Two\nbEb 90bpm 3/4 treble\n\nVS 3\n<< Eb ; m{ G:54 F:54 Eb:54 } ; m{ Bb:42. } >>\nm{ G:48t Ab:48t Bb:48t C:54 r4 }\nBb\n",
    "Six\n#D 72bpm 6/8 treble\n\nVS 4\nD | m{ D:44. F#:48 E:48 D:48 } | A_4. G_4. | D\n",
    "Cells\n#F 96bpm 4/4 treble\n\nVS 6\nF m{ C:51 } Bb m{ D:51 } | C // F // | Dm % | F\n",
    "Numbers\n#A 120bpm 4/4\n\nVS 4\n1 | 4 // 5 // | 6m | 'b7 // r2\n",
];

/// The same throws every run.
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        usize::try_from((z ^ (z >> 31)) % n.max(1) as u64).unwrap_or(0)
    }

    fn heads(&mut self) -> bool {
        self.below(2) == 0
    }

    fn of<T: Copy>(&mut self, these: &[T]) -> T {
        these[self.below(these.len())]
    }
}

const VALUES: [Value; 5] = [Value::Whole, Value::Half, Value::Quarter, Value::Eighth, Value::Sixteenth];

fn op(dice: &mut Dice, score: &Score) -> Op {
    let up = dice.heads();
    let letter = dice.of(&['A', 'B', 'C', 'D', 'E', 'F', 'G']);
    match dice.below(30) {
        0..=5 => Op::Letter(letter),
        6 => Op::Insert(letter),
        7 => Op::Rest,
        8 => Op::Tie,
        9 => Op::Semitone(up),
        10 => Op::Octave(up),
        11 => Op::Diatonic(up),
        12 => Op::Repeat,
        13 => Op::Delete,
        14 => Op::AddToChord(letter),
        15 => Op::Midi {
            note: 55 + dice.below(20) as u8,
            add: up,
        },
        16 => Op::Respell,
        17 => Op::Interval(dice.of(&[3, 5, 8, -3])),
        18 => Op::Voice(dice.below(2) as u8),
        19 => Op::Quality(up),
        20 => Op::Tuplet(dice.of(&[3, 5])),
        21 => dice.of(&[Op::Double, Op::Halve, Op::Longer, Op::Shorter]),
        22 | 23 => Op::Duration(dice.of(&VALUES)),
        24 => dice.of(&[Op::Dot, Op::Accidental(1), Op::Accidental(-1), Op::Space]),
        25 => Op::Target(dice.of(&[Target::Notes, Target::Chords, Target::Notes])),
        26 => dice.of(&[Op::Next, Op::Prev, Op::NextBar, Op::PrevBar]),
        _ => {
            let bar = dice.below(score.bars.len());
            let beats = score.bars[bar].length / (TICKS_PER_WHOLE / 8);
            Op::MoveTo(Pos {
                bar,
                tick: dice.below(beats as usize) as u32 * (TICKS_PER_WHOLE / 8),
            })
        }
    }
}

fn a_change(dice: &mut Dice) -> Change {
    let up = dice.heads();
    match dice.below(20) {
        0 => Change::Steps(dice.of(&[1, -1, 2])),
        1 => Change::Semitone(up),
        2 => Change::Octave(up),
        3 => Change::Accidental(dice.of(&[1, 0, -1])),
        4 => Change::Respell,
        5 | 6 => Change::Length(dice.of(&VALUES)),
        7 => Change::Dot,
        8 => Change::Double(up),
        9 => Change::ByDot(up),
        10 => Change::Tie,
        11 => Change::Delete,
        12 => Change::Mark(dice.below(9) as u8),
        13 => Change::Grace,
        14 => Change::FlipStem,
        15 => Change::Tuplet(dice.of(&[3, 5])),
        16 => dice.of(&[Change::Slur, Change::Beam]),
        17 => dice.of(&[Change::Slashes, Change::Regroup, Change::Extend]),
        18 => Change::Voice(dice.below(2) as u8),
        _ => Change::Tremolo,
    }
}

/// A voice's bar as it sounds and is written: every event of it.
fn line(bar: &Bar) -> String {
    let events: Vec<String> = bar
        .events
        .iter()
        .map(|e| {
            format!(
                "{:?} {} tie={} marks={:b} slur={}{} beam={:?} {:?}",
                e.kind,
                e.duration.name(),
                e.tie,
                e.marks,
                e.slur_start,
                e.slur_stop,
                e.beam,
                (
                    e.above.iter().flatten().collect::<Vec<_>>(),
                    e.grace.iter().flatten().collect::<Vec<_>>()
                )
            )
        })
        .collect();
    events.join("\n      ")
}

/// What `bar` plays; not how long its chords last when the bar after it may
/// have been pushed into it, nor whether it is a `%` when the bar before it
/// changed.
fn music_of(bar: &Measure, pushed_into: bool, after_changed: bool) -> String {
    let mut bar = bar.clone();
    bar.simile &= !after_changed;
    if pushed_into {
        bar.chords
            .iter_mut()
            .for_each(|chord| chord.duration = MusicalDuration::new(0, 0, 0));
        for element in &mut bar.rhythm_elements {
            match element {
                RhythmElement::Chord(chord) => chord.duration = MusicalDuration::new(0, 0, 0),
                RhythmElement::Rest(rest) => rest.duration = MusicalDuration::new(0, 0, 0),
                RhythmElement::Space(space) => space.duration = MusicalDuration::new(0, 0, 0),
            }
        }
    }
    music(&bar)
}

fn unlike(made: &Score, read: &Score) -> Option<String> {
    if made.bars.len() != read.bars.len() {
        return Some(format!("{} bars made, {} read", made.bars.len(), read.bars.len()));
    }
    for voice in 0..4 {
        for (n, (made, read)) in made.voice_bars(voice).iter().zip(read.voice_bars(voice)).enumerate() {
            let silent = |bar: &Bar| {
                bar.events
                    .iter()
                    .all(|e| e.pitch().is_none() && !matches!(e.kind, EventKind::Slash))
            };
            if silent(made) && silent(read) {
                continue;
            }
            let (made, read) = (line(made), line(read));
            if made != read {
                return Some(format!("bar {} voice {}\n      {made}\n   reads\n      {read}", n + 1, voice + 1));
            }
        }
    }
    for (n, (made, read)) in made.chords.iter().zip(&read.chords).enumerate() {
        if made.folded() != read.folded() {
            return Some(format!("chords of bar {}: {:?}\n   read {:?}", n + 1, made.folded(), read.folded()));
        }
    }
    None
}

#[test]
fn any_note_edit_is_written_and_reads_back_the_same() {
    let number = |name: &str, or: u64| std::env::var(name).ok().and_then(|n| n.parse().ok()).unwrap_or(or);
    let (first, walks, steps) = (number("EDITS_FIRST", 1), number("EDITS_WALKS", 30), number("EDITS_STEPS", 25));
    let mut found: BTreeMap<String, (usize, String)> = BTreeMap::new();
    let mut keep = |name: String, said: String| {
        let one = found.entry(name).or_insert_with(|| (0, said.clone()));
        one.0 += 1;
        if said.len() < one.1.len() {
            one.1 = said;
        }
    };
    for walk in first..first + walks {
        let mut dice = Dice(walk);
        let mut text = CHARTS[usize::try_from(walk).unwrap_or(0) % CHARTS.len()].to_owned();
        let mut state = InputState {
            mode: Mode::NoteName,
            target: Target::Notes,
            ..InputState::default()
        };
        for _ in 0..steps {
            let chart = parse_chart(&text).unwrap_or_else(|why| panic!("{why}\n{text}"));
            let had = Score::from_text(&text, &chart);
            let (mut score, mut next) = (had.clone(), state.clone());
            let on_picks = dice.below(3) == 0;
            let (name, made): (String, Result<Outcome, _>) = if on_picks {
                let from = dice.below(had.bars.len());
                let mut picks: Vec<Pick> = notes::in_bars(&had, from, from);
                let keep = 1 + dice.below(picks.len());
                let skip = dice.below(picks.len());
                picks = picks.into_iter().skip(skip).take(keep).collect();
                if picks.is_empty() {
                    continue;
                }
                match dice.below(8) {
                    0 => {
                        let to = Pos {
                            bar: dice.below(had.bars.len()),
                            tick: 0,
                        };
                        let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            copy(&had, &picks).map_or_else(
                                |_| Outcome::default(),
                                |phrase| paste(&mut score, &mut picks.clone(), 0, to, &phrase),
                            )
                        }));
                        (format!("Paste {picks:?} at {to:?}"), made)
                    }
                    1 => (
                        format!("Repeat {picks:?}"),
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| repeat(&mut score, &mut picks.clone()))),
                    ),
                    _ => {
                        let how = a_change(&mut dice);
                        (
                            format!("{how:?} {picks:?}"),
                            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| change(&mut score, &mut picks.clone(), how))),
                        )
                    }
                }
            } else {
                let op = op(&mut dice, &had);
                (
                    format!("{op:?} at {:?} voice {} {:?}", state.cursor, state.voice, state.duration.name()),
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| next.apply(&mut score, op))),
                )
            };
            let short = name.split([' ', '(', '{']).next().unwrap_or_default().to_owned();
            let about = |how: String| format!("walk {walk} {name}\n   {how}\n--- was\n{text}");
            let Ok(made) = made else {
                keep(format!("{short}: panics"), about(String::new()));
                continue;
            };
            if made.changed.is_empty() {
                state = next;
                continue;
            }
            let written = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| written_bars(&text, &chart, &score, &made.changed)));
            let (written, after) = match written {
                Err(_) => {
                    keep(format!("{short}: writing it panics"), about(String::new()));
                    continue;
                }
                // What Keyflow has no words for yet, and says so.
                Ok(Err(why))
                    if why.contains("no single note value")
                        || why.contains("cannot be written alone yet")
                        || why.contains("than a sixty-fourth") =>
                {
                    continue;
                }
                Ok(Err(why)) => {
                    let tried = bars_text(&text, &chart, &score, &made.changed).map_or_else(|why| why, |(text, _)| text);
                    keep(format!("{short}: can't be written"), format!("{}--- tried\n{tried}", about(why)));
                    continue;
                }
                Ok(Ok(done)) => done,
            };
            // The bars it says it left alone.
            let elsewhere = bars(&chart)
                .iter()
                .zip(bars(&after))
                .enumerate()
                .find(|(n, (was, now))| {
                    let (pushed_into, after) = (made.changed.contains(&(n + 1)), *n > 0 && made.changed.contains(&(n - 1)));
                    !made.changed.contains(n) && music_of(was, pushed_into, after) != music_of(now, pushed_into, after)
                })
                .map(|(n, (was, now))| format!("bar {}\n{}\n   ->\n{}", n + 1, music(was), music(now)));
            if let Some(how) = elsewhere {
                keep(format!("{short}: elsewhere"), format!("{}--- now\n{written}", about(how)));
                continue;
            }
            score.set_voice(0);
            let read = Score::from_text(&written, &after);
            if let Some(how) = unlike(&score, &read) {
                keep(format!("{short}: reads otherwise"), format!("{}--- now\n{written}", about(how)));
                continue;
            }
            text = written;
            state = next;
        }
    }
    let said: Vec<String> = found
        .iter()
        .map(|(name, (times, how))| format!("### {name} ({times})\n{how}"))
        .collect();
    assert!(said.is_empty(), "{} kinds of fault\n{}", said.len(), said.join("\n"));
}
