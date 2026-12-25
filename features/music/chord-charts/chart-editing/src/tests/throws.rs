//! The charts and the edits thrown at them: what the tests that try every
//! edit share (`keyflow-pages`' reads this file too).

use chart::{
    Articulation, BarMark, BarRange, Barline, ChartAction, ChartPage, Feel, Gradual, HeaderField, Navigation, Push, SlotKind, Starts,
    Swell, Syllable, Way,
};

/// The charts edited, each with what the others don't have.
pub(crate) const CHARTS: [&str; 13] = [
    "Plain\n#G 100bpm 4/4\n\nVS 4\nG\nD\nEm\nC\n\nCH 4\nC | D | G // Em // | G\n",
    // A count-in, marks, cues, a bar played again, words, a rest of several bars.
    "Made Up (Demo) - Nobody\nTranscribed By Someone\n#A 120bpm 4/4\n\nCount 2\n\nIN 2\n\"Keys only\" A\n%\n\nVS 4 (soft)\ndyn mp\n@drums \"Brushes\"\nA // 'E //\nF#m_2 F#m_4 r4\nhairpin < 1..4\nD // E \\fermata //\nA\n[lyrics lrc]\n@1 Ama- @1:3 zing @2 grace\n[lyrics 2]\n@1 Then @3 came\n\nCH 6 #Bb\nBb | Gm | Eb | F\nEb_2. F_4\nF_2 r2\n\nOUT 5\nBb\nR1*4\n",
    // Repeats and endings, road signs.
    "Signs\n#C 96bpm 4/4\n\nVS 4\n|: C | F | [1] G :| [2] C |\n\nCH 4\n\"Segno\" F\nG\nAm\nC\n",
    // Notes over chords, two voices.
    "Tune\n#C 100bpm 4/4 treble\n\nVS 4\n<< C ; m{ C:44 D:48 E:48 F:42 } >>\nF\nm{ G:42 C:52 }\nG\n\nCH 2\nm{ C:44 r4 E:42~ }\nm{ E:41 }\n",
    // In six, chords by number, a line played twice, a section again.
    "Six\nbAb 72bpm 6/8\n\nVS 4\n1 | 5/7 | 6m | 4\n\nCH 4\n4 | 1 x2\n\nVS\n",
    // Three, a meter for one bar, another from then on.
    "Three\n#D 140bpm 3/4\n\nIN 2\nD\nA\n\nVS 4\nD_2 G_4 | A\n!T4/4 Bm // G //\nT2/4 A\n\nBR 2 #E\nE | B7\n",
    "New Chart\n#C 120bpm 4/4\n\nVS 4\nr1\nr1\nr1\nr1\n",
    // Lines of barlined bars, a remark after one, a line played again.
    "Rows\n#E 88bpm 4/4\n\nVS 8\n| E | B/D# | C#m7 | A |\n| E | B/D# | C#m7 // A // | A | ; softer\n\nCH 8\nA B | C#m7 E/G# | A | B x2\n\nVS\n\nOUT 2\nE\nE \\fermata\n",
    // A pickup, a push over the barline, a swing, a new tempo and key in a line.
    "Lean\nbEb 132bpm 4/4\n\nIN 2\n!T1/4 pickup Bb7\nEb | 'Ab // 'Bb //\n\nVS 4\n^\"Swing\" Eb | 'Cm | ->120bpm Fm7 | Bb7\n\nBR 4 #F\n'F#m // E // | D | E | 'F#m\n\nVS 4\nEb | Cm | Fm7 | Bb7\n",
    // Voices over a line's bars, two of them in one, played again.
    "Layers\n#D 92bpm 4/4 treble\n\nVS 4\n<< D // G // ; m{ D:48 E:48 F#:48 G:48 A:42 } >> | A | << Bm ; m{ B:41 } ; m{ D:42 F#:42 } >> | G\n\nCH 4\n<< D ; m{ A:44 B:44 A:42 } >> | G x2\n[lyrics lrc]\n@1 Lay- ers @2 sing @3 on and @4 on\n",
    // Bars of notes between barlines, held over them, with graces and triplets.
    "Lines\n#G 104bpm 3/4 treble\n\nVS 4\nm{ G:44 A:44 B:44~ } | m{ B:42 r4 } | m{ C:48t D:48t E:48t D:42 } | m{ G:42. }\n\nCH 4\nG m{ B:42. } | C m{ C:44 E:44 G:44 } | D m{ F#:42. } | r1\n",
    // Sections by their own names, one again in another key, a rest of several.
    "Names\n#C 76bpm 4/4\n\n[Opening] 2\nC | F/A\n\nVS 4\nC | G/B | Am7 | F\n\n[Tag 1] 2\nF // G // | C\n\nVS 4 #D\n\nOUT 6\nR1*4\nC | C\n",
    // Bars repeated by their signs, endings, a jump back.
    "Signs Two\n#A 118bpm 4/4\n\nIN 4\nA | % | D | %\n\nVS 6\n\"Segno\" |: A | E/G# | F#m7 | [1] D :| [2] E | A\n\nCH 4\nD E | F#m7 // E // | D | \"D.S. al Fine\" E\n\nOUT 1\n\"Fine\" A\n",
];

