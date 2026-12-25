//! Text a chart holds that was read as something else, dropped without a
//! word, or took the reader down.

use crate::text::bar_times::{BarClock, bar_times};
use crate::text::chart::{Chart, parse_chart};
use crate::text::ide::analyze;

fn chart(body: &str) -> Chart {
    parse_chart(&format!("Song - Nobody\n120bpm 4/4 #C\n\n{body}\n")).unwrap()
}

/// Each section's name and its bars' chords.
fn bars(chart: &Chart) -> Vec<(String, Vec<String>)> {
    let symbols = |bar: &crate::text::chart::types::Measure| {
        bar.chords
            .iter()
            .map(|chord| chord.full_symbol.clone())
            .collect::<Vec<_>>()
            .join(" ")
    };
    let named = chart.sections.iter().filter(|section| !section.measures().is_empty());
    named
        .map(|section| (section.section.display_name(), section.measures().iter().map(symbols).collect()))
        .collect()
}

fn named(all: &[(&str, &[&str])]) -> Vec<(String, Vec<String>)> {
    all.iter()
        .map(|(name, bars)| ((*name).to_owned(), bars.iter().map(|bar| (*bar).to_owned()).collect()))
        .collect()
}

/// The chords in the order they're played.
fn played(body: &str) -> String {
    let chart = chart(body);
    let written: Vec<String> = bars(&chart).into_iter().flat_map(|(_, bars)| bars).collect();
    bar_times(&chart, BarClock::at(0.0))
        .iter()
        .take(40)
        .map(|bar| written[bar.bar].clone())
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn letters_of_any_language_can_be_typed() {
    for word in ["voilà", "Å", "a\u{a0}b", "…", "naïve\u{85}x"] {
        let text = format!("Song - Nobody\n120bpm 4/4 #C\n\nVS 1\nC {word}\n");
        let _ = parse_chart(&text);
        let _ = analyze(&text);
    }
}

#[test]
fn a_count_too_big_to_be_meant_is_refused() {
    for body in [
        "VS 8\nr1 x^",
        "VS\nC x999999999",
        "VS\nC %999999999",
        "VS\nC .999999999",
        "VS 999999999\nC",
        "VS\nr1 x999999999",
    ] {
        let _ = parse_chart(&format!("Song - Nobody\n120bpm 4/4 #C\n\n{body}\n"));
    }
}

#[test]
fn a_rest_repeats_to_fill_its_section() {
    assert_eq!(chart("VS 8\nr1 x^").sections[0].measures().len(), 8);
    assert_eq!(chart("VS 8\nC_2 r2 x^").sections[0].measures().len(), 8);
}

#[test]
fn the_first_line_under_a_title_is_read_for_what_it_is() {
    let read = |text: &str| bars(&parse_chart(text).unwrap());
    assert_eq!(read("My Song\nbridge 2\nC D\n"), named(&[("Bridge", &["C", "D"])]));
    let parsed = parse_chart("My Song\nWords by Bob\n120bpm 4/4 #C\nVS 1\nC\n").unwrap();
    assert_eq!(parsed.tempo.map(|tempo| tempo.bpm), Some(120.0));
    let parsed = parse_chart("Song\n120bpm 4/4 #C\nm{ C:44 D:44 E:42 }\n").unwrap();
    assert_eq!(
        parsed
            .sections
            .iter()
            .flat_map(|s| s.measures())
            .filter(|bar| !bar.melodies.is_empty())
            .count(),
        1
    );
}

#[test]
fn a_header_s_tempo_is_read_however_it_s_written() {
    for (written, bpm) in [
        ("4.=72", 108.0),
        ("8th=168", 84.0),
        ("120BPM", 120.0),
        ("96.5", 96.5),
        ("4.=72bpm", 108.0),
    ] {
        let chart = parse_chart(&format!("Song - Nobody\n{written} 6/8 #C\n\nVS 1\nC\n")).unwrap();
        assert_eq!(chart.tempo.map(|tempo| tempo.bpm), Some(bpm), "{written}");
    }
}

#[test]
fn a_section_on_one_line_ends_the_section_above_it() {
    assert_eq!(
        bars(&chart("CH\nC | D\nVS: F | G")),
        named(&[("Chorus", &["C", "D"]), ("Verse", &["F", "G"])])
    );
}

#[test]
fn a_new_meter_in_a_line_shares_its_own_bars() {
    let chart = chart("VS\nT6/8 C F | G D");
    assert_eq!(bars(&chart), named(&[("Verse", &["C F", "G D"])]));
}

#[test]
fn dynamics_in_a_bar_of_layers_are_kept() {
    let chart = chart("VS 1\n<< dyn mf C ; m{ C4 D4 E4 F4 } >>");
    assert_eq!(chart.sections[0].measures()[0].classical_dynamics.len(), 1);
}

#[test]
fn a_change_of_tempo_off_the_beat_stays_there() {
    let chart = chart("VS 1\nC_4. ->60bpm G_8 F_2");
    let at = chart.tempo_changes[0].position.total_duration;
    assert_eq!((at.beat, at.subdivision), (1, 500));
}

#[test]
fn every_ending_is_played() {
    assert_eq!(played("VS\n|: C | [1] G :| [2] F"), "C G C F");
    assert_eq!(played("VS\n|: C | [1] G :| [2] F :| [3] D | A"), "C G C F C D A");
    assert_eq!(played("VS\n|: C | [1,2] G :| [3] F"), "C G C G C F");
    assert_eq!(played("VS\n|: C | [1] G :| [2] F :|x3 [3] D"), "C G C F C D");
    assert_eq!(played("VS\n|: C | G :|x3 F |: D :| A"), "C G C G C G F D D A");
    assert_eq!(played("VS\n|: C | [1] G :| [2] F |: D | [1] A :| [2] E"), "C G C F D A D E");
}

#[test]
fn a_chord_sheet_s_bars_and_sections_read_back() {
    use crate::text::chart::exporter::chart_to_keyflow;
    let text = "Song - Nobody\n120bpm 3/4 #C\n\nVS 2\nC_2 G_4 | F\n\nTAG 1\nC\n\nPRE-VS 1\nF\n\nPOST-CH 1\nG\n";
    let first = parse_chart(text).unwrap();
    let mut split = first.clone();
    // As an importer leaves them: two chords in a bar, no lengths said.
    for section in &mut split.sections {
        for bar in section.measures_mut() {
            for chord in &mut bar.chords {
                chord.rhythm = chord_chart::ChordRhythm::Default;
            }
        }
    }
    for chart in [&first, &split] {
        let written = chart_to_keyflow(chart);
        assert_eq!(bars(&parse_chart(&written).unwrap()), bars(&first), "{written}");
    }
}

/// `N.C.` typed as a chord is one: its bar was dropped, and every bar after
/// it played one early.
#[test]
fn no_chord_is_a_rest_with_its_name_over_it() {
    use crate::text::chart::types::RhythmElement;
    for (typed, beat, rests) in [
        ("C | N.C. | G", 1, 1),
        ("C NC G", 1, 1),
        ("C | n.c. F | G", 1, 1),
        ("C | F // N.C. // | G", 3, 1),
        ("C | F_2 N.C._2 | G", 3, 1),
    ] {
        let chart = chart(&format!("VS 3\n{typed}"));
        let bar = &chart.sections[0].measures()[1];
        assert_eq!(chart.sections[0].measures().len(), 3, "{typed}");
        let read = bar.rhythm_elements.iter().filter(|e| matches!(e, RhythmElement::Rest(_))).count();
        assert_eq!(read, rests, "{typed}");
        let said: Vec<(&str, u8)> = bar.staff_text.iter().map(|text| (text.text.as_str(), text.beat)).collect();
        assert_eq!(said, [("N.C.", beat)], "{typed}");
        assert_eq!(chart.sections[0].measures()[2].chords[0].full_symbol, "G", "{typed}");
    }
}

#[test]
fn a_rest_of_any_length_is_read() {
    // Its beats are more than a byte counts.
    for line in ["r1*65535 \"x\"", "r1*300 N.C."] {
        let _ = parse_chart(&format!("Song - Nobody\n120bpm 4/4 #C\n\nVS\n{line}\n"));
    }
}

#[test]
fn a_heading_with_a_comment_is_still_where_it_is_written() {
    let chart = chart("VS 2 ; slow\nC\nF\n\nCH 1\nG");
    let starts: Vec<_> = chart
        .sections
        .iter()
        .map(|section| section.source_span.map(|span| span.line))
        .collect();
    assert_eq!(starts, [Some(4), Some(8)]);
}

#[test]
fn a_colon_or_a_comma_in_a_headings_note_is_the_notes_own() {
    for heading in ["VS 2 (soft: keys, pads)", "VS 2 \"in: keys, pads\"", "[Solo: sax, keys] 2"] {
        let chart = chart(&format!("{heading}\nC\nF\n\n{heading}: G | D"));
        let bars: Vec<_> = chart.sections.iter().map(|section| section.measures().len()).collect();
        assert_eq!(bars, [2, 2], "{heading}");
        assert!(chart.sections.iter().all(|section| section.source_span.is_some()), "{heading}");
    }
}

#[test]
fn a_cue_is_kept_wherever_on_the_line_it_is() {
    let cues = |body: &str| -> Vec<Vec<String>> {
        let chart = chart(body);
        let bars = chart.sections[0].measures();
        bars.iter()
            .map(|bar| bar.text_cues.iter().map(|cue| cue.text.clone()).collect())
            .collect()
    };
    let none: [&str; 0] = [];
    assert_eq!(cues("VS 1\nC @drums:3 \"Fill it\""), [["Fill it"]]);
    assert_eq!(cues("VS 2\nC | F @drums \"Fill\""), [none.as_slice(), &["Fill"]]);
    assert_eq!(cues("VS 1\n@drums \"Fill\" @bass \"Out\" C"), [["Fill", "Out"]]);
    assert_eq!(cues("VS 1\n@drums \"Fill\" @bass \"Out\"\nC"), [["Fill", "Out"]]);
}

#[test]
fn a_mark_on_a_line_of_music_leaves_the_music() {
    let one = |body: &str| bars(&chart(body)).remove(0).1;
    for body in [
        "dyn mf C F G",
        "hairpin < 1..4 C F G",
        "<Build> C F G",
        "<Drum fill> C F G",
        "C <Drum fill> F G",
        "C F G dyn f",
        "C F G <Build>",
        "C F G hairpin < 1..4",
        "C dyn f | F | G",
        "C | <Build> F | G",
        "C F G\ndyn f",
        "@drums ^\"Fill\" C F \"Hold\" G",
        "@drums C F \"Hold\" G",
        "\\hairpin < 1..4 C F G",
        "C F G\n\"Last time\"",
    ] {
        assert_eq!(one(&format!("VS 3\n{body}")), ["C", "F", "G"], "{body}");
    }
    assert_eq!(one("VS 4\nC \"Fill\" % dyn f % F"), ["C", "C", "C", "F"]);
    assert_eq!(one("VS 3\n@keys 1 4 \"Hold\" 5"), ["1", "4", "5"]);
    assert_eq!(one("VS 3\n@keys I IV \"Hold\" V"), ["I", "IV", "V"]);
    let long = format!("VS 1\nC {}", "/ ".repeat(300));
    let _ = chart(&long);
}

#[test]
fn a_mark_is_on_the_bar_it_is_written_at() {
    let marks = |body: &str| -> Vec<usize> {
        let chart = chart(body);
        let of = |bar: &crate::text::chart::types::Measure| {
            bar.dynamics.len()
                + bar.classical_dynamics.len()
                + bar.hairpins.len()
                + bar.pace.len()
                + bar.staff_text.len()
                + bar.text_cues.len()
        };
        chart.sections[0].measures().iter().map(of).collect()
    };
    assert_eq!(marks("VS 3\nC \"Fill\" % F"), [0, 1, 0]);
    assert_eq!(marks("VS 3\nC dyn f % F"), [0, 1, 0]);
    assert_eq!(marks("VS 3\nC <Build> r1 F"), [0, 1, 0]);
    assert_eq!(marks("VS 2\nC // @drums \"Fill\" r2 F"), [1, 0]);
    assert_eq!(marks("VS 2\nC F dyn f"), [0, 1]);
    assert_eq!(marks("VS 2\nC F\ndyn f"), [0, 1]);
    assert_eq!(marks("VS 2\nC <Build> <Hit> F"), [0, 2]);
    assert_eq!(marks("VS 4\n@drums \"Out\" R1*3 C"), [1, 0, 0, 0]);
    assert_eq!(marks("VS 2\nC @lead gtr \"solo\" F"), [0, 1]);
    // Marks with a line to themselves, however many, are the next line's.
    assert_eq!(marks("VS 2\ndyn mf \"Softly\"\nC F"), [2, 0]);
    assert_eq!(marks("VS 2\ndyn p hairpin < 1..4\nC F"), [2, 0]);
    assert_eq!(marks("VS 2\n<Build> <Hit>\nC F"), [2, 0]);
    assert_eq!(marks("VS 2\n<2nd time only>\nC F"), [1, 0]);
    assert_eq!(marks("VS 2\n<Keys: soft pad>\nC F"), [1, 0]);
    // Before a barline, the bar after it's.
    assert_eq!(marks("VS 2\ndyn mf | C | F"), [1, 0]);
    assert_eq!(marks("VS 2\ndyn mf |: C | F :|"), [1, 0]);
    assert_eq!(marks("VS 2\n\\dyn f C G"), [1, 0]);
}

#[test]
fn a_default_length_leaves_the_repeats() {
    let chart = chart("VS\n\\duration 4\nC D E F | G A B C x2");
    assert_eq!(chart.sections[0].measures().len(), 4);
    let chart = self::chart("VS 2\n\\duration 4\n|: C D E F | G A B C :|");
    let bars = chart.sections[0].measures();
    assert_eq!(bars.len(), 2);
    assert_ne!(bars[0].start_repeat, chord_chart::chart::RepeatMark::None);
    assert_ne!(bars[1].end_repeat, chord_chart::chart::RepeatMark::None);
}

#[test]
fn bars_beside_a_block_are_all_read() {
    let one = |body: &str| bars(&chart(body)).remove(0).1;
    let block = "<< C ; m{ C:51 } >>";
    assert_eq!(one(&format!("VS\n{block} | F G | A")), ["C", "F G", "A"], "as between any barlines");
    assert_eq!(one(&format!("VS\nF | {block} | G // A //")), ["F", "C", "G A"]);
    assert_eq!(one("VS\nF | << C G ; m{ C:51 | D:51 } >> | A"), ["F", "C", "G", "A"]);
    assert_eq!(one(&format!("VS\n{block} x2")), ["C", "C"]);
    assert_eq!(one(&format!("VS\n{block} | F x3")), ["C", "F", "C", "F", "C", "F"]);
    let copies = chart("VS\nC | F x3");
    let back: Vec<_> = copies.sections[0].measures().iter().map(|bar| bar.plays_back).collect();
    assert_eq!(
        back,
        [None, None, Some(2), Some(2), Some(4), Some(4)],
        "how far back the written bar is"
    );
    // A default length reads a line a cell at a time: marks take no cell's bars.
    assert_eq!(
        one("VS\n\\duration 4\n<< dyn mf | C D E F | G A B C ; m{ C:51 | D:51 } >>").len(),
        2
    );
    assert_eq!(one("VS\n\\duration 4\nC D E F | \"Break\" dyn f | G A B C").len(), 3);
    assert_eq!(one(&format!("VS\n{block} | \"Break\" dyn f | F")), ["C", "", "F"]);
    assert_eq!(one(&format!("VS\n{block} | @drums \"Fill\"")), ["C"], "a cue is no bar");
    assert_eq!(one("VS 4\n<< T3/4 C ; m{ C:51 } >> x^").len(), 4);
    assert_eq!(
        chart("VS\ndyn mf (keep it down for now)\nC").sections[0].measures()[0]
            .classical_dynamics
            .len(),
        1
    );
    let sax = chart("VS\n@sax 2 \"Solo\" C F");
    assert_eq!(
        (bars(&sax).remove(0).1.len(), sax.sections[0].measures()[0].text_cues.len()),
        (2, 1)
    );
    // Bars that aren't the line's cells have no text to edit them in.
    let uneven = chart(&format!("VS\ndyn p | F G | {block}"));
    assert_eq!(uneven.sections[0].measures().len(), 2);
    assert!(uneven.sections[0].measures().iter().all(|bar| bar.source_span.is_none()));
    // The block's marks lane is its own.
    let marked = chart("VS\ndyn p | << C ; dyn f >> | F\nG");
    let dynamics: Vec<usize> = marked.sections[0]
        .measures()
        .iter()
        .map(|bar| bar.classical_dynamics.len())
        .collect();
    assert_eq!(dynamics, [2, 0, 0]);
}

/// Each of these once took the program down: with a letter of more than a
/// byte, a line of barlines alone, or repeats past counting.
#[test]
fn hostile_charts_are_read_or_refused() {
    for body in [
        "VS\n\\duration 4\n|",
        "VS\n\\duration 4\n||\nC D E F",
        "VS\n\\duration 4\n| | x2",
        "VS = Noël\nC | F",
        "Noël 4\nC | F",
        "Señor 2\nC | F",
    ] {
        let _ = parse_chart(body);
    }
    let closed = chart("VS\n|: C | F :|99999999");
    assert_eq!(closed.sections[0].measures()[1].repeat_count, 256);
    let many = format!("VS\n{}", "C x256\n".repeat(2000));
    let why = parse_chart(&many).err().expect("half a million bars");
    assert!(why.contains("10000 bars"), "{why}");
    assert!(parse_chart("\\alias a << <a> >>\nVS\n<a>").is_err());
    for sheet in ["é", "C^é", "[é", "title: é\n| C | G |"] {
        let _ = crate::chordsheet::parse(sheet);
    }
}

#[test]
fn words_and_marks_keep_their_bar() {
    let marks = |body: &str| -> Vec<usize> {
        let chart = chart(body);
        chart.sections[0]
            .measures()
            .iter()
            .map(|bar| bar.classical_dynamics.len() + bar.staff_text.len())
            .collect()
    };
    // A section of words alone.
    assert_eq!(marks("BR 2\n\"Drums only\""), [1, 0]);
    assert_eq!(marks("BR 2\ndyn p\n\"Drums only\"\n\nCH 1\nC"), [2, 0]);
    // After a bar that slashes filled, a mark is the next chord's.
    assert_eq!(marks("VS 2\nC / / / / dyn f G"), [0, 1]);
    assert_eq!(marks("VS 1\nC / / / / dyn f"), [1]);
    assert_eq!(marks("VS 2\nC / / dyn f / / G"), [1, 0]);
    assert_eq!(marks("VS 2\nC / / / / dyn f m{ E_4 F_4 G_4 A_4 } G"), [1, 0], "the tune's bar");
    assert_eq!(marks("VS 2\nC / / / / dyn f >G"), [0, 1]);
    // No section's words are the next one's.
    let after = chart("VS 1\nC\n[rhythm]\n\"Shaker only\"\n\nCH 1\nF");
    let chorus = after.sections.last().unwrap().measures();
    assert!(chorus.iter().all(|bar| bar.staff_text.is_empty()));
}

#[test]
fn a_title_that_reads_as_music_comes_back_a_title() {
    for title in ["Bridge", "Intro", "C", "American Idiot", "Joy (Live)"] {
        for artist in [None, Some("Nobody")] {
            let mut written = chart("VS 1\nC");
            written.metadata.title = Some(title.to_owned());
            written.metadata.artist = artist.map(str::to_owned);
            let text = crate::text::chart::exporter::chart_to_keyflow(&written);
            let read = parse_chart(&text).unwrap_or_else(|why| panic!("{why}\n{text}"));
            assert_eq!(read.metadata.title.as_deref(), Some(title), "{text}");
            assert_eq!(read.metadata.artist.as_deref(), artist, "{text}");
            assert_eq!(read.sections.len(), 1, "{text}");
        }
    }
}
