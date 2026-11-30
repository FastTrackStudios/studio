//! The lyrics model with plain values: lines from a synced `.lrc`, the
//! layers they carry, which line is sung when, sections, slides, anchors.
//! (The old crate had no tests; these were written with the port.)

use lyrics::{Anchor, Layer, Line, Lyrics, SLIDE_LINES, SectionSpan, Syllable, Word};

const LRC: &str = "\
[00:01.00]First line here
[00:03.00]Second line here
[00:05.00]
[00:07.00]Third after a gap
[00:09.00]Fourth line
";

fn line(start: f64, end: f64, text: &str) -> Line {
    Line {
        start,
        end,
        text: text.to_owned(),
        words: Vec::new(),
    }
}

#[test]
fn from_lrc_places_lines_at_the_offset_and_holds_the_last_to_the_end() {
    let lyrics = Lyrics::from_lrc(LRC, 10.0, 30.0);
    let starts: Vec<f64> = lyrics.lines.iter().map(|l| l.start).collect();
    assert_eq!(starts, [11.0, 13.0, 17.0, 19.0]);
    assert_eq!(lyrics.lines[3].end, 30.0, "the last line is held to `end`");
    assert_eq!(lyrics.lines[0].text, "First line here");
}

#[test]
fn a_timed_blank_line_is_a_gap_not_a_line() {
    let lyrics = Lyrics::from_lrc(LRC, 0.0, 20.0);
    assert_eq!(lyrics.lines.len(), 4);
    assert_eq!(lyrics.lines[1].end, 5.0, "the gap ends the line before it");
    assert_eq!(lyrics.line_at(6.0), None, "nothing is sung in the gap");
    assert_eq!(lyrics.line_reached(6.0), Some(1), "a display holds the last line");
}

#[test]
fn line_at_finds_the_line_being_sung() {
    let lyrics = Lyrics::from_lrc(LRC, 0.0, 20.0);
    assert_eq!(lyrics.line_at(0.5), None);
    assert_eq!(lyrics.line_at(1.0), Some(0));
    assert_eq!(lyrics.line_at(3.5), Some(1));
    assert_eq!(lyrics.line_at(19.0), Some(3));
}

#[test]
fn layers_follow_the_deepest_timing() {
    assert_eq!(Lyrics::default().deepest(), None);
    assert!(Lyrics::default().layers().is_empty());

    let mut lyrics = Lyrics {
        lines: vec![line(0.0, 2.0, "one two")],
    };
    assert_eq!(lyrics.deepest(), Some(Layer::Line));

    lyrics.lines[0].words.push(Word {
        start: 0.0,
        end: 1.0,
        text: "one".to_owned(),
        syllables: Vec::new(),
    });
    assert_eq!(lyrics.deepest(), Some(Layer::Word));

    lyrics.lines[0].words[0].syllables.push(Syllable {
        start: 0.0,
        end: 1.0,
        text: "one".to_owned(),
        pitch: None,
    });
    assert_eq!(lyrics.deepest(), Some(Layer::Syllable));

    lyrics.lines[0].words[0].syllables[0].pitch = Some(60);
    assert_eq!(lyrics.deepest(), Some(Layer::SyllableMidi));
    assert_eq!(lyrics.layers(), Layer::ALL.to_vec(), "every layer comes with the deepest");
}

#[test]
fn enhanced_lrc_word_stamps_become_words() {
    let lyrics = Lyrics::from_lrc("[00:01.00]<00:01.00>Hello <00:01.50>world\n", 0.0, 4.0);
    let words: Vec<(&str, f64, f64)> = lyrics.lines[0].words.iter().map(|w| (w.text.as_str(), w.start, w.end)).collect();
    assert_eq!(words, [("Hello", 1.0, 1.5), ("world", 1.5, 4.0)]);
}

#[test]
fn a_pickup_stays_with_the_section_it_leads_into() {
    let lyrics = Lyrics {
        lines: vec![line(9.0, 12.0, "pickup into the chorus"), line(12.0, 14.0, "chorus")],
    };
    let spans = [
        SectionSpan {
            name: "VS 1".to_owned(),
            start: 0.0,
            end: 10.0,
        },
        SectionSpan {
            name: "CH 1".to_owned(),
            start: 10.0,
            end: 20.0,
        },
    ];
    let sections = lyrics.sections(&spans);
    assert_eq!(sections[0].lines, 0..0, "the verse keeps no line");
    assert_eq!(sections[1].lines, 0..2);
}

#[test]
fn slides_take_lines_per_slide_and_never_cross_a_section() {
    let lyrics = Lyrics {
        lines: (0..5).map(|i| line(f64::from(i), f64::from(i) + 1.0, "x")).collect(),
    };
    let spans = [
        SectionSpan {
            name: "VS".to_owned(),
            start: 0.0,
            end: 3.0,
        },
        SectionSpan {
            name: "CH".to_owned(),
            start: 3.0,
            end: 5.0,
        },
    ];
    let sections = lyrics.sections(&spans);
    let slides = lyrics.slides(&sections, SLIDE_LINES);
    let shape: Vec<(usize, std::ops::Range<usize>)> = slides.iter().map(|s| (s.section, s.lines.clone())).collect();
    assert_eq!(shape, [(0, 0..2), (0, 2..3), (1, 3..5)]);
    assert_eq!((slides[0].start, slides[0].end), (0.0, 2.0));
}

#[test]
fn an_anchor_is_read_from_the_lrc_and_names_lettered_parts() {
    let anchor = Anchor::in_lrc("[#anchor: VS 1 | -1 | And I'm clean | drop-before]\n[00:01.00]x\n").expect("an anchor");
    assert_eq!(
        anchor,
        Anchor {
            section: "VS 1".to_owned(),
            beats: -1.0,
            line: "And I'm clean".to_owned(),
            drop_before: true,
        }
    );
    assert!(anchor.names("VS 1") && anchor.names("vs 1a"));
    assert!(!anchor.names("VS 12") && !anchor.names("VS 2"));
    assert_eq!(Anchor::in_lrc("[00:01.00]no anchor\n"), None);
}
