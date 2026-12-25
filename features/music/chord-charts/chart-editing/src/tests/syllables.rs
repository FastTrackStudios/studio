//! Syllables written one at a time: each in its place, everything else
//! where it was.

use chart::{ChartAction, ChartRefusal, Syllable, TICKS_PER_WHOLE};

use crate::edit_text;

const BEAT: u32 = TICKS_PER_WHOLE / 4;
const CHART: &str = "Song\n#C 120bpm 4/4\n\nVS 2\nC\nF\n\nCH 2\nG\nC\n";

fn at(bar: u32, beat: f64, word: &str) -> Syllable {
    Syllable {
        bar,
        at: ((beat - 1.0) * f64::from(BEAT)).round() as u32,
        word: word.into(),
        starts_line: false,
    }
}

fn sing(text: &str, verse: u32, syllables: &[Syllable]) -> String {
    let action = ChartAction::SetSyllables {
        verse,
        syllables: syllables.to_vec(),
    };
    edit_text(text, &action).unwrap_or_else(|why| panic!("{action:?}: {why}\n{text}"))
}

fn page(text: &str) -> chart::ChartPage {
    let tempo = tempo_map::TempoMap::constant(
        120.0,
        tempo_map::TimeSignature {
            numerator: 4,
            denominator: 4,
        },
    );
    crate::page_of(text, &tempo, "x").expect("a page")
}

fn sung(text: &str, bar: u32) -> Vec<(u32, u32, String)> {
    page(text)
        .bar(bar)
        .unwrap()
        .sung
        .iter()
        .map(|s| (s.verse, s.at, s.word.clone()))
        .collect()
}

#[test]
fn a_syllable_at_a_time_makes_a_lane() {
    let mut text = CHART.to_owned();
    for syllable in [
        at(1, 1.0, "Si-"),
        at(1, 2.5, "lent"),
        at(1, 4.0, "night"),
        at(2, 1.0, "_"),
        at(3, 1.0, "Ho-"),
    ] {
        text = sing(&text, 1, &[syllable]);
    }
    assert_eq!(
        text,
        "Song\n#C 120bpm 4/4\n\nVS 2\nC\nF\n[lyrics lrc]\n@1 Si- @1:2.5 lent @1:4 night @2 _\n\nCH 2\nG\nC\n[lyrics lrc]\n@1 Ho-\n"
    );
    assert_eq!(
        sung(&text, 1),
        [
            (1, 0, "Si-".into()),
            (1, BEAT * 3 / 2, "lent".into()),
            (1, BEAT * 3, "night".into())
        ]
    );
}

const TWO: &str = "Song\n#C 120bpm 4/4\n\nVS 2\nC\nF\n[lyrics lrc]\n@1 First I @1:3.5 went @1:4 to\n@2 the sea ; quietly\n[lyrics 2]\n@1:1.333 Then @2:2 came\n\nCH 2\nG\nC\n";

#[test]
fn the_other_words_and_verses_keep_their_exact_places() {
    // One changed, in each verse.
    let went = sing(TWO, 1, &[at(1, 3.5, "swam")]);
    assert_eq!(went, TWO.replace("went", "swam"));
    let came = sing(TWO, 2, &[at(1, 4.0 / 3.0, "When")]);
    assert_eq!(came, TWO.replace("Then", "When"));
    // One taken away; the words with no place of their own keep theirs.
    assert_eq!(sing(TWO, 1, &[at(1, 1.0, "")]), TWO.replace("@1 First I @1:3.5", "@1:3.5"));
    assert_eq!(sing(TWO, 1, &[at(1, 4.0, "")]), TWO.replace(" @1:4 to\n", "\n"));
    // One put between, before a bar's first, and on a bar's own line.
    assert_eq!(sing(TWO, 1, &[at(1, 2.0, "once")]), TWO.replace("I @1:3.5", "I @1:2 once @1:3.5"));
    assert_eq!(
        sing(TWO, 1, &[at(2, 1.0, "the"), at(2, 2.0, "sea")]),
        TWO.replace("the sea ;", "the @2:2 sea ;")
    );
    // Taken away and put back is as it was.
    assert_eq!(sing(&sing(TWO, 1, &[at(1, 3.5, "")]), 1, &[at(1, 3.5, "went")]), TWO);
    // A triplet's place is the note's own.
    assert_eq!(sung(TWO, 1).last(), Some(&(2, BEAT / 3, "Then".into())));
}

#[test]
fn words_with_no_place_of_their_own_are_given_one_when_what_they_follow_goes() {
    let text = CHART.replace("F\n\n", "F\n[lyrics lrc]\n@1:3 Light the\nlantern\n@2 high\n\n");
    let put = sing(&text, 1, &[at(1, 4.0, "now")]);
    assert!(put.contains("@1:3 Light the\nlantern @1:4 now\n@2 high\n"), "{put}");
    let kept: Vec<_> = sung(&put, 1).into_iter().map(|(_, at, word)| (at, word)).collect();
    assert_eq!(
        kept,
        [
            (BEAT * 2, "Light".into()),
            (BEAT * 2, "the".into()),
            (BEAT * 2, "lantern".into()),
            (BEAT * 3, "now".into())
        ]
    );
}

