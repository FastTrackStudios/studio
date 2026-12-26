//! Chart to MusicXML to chart: the same facts, and the same music.

use chart_midi::shape::{Feature, shape};
use chord_chart::Chart;

use super::{chart, charts::CASES};
use crate::{
    Format, export,
    harmony::Harmony,
    rhythm::Ticks,
    score::{Score, Tone},
};

/// The chart `text` comes back as after a trip through MusicXML, as text.
fn back(chart: &Chart) -> (String, Vec<String>) {
    let out = export(chart, Format::MusicXml);
    let read = keyflow_import::import("trip.musicxml", &out.bytes).unwrap_or_else(|why| panic!("the export reads: {why}"));
    (read.text, read.losses)
}

/// Every chord from when it's heard to when the next one is: a chord held or
/// struck again counts once, however it's written.
fn heard(score: &Score) -> Vec<(Ticks, Ticks, Harmony)> {
    let mut out: Vec<(Ticks, Ticks, Harmony)> = Vec::new();
    for bar in &score.bars {
        for sounding in &bar.chords {
            let harmony = Harmony::of(&sounding.chord.parsed, sounding.key).expect("a chord with a root");
            let (start, end) = (bar.at + sounding.start, bar.at + sounding.end);
            match out.last_mut() {
                Some(last) if last.2 == harmony && last.1 >= start => last.1 = end,
                _ => out.push((start, end, harmony)),
            }
        }
    }
    out
}

fn tunes<'s>(score: &'s Score) -> Vec<&'s Vec<Vec<Tone>>> {
    score.bars.iter().map(|bar| &bar.voices).collect()
}

fn words(score: &Score) -> Vec<(Ticks, usize, String, bool, bool)> {
    score
        .bars
        .iter()
        .flat_map(|bar| {
            bar.sung
                .iter()
                .map(|sung| (bar.at + sung.at, sung.verse, sung.text.clone(), sung.hyphen, sung.held))
        })
        .collect()
}

#[test]
fn every_chart_comes_back_from_musicxml_as_it_was() {
    let mut wrong = Vec::new();
    for case in CASES {
        let first = chart(case.text);
        let (text, losses) = back(&first);
        let again = chart(&text);
        let differs = shape(&first).differences(&shape(&again));
        let which: Vec<Feature> = differs.iter().map(|(feature, _)| *feature).collect();
        if which != case.differs || !losses.is_empty() {
            wrong.push(format!("== {}: {losses:?} {differs:#?}\n{text}", case.name));
        }
    }
    assert!(wrong.is_empty(), "{} of {} charts:\n{}", wrong.len(), CASES.len(), wrong.join("\n"));
}

#[test]
fn what_is_heard_is_the_same_however_it_is_written() {
    for case in CASES {
        let first = chart(case.text);
        let again = chart(&back(&first).0);
        let (first, again) = (Score::of(&first), Score::of(&again));
        assert_eq!(heard(&first), heard(&again), "{}: its chords", case.name);
        assert_eq!(tunes(&first), tunes(&again), "{}: its melodies", case.name);
        assert_eq!(words(&first), words(&again), "{}: its words", case.name);
    }
}

#[test]
fn a_second_trip_changes_nothing() {
    for case in CASES {
        let once = back(&chart(case.text)).0;
        let twice = back(&chart(&once)).0;
        assert_eq!(once, twice, "{}", case.name);
    }
}

/// A B♭ part goes out as it's read and says so, and comes back in the key it
/// sounds in, note for note; the octave a sax reads above its sound too.
#[test]
fn a_transposing_part_comes_back_as_it_sounds() {
    const TUNE: &str =
        "Made Up - Nobody\nbEb 100bpm 4/4 treble\n\nVS 2\n<< Eb ; m{ Eb:44 F:44 G:44 Ab:44 } >>\n<< Bb/D ; m{ B:42 C:52 } >>\n";
    for (ways, transpose) in [
        (&[2][..], "<diatonic>-1</diatonic><chromatic>-2</chromatic>"),
        (&[9], "<diatonic>-5</diatonic><chromatic>-9</chromatic>"),
    ] {
        let part = chart_editing::part_of(TUNE, ways, "Their part", true).unwrap();
        let out = crate::part_as_musicxml(
            &part.text,
            crate::Transposed {
                steps: part.steps,
                semitones: part.semitones.into(),
            },
        )
        .unwrap();
        let xml: String = String::from_utf8(out.bytes.clone()).unwrap().split_whitespace().collect();
        assert!(xml.contains(&format!("<transpose>{transpose}</transpose>")), "{xml}");
        assert!(xml.contains("Theirpart</part-name>"), "{xml}");
        let read = keyflow_import::import("trip.musicxml", &out.bytes).unwrap();
        assert!(read.text.contains("#Eb 100bpm") && read.text.contains("Bb/D"), "{}", read.text);
        assert_eq!(
            tunes(&Score::of(&chart(&read.text))),
            tunes(&Score::of(&chart(TUNE))),
            "{}",
            read.text
        );
    }
}