/// The same throws every run.
pub(crate) struct Dice(pub(crate) u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u32) -> u32 {
        (self.next() % u64::from(n.max(1))) as u32
    }

    fn of<T: Clone>(&mut self, these: &[T]) -> T {
        these[self.below(these.len() as u32) as usize].clone()
    }

    fn heads(&mut self) -> bool {
        self.below(2) == 0
    }
}

const CHORDS: [&str; 10] = ["Dm7", "F#m", "Bb", "C/E", "Gsus4", "Am7b5", "E7", "Cadd9", "B7(b9)", "A"];
const KEYS: [&str; 6] = ["A", "Bb", "F#m", "Eb", "D", "C"];

fn mark(dice: &mut Dice) -> BarMark {
    let beat = 1 + dice.below(3) as u8;
    let bars = 1 + dice.below(3) as u8;
    match dice.below(15) {
        0 => BarMark::Dynamic {
            level: dice.of(&["pp", "mf", "ff", "sfz"]).to_owned(),
            beat,
        },
        1 => BarMark::Tempo { bpm: 60 + dice.below(90) },
        2 | 3 => {
            let (numerator, denominator) = dice.of(&[(3, 4), (4, 4), (2, 4), (6, 8), (5, 4), (7, 8)]);
            BarMark::Meter {
                numerator,
                denominator,
                once: dice.heads(),
            }
        }
        4 => BarMark::RepeatStart,
        5 => BarMark::RepeatEnd {
            times: 2 + dice.below(2) as u8,
        },
        6 => BarMark::Ending {
            number: 1 + dice.below(2) as u8,
        },
        7 => BarMark::Navigation {
            sign: dice.of(&Navigation::ALL),
        },
        8 => BarMark::Feel { feel: dice.of(&Feel::ALL) },
        9 => BarMark::Break {
            starts: dice.of(&[Starts::Line, Starts::Page]),
        },
        10 => BarMark::Barline {
            line: dice.of(&Barline::ALL),
        },
        11 => BarMark::Hairpin {
            swell: dice.of(&[Swell::Crescendo, Swell::Diminuendo]),
            bars,
            beat,
            until: 0,
        },
        12 => BarMark::Gradual {
            change: dice.of(&Gradual::ALL),
            bars,
            beat,
            until: 0,
            to: dice.heads().then_some(70),
        },
        13 => BarMark::ATempo { beat },
        _ => match dice.below(3) {
            0 => BarMark::RepeatBar,
            1 => BarMark::RepeatBars { bars: 2 },
            _ => BarMark::RepeatBars { bars: 4 },
        },
    }
}