#[test]
fn pasted_lines_are_the_lanes_lines_and_cross_sections() {
    let line = |syllable: Syllable| Syllable {
        starts_line: true,
        ..syllable
    };
    let text = sing(
        CHART,
        1,
        &[
            at(1, 1.0, "Si-"),
            at(1, 2.0, "lent"),
            line(at(2, 1.0, "Ho-")),
            at(2, 2.0, "ly"),
            line(at(3, 1.0, "All")),
        ],
    );
    assert!(
        text.contains("[lyrics lrc]\n@1 Si- @1:2 lent\n@2 Ho- @2:2 ly\n\nCH 2\nG\nC\n[lyrics lrc]\n@1 All\n"),
        "{text}"
    );
}

#[test]
fn an_emptied_lane_goes_and_a_verse_needs_the_one_before() {
    let one = sing(CHART, 1, &[at(2, 1.0, "word")]);
    assert_eq!(sing(&one, 1, &[at(2, 1.0, "")]), CHART);
    let refused = edit_text(
        CHART,
        &ChartAction::SetSyllables {
            verse: 2,
            syllables: vec![at(1, 1.0, "x")],
        },
    );
    assert_eq!(
        refused,
        Err(ChartRefusal::CannotEdit {
            bar: 1,
            why: "its section has no verse 1 yet".into()
        })
    );
    let second = sing(&one, 2, &[at(1, 1.0, "x")]);
    assert!(second.contains("@2 word\n[lyrics 2]\n@1 x\n\nCH 2"), "{second}");
    // Past the bar's end, and what a lane can't hold.
    assert!(
        page(CHART)
            .check(&ChartAction::SetSyllables {
                verse: 1,
                syllables: vec![at(1, 5.0, "x")]
            })
            .is_err()
    );
    assert!(
        page(CHART)
            .check(&ChartAction::SetSyllables {
                verse: 1,
                syllables: vec![at(1, 1.0, "a;b")]
            })
            .is_err()
    );
}

#[test]
fn a_section_played_again_by_its_name_alone_has_words_of_its_own() {
    let text = "Song\n#C 120bpm 4/4\n\nVS 2\nC\nF\n\nCH 1\nG\n\nVS 2\n";
    let edited = sing(text, 1, &[at(4, 1.0, "Second")]);
    assert!(edited.ends_with("\nVS 2\n[lyrics lrc]\n@1 Second\n"), "{edited}");
    assert_eq!(page(&edited).bars().count(), page(text).bars().count());
    assert_eq!(sung(&edited, 4), [(1, 0, "Second".into())]);
}

/// The way a song keeps its chart, as MIDI, keeps each syllable's place.
#[test]
fn syllables_come_back_from_the_song_as_written() {
    let text = sing(
        CHART,
        1,
        &[at(1, 1.0, "Si-"), at(1, 4.0 / 3.0, "lent"), at(1, 3.0, "night"), at(2, 1.0, "_")],
    );
    let chart = keyflow_lang::text::chart::read_chart(&text).unwrap();
    let layout = chart_apply::layout(&text).unwrap();
    let back = chart_midi::read(&chart_midi::write(&chart, &layout.bars)).unwrap();
    assert_eq!((sung(&back, 1), sung(&back, 2)), (sung(&text, 1), sung(&text, 2)));
}

/// Bars that share their text (`x2`) or play another's don't stop a word
/// anywhere: every bar of a whole chart takes one, and only it changes.
#[test]
fn every_bar_of_a_chart_takes_a_word() {
    let text = include_str!("../../../../keyflow/keyflow-lang/fixtures/charts/harbor-lights.kf");
    let before = page(text);
    assert!(before.bars().count() > 40);
    for bar in before.bars() {
        let edited = sing(text, 1, &[at(bar.number, 2.0, "word")]);
        let after = page(&edited);
        for (had, has) in before.bars().zip(after.bars()) {
            let words: Vec<_> = has.sung.iter().map(|sung| sung.word.as_str()).collect();
            assert_eq!(
                words,
                if had.number == bar.number { vec!["word"] } else { vec![] },
                "bar {} of {}",
                had.number,
                bar.number
            );
            assert_eq!((&had.slots, had.meter), (&has.slots, has.meter), "bar {}", had.number);
        }
        assert_eq!(sing(&edited, 1, &[at(bar.number, 2.0, "")]), text);
    }
}

#[test]
fn words_in_a_section_with_a_melody_after_them_stay_on_their_own_line() {
    let text = "Steady\n#C 120bpm 4/4\n\nVS 2\nC F\n[lyrics lrc]\n@1 One\n[melody] m{ C5:1 | D5:1 }\n";
    let written = sing(text, 1, &[at(1, 2.0, "two"), at(2, 1.0, "three")]);
    let (words, melody) = written.split_once("[melody]").expect("the melody is there");
    assert!(words.contains("two") && words.contains("three"), "{written}");
    assert_eq!(melody, " m{ C5:1 | D5:1 }\n");
    assert_eq!(sung(&written, 1).len(), 2, "both on the page: {written}");
}