/// B♭ parts of a chart in B are written in D♭, two letters up; its verse in G
/// is in A, one up: said again there, or the verse would be in F double sharp.
#[test]
fn a_part_says_again_how_it_is_written_in_a_new_key() {
    let tune = "Made Up - Nobody\n#B 100bpm 4/4\n\nVS\nB | E\n\nCH #G\nG | C\n";
    let part = chart_editing::part_of(tune, &[2], "Their part", true).unwrap();
    let written = crate::Transposed {
        steps: part.steps,
        semitones: part.semitones.into(),
    };
    let xml = String::from_utf8(crate::part_as_musicxml(&part.text, written).unwrap().bytes).unwrap();
    let letters: Vec<&str> = xml.split("<diatonic>").skip(1).filter_map(|rest| rest.split('<').next()).collect();
    assert_eq!(letters, ["-2", "-1"], "{xml}");
}

/// A sign for two bars, and one for four, go out and come back as they are.
#[test]
fn a_sign_for_several_bars_comes_back_as_one() {
    for (bars, sign) in [("C\nF", "%%"), ("C\nF\nG\nAm", "%%%%")] {
        let text = format!("Made Up - Nobody\n#C 100bpm 4/4\n\nVS\n{bars}\n{sign}\nG\n");
        let written = chart(&text);
        let xml = String::from_utf8(export(&written, Format::MusicXml).bytes).unwrap();
        let (read, _) = back(&written);
        let count = sign.len();
        assert!(
            xml.contains(&format!("<measure-repeat type=\"start\">{count}</measure-repeat>")),
            "{xml}"
        );
        assert!(read.lines().any(|line| line == sign), "{read}");
        assert_eq!(chart(&read).sections[0].measures().len(), count * 2 + 1, "{read}");
    }
}

#[test]
fn a_chord_under_a_resting_tune_goes_on() {
    let text = back(&chart(
        "Song - Nobody\n#C 100bpm 4/4 treble\n\nVS\n<< C ; m{ C:41 } >>\n<< C ; m{ r1 } >>\n",
    ))
    .0;
    let bars = chart(&text);
    let last = bars.sections.last().unwrap().measures().last().unwrap();
    assert_eq!(last.chords.first().map(|chord| chord.full_symbol.as_str()), Some("C"), "{text}");
}

#[test]
fn swing_comes_back_as_it_was() {
    let text = back(&chart("Song - Nobody\n#C 100bpm 4/4 treble\n\\swing 0.62\n\nVS\nC F\n")).0;
    assert!(text.contains("swing 0.62\n") || text.contains("swing = 0.62\n"), "{text}");
}

#[test]
fn a_tie_between_slashes_and_a_note_left_to_ring_come_back() {
    let (text, _) = back(&chart("VS 1\n<< C ; m{ C:44 s4 /4~ /4 } >>\n"));
    assert!(text.contains("/4~"), "{text}");
    let (text, _) = back(&chart("VS 1\n<< C ; m{ C:44-lv C:44 D:42 } >>\n"));
    assert!(text.contains("-lv") && !text.contains('~'), "{text}");
}

#[test]
fn a_silence_under_a_tune_comes_back_as_one() {
    for bars in [
        "<< C ; m{ E:41 } >>\n<< r1 ; m{ G:41 } >>\n<< F ; m{ A:41 } >>",
        "<< C_2 r2 ; m{ E:42 G:42 } >>\n<< F ; m{ A:41 } >>\n<< G ; m{ G:41 } >>",
        "<< C ; m{ E:41 } >>\n<< r2 C_2 ; m{ G:41 } >>\n<< ^\"N.C.\" r1 ; m{ A:41 } >>",
    ] {
        let chart = chart(&format!("VS 3\n{bars}\n"));
        let out = String::from_utf8(export(&chart, Format::MusicXml).bytes).unwrap();
        let (before, _) = out.split_once("<kind text=\"\">none").expect("the silence is written");
        assert!(before.trim_end().ends_with("</root>"), "{out}");
        let (text, _) = back(&chart);
        let again = super::chart(&text);
        assert_eq!(heard(&Score::of(&again)), heard(&Score::of(&chart)), "{text}");
        assert_eq!(text.matches("N.C.").count(), bars.matches("N.C.").count(), "{text}");
    }
}

#[test]
fn a_pulled_chord_is_struck_once() {
    let text = back(&chart("Song - Nobody\n#C 100bpm 4/4 treble\n\nVS\nC // G' //\n")).0;
    let chart = chart(&text);
    let bars = chart.sections.iter().flat_map(|section| section.measures());
    let late = bars.flat_map(|bar| &bar.chords).filter(|chord| chord.full_symbol == "G");
    assert_eq!(late.count(), 1, "{text}");
}