/// An edit of `page`, any there is, on any of its bars.
pub(crate) fn action(dice: &mut Dice, page: &ChartPage) -> ChartAction {
    let count = page.bars().count() as u32;
    let sections = page.sections.len() as u32;
    let bar = 1 + dice.below(count);
    let on = page.bar(bar).expect("a bar of the page");
    // A beat something is written on more often than not.
    let written: Vec<u32> = on
        .slots
        .iter()
        .filter(|slot| slot.at % on.beat_ticks() == 0 && matches!(slot.kind, SlotKind::Chord { .. }))
        .map(|slot| slot.at / on.beat_ticks() + 1)
        .collect();
    let beat = if written.is_empty() || dice.below(3) == 0 {
        1 + dice.below(on.beats())
    } else {
        dice.of(&written)
    };
    let to = (bar + dice.below(4)).min(count);
    let range = BarRange { from: bar, to };
    let numbers = page.in_numbers();
    match dice.below(27) {
        0..=2 => ChartAction::SetChord {
            bar,
            beat,
            chord: if numbers {
                dice.of(&["2m7", "5/7", "b7", "4", "1maj7"]).to_owned()
            } else {
                dice.of(&CHORDS).to_owned()
            },
        },
        3 => ChartAction::SetRest { bar, beat },
        4 => ChartAction::CarryOver { bar, beat },
        5 => ChartAction::SetPush {
            bar,
            beat,
            pushed: dice.below(4) > 0,
            by: dice.of(&Push::ALL),
        },
        6 => ChartAction::AddBar {
            after: dice.below(count + 1),
        },
        7 => ChartAction::RemoveBar { bar },
        8 => ChartAction::RemoveBars { from: bar, to },
        9 => ChartAction::InsertBars {
            before: bar,
            bars: dice.of(&["", "C | Am", "F_2 G_2", "m{ C:44 D:44 E:42 }"]).to_owned(),
        },
        10 => ChartAction::SetPickup {
            numerator: dice.below(3) as u8,
            denominator: 4,
        },
        11 => ChartAction::NameSection {
            section: 1 + dice.below(sections),
            name: dice.of(&["Verse", "Chorus", "Tag", "Bridge", "Down Chorus"]).to_owned(),
        },
        12 => ChartAction::MoveSection {
            section: 1 + dice.below(sections),
            to: 1 + dice.below(sections),
        },
        13 | 14 => ChartAction::SetKey {
            bar,
            key: if dice.below(3) == 0 { "" } else { dice.of(&KEYS) }.to_owned(),
        },
        15 => ChartAction::TransposeChart {
            semitones: dice.below(11) as i8 - 5,
            bars: dice.heads().then_some(range),
        },
        16 => ChartAction::TransposeChartTo {
            key: dice.of(&["A", "Gb", "E", "Bb"]).to_owned(),
            way: Way::Closest,
            bars: dice.heads().then_some(range),
        },
        17 => ChartAction::SetLyric {
            bar,
            words: dice
                .of(&["sing it now", "", ":2 oh, my", "2. again we go", "[oh] a | b", "Señor – don't"])
                .to_owned(),
        },
        18 => ChartAction::SetSyllables {
            verse: 1 + dice.below(2),
            syllables: vec![Syllable {
                bar,
                at: (beat - 1) * on.beat_ticks(),
                word: dice.of(&["night", "Ho-", "_", "", "[oh]", "né|e"]).to_owned(),
                starts_line: dice.heads(),
            }],
        },
        19..=21 => ChartAction::SetBarMark {
            bar,
            mark: mark(dice),
            on: dice.below(4) > 0,
        },
        22 => ChartAction::WriteBars {
            bar,
            bars: dice.of(&["C | Am | F_2 G_2", "Dm7", "r1", "m{ E:44 F:44 G:42 }"]).to_owned(),
        },
        23 => ChartAction::SetCue {
            bar,
            cue: dice
                .of(&[
                    "Tracks only",
                    "^Lift",
                    "@drums Fill",
                    "@drums",
                    "",
                    "\"\"",
                    "it's | [here] x2",
                    "Né – slow",
                ])
                .to_owned(),
        },
        24 => ChartAction::SetArticulation {
            bar,
            beat,
            articulation: dice.of(&Articulation::ALL),
            on: dice.below(4) > 0,
        },
        25 => ChartAction::AddSection {
            after: dice.below(sections + 1),
            name: dice.of(&["Chorus", "Break", "Chorus (down)", "Café 2nd", "A minor"]).to_owned(),
            bars: 1 + dice.below(4),
        },
        _ => {
            let (field, value) = dice.of(&[
                (HeaderField::Title, "Another Name"),
                (HeaderField::Title, "Née: Live"),
                (HeaderField::Title, "Chorus"),
                (HeaderField::Title, "7/8 Blues"),
                (HeaderField::Title, "A Minor Thing"),
                (HeaderField::Title, "; Hush"),
                (HeaderField::Subtitle, "live"),
                (HeaderField::Credit, "Someone Else"),
                (HeaderField::Subtitle, "a; b - [c] | d"),
                (HeaderField::CountIn, "1"),
                (HeaderField::CountIn, "0"),
                (HeaderField::Clef, "treble"),
                (HeaderField::Part, "Alto sax"),
                (HeaderField::Swing, "triplet"),
                (HeaderField::StaffSize, "90"),
                (HeaderField::BarsPerLine, "4"),
                (HeaderField::Paper, "letter"),
                (HeaderField::Footer, "Sunday"),
                (HeaderField::CourtesySigns, "false"),
                (HeaderField::Fretboards, "guitar"),
                (HeaderField::Subtitle, ""),
                (HeaderField::Footer, ""),
                (HeaderField::Swing, ""),
            ]);
            ChartAction::SetHeader {
                field,
                value: value.to_owned(),
            }
        }
    }
}
