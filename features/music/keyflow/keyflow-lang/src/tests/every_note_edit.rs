//! Every note edit there is, thrown at random: none panics, what it makes is
//! written and reads back the same, and the bars it doesn't name stay.

use std::collections::BTreeMap;

use crate::edit::commit::{bars_text, music, written_bars};
use crate::edit::notes::{self, Pick, change, copy, paste, repeat};
use crate::edit::{Bar, Change, EventKind, InputState, Mode, Op, Outcome, Pos, Score, TICKS_PER_WHOLE, Target, Value, bars};
use crate::edit::{rhythm, symbols};
use crate::text::chart::parse_chart;
use crate::text::chart::types::{Measure, RhythmElement};
use crate::text::time::MusicalDuration;

const CHARTS: [&str; 13] = [
    "New Chart\n#C 120bpm 4/4\n\nVS 4\nr1\nr1\nr1\nr1\n",
    "Tune\n#G 100bpm 4/4 treble\n\nVS 4\n<< G ; m{ G:44 A:48 B:48 D:52 } >>\nC // D //\nm{ F#:42 G:42~ }\nm{ G:41 }\n\nCH 2\nEm\nD\n",
    "Two\nbEb 90bpm 3/4 treble\n\nVS 3\n<< Eb ; m{ G:54 F:54 Eb:54 } ; m{ Bb:42. } >>\nm{ G:48t Ab:48t Bb:48t C:54 r4 }\nBb\n",
    "Six\n#D 72bpm 6/8 treble\n\nVS 4\nD | m{ D:44. F#:48 E:48 D:48 } | A_4. G_4. | D\n",
    "Cells\n#F 96bpm 4/4 treble\n\nVS 6\nF m{ C:51 } Bb m{ D:51 } | C // F // | Dm % | F\n",
    "Numbers\n#A 120bpm 4/4\n\nVS 4\n1 | 4 // 5 // | 6m | 'b7 // r2\n",
    // Voices over a line's bars, two of them in one, played again, with words.
    "Layers\n#D 92bpm 4/4 treble\n\nVS 4\n<< D // G // ; m{ D:48 E:48 F#:48 G:48 A:42 } >> | A | << Bm ; m{ B:41 } ; m{ D:42 F#:42 } >> | G\n\nCH 4\n<< D ; m{ A:44 B:44 A:42 } >> | G x2\n[lyrics lrc]\n@1 Lay- ers @2 sing @3 on and @4 on\n",
    // Bars of notes between barlines, held over them, with graces and triplets.
    "Lines\n#G 104bpm 3/4 treble\n\nVS 4\nm{ G:44 A:44 B:44~ } | m{ B:42 r4 } | m{ C:48t D:48t E:48t D:42 } | m{ G:42. }\n\nCH 4\nG m{ B:42. } | C m{ C:44 E:44 G:44 } | D m{ F#:42. } | r1\n",
    // Repeats and endings, a bar again by its sign, a section again.
    "Signs\n#A 118bpm 4/4 treble\n\nIN 2\nA | %\n\nVS 6\n\"Segno\" |: << A ; m{ A:44 B:44 C#:52 } >> | E/G# | m{ F#:52~ F#:52 } | [1] D :| [2] E | A\n\nCH 2\nD E | m{ D:44 E:44 F#:42 }\n\nVS\n",
    // A pickup, a push, a meter for one bar, another from then on.
    "Lean\nbEb 132bpm 4/4 treble\n\nIN 2\n!T1/4 pickup m{ Bb:44 }\nEb | 'Ab // 'Bb //\n\nVS 4\n^\"Swing\" Eb | !T3/4 Cm m{ C:54 D:54 Eb:54 } | m{ F:51 } | Bb7\n\nBR 2 #F\nT2/4 'F#m | m{ C#:54 A:44 }\n",
    // Chords of notes, slurs, beams by hand, marks and a dotted figure.
    "Stacked\n#C 100bpm 4/4 treble\n\nVS 4\n<< C ; m{ <C:4 E:4 G:4>4 (D:48 E:48) <F:4 A:4>2~ } >> | << F ; m{ <F:4 A:4>4 [G:48 A:48 B:48 C:58] r4 } >> | m{ C:54. B:48 A:44. G:48 } | m{ G:416 A:416 B:48 C:52. }\n",
    // A rest of several bars, a bass line, a cell of notes beside a chord.
    "Rests\n#F 96bpm 4/4 bass\n\nIN 4\nR1*4\n\nVS 4\nF m{ C:31 } | Bb // m{ D:32 } | m{ F:28 r8 F:28 r8 F:22 } | C\n",
    "In Six\n#D 72bpm 6/8 treble\n\nVS 4\n<< D ; m{ D:44. F#:48 E:48 D:48 } ; m{ A:34. A:34. } >> | m{ D:42.~ } | m{ D:44. r4. } | << A ; m{ E:48 r8 E:48 E:44. } >>\n",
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
    match dice.below(21) {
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
        19 => Change::ExchangeVoices,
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
    // It is as the bar it plays, which is looked at itself.
    let plays_again = |n: usize| read.replays[n].is_some();
    for voice in 0..4 {
        for (n, (made, read)) in made.voice_bars(voice).iter().zip(read.voice_bars(voice)).enumerate() {
            let silent = |bar: &Bar| {
                bar.events
                    .iter()
                    .all(|e| e.pitch().is_none() && !matches!(e.kind, EventKind::Slash))
            };
            if plays_again(n) || (silent(made) && silent(read)) {
                continue;
            }
            let (made, read) = (line(made), line(read));
            if made != read {
                return Some(format!("bar {} voice {}\n      {made}\n   reads\n      {read}", n + 1, voice + 1));
            }
        }
    }
    for (n, (made, read)) in made.chords.iter().zip(&read.chords).enumerate() {
        if !plays_again(n) && made.folded() != read.folded() {
            return Some(format!("chords of bar {}: {:?}\n   read {:?}", n + 1, made.folded(), read.folded()));
        }
    }
    None
}

#[test]
fn any_note_edit_is_written_and_reads_back_the_same() {
    let number = |name: &str, or: u64| std::env::var(name).ok().and_then(|n| n.parse().ok()).unwrap_or(or);
    let (first, walks, steps) = (number("EDITS_FIRST", 1), number("EDITS_WALKS", 52), number("EDITS_STEPS", 25));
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
                let to = (from + dice.below(6).saturating_sub(3)).min(had.bars.len() - 1);
                let mut picks: Vec<Pick> = notes::in_bars(&had, from, to);
                // What no page draws can't be selected.
                picks.retain(|pick| pick.voice == 0 || had.voice_bars(pick.voice)[pick.bar].written);
                let keep = 1 + dice.below(picks.len());
                let skip = dice.below(picks.len());
                picks = picks.into_iter().skip(skip).take(keep).collect();
                if picks.is_empty() {
                    continue;
                }
                match dice.below(14) {
                    0 | 1 => {
                        let to = Pos {
                            bar: dice.below(had.bars.len()),
                            tick: dice.of(&[0, 0, TICKS_PER_WHOLE / 4, TICKS_PER_WHOLE / 8]),
                        };
                        let voice = dice.of(&[0, 0, 1]);
                        let stretched = dice.of(&[None, None, Some(true), Some(false)]);
                        let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            copy(&had, &picks)
                                .and_then(|phrase| stretched.map_or(Ok(phrase.clone()), |double| phrase.stretched(double)))
                                .map_or_else(
                                    |_| Outcome::default(),
                                    |phrase| paste(&mut score, &mut picks.clone(), voice, to, &phrase),
                                )
                        }));
                        (format!("Paste {picks:?} at {to:?} voice {voice} double {stretched:?}"), made)
                    }
                    2 => {
                        let to = Pos {
                            bar: (picks[0].bar + dice.below(2)).min(had.bars.len() - 1),
                            tick: dice.of(&[0, TICKS_PER_WHOLE / 4, TICKS_PER_WHOLE / 2]),
                        };
                        let copied = dice.heads();
                        let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            notes::carry(&mut score, &mut picks.clone(), picks[0].pos(), to, copied)
                        }));
                        (format!("Carry {picks:?} to {to:?} copied {copied}"), made)
                    }
                    3 => (
                        format!("CloseUp {picks:?}"),
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            crate::edit::close_up::close_up(&mut score, &mut picks.clone())
                        })),
                    ),
                    5 | 6 => {
                        let (at, to) = (
                            picks[0].pos(),
                            Pos {
                                bar: dice.below(had.bars.len()),
                                tick: 0,
                            },
                        );
                        let token = dice.of(&["F#m7", "Bb/D", "4", "'G"]);
                        let value = crate::edit::Duration {
                            value: dice.of(&VALUES),
                            dots: 0,
                            tuplet: None,
                        };
                        let which = dice.below(5);
                        let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match which {
                            0 => symbols::take(&mut score, at),
                            1 => symbols::put(&mut score, at, token),
                            2 => symbols::carry(&mut score, at, to),
                            3 => rhythm::dot(&mut score, at),
                            _ => rhythm::strike(&mut score, at, value),
                        }));
                        let which = ["Take", "PutSymbol", "CarrySymbol", "DotChord", "Strike"][which];
                        (format!("{which} at {at:?} to {to:?} {token} {}", value.name()), made)
                    }
                    4 => (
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
                        || why.contains("than a sixty-fourth")
                        || why.contains("than a thirty-second") =>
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
            // The bars it says it left alone, and what plays one of them again.
            let named = |n: &usize| made.changed.contains(n) || had.replays[*n].is_some_and(|of| made.changed.contains(&of));
            let elsewhere = bars(&chart)
                .iter()
                .zip(bars(&after))
                .enumerate()
                .find(|(n, (was, now))| {
                    let pushed_into = n + 1 < had.replays.len() && named(&(n + 1));
                    let after = *n > 0 && named(&(n - 1));
                    !named(n) && music_of(was, pushed_into, after) != music_of(now, pushed_into, after)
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
