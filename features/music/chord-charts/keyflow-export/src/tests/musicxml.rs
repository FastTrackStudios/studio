//! What is in the MusicXML.

use roxmltree::{Document, Node};

use super::{chart, charts::CASES, xml};
use crate::{Format, export};

fn opened(text: &str) -> Document<'_> {
    let allowed = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    Document::parse_with_options(text, allowed).expect("the export is well-formed")
}

fn child<'a>(node: Node<'a, 'a>, name: &str) -> Option<Node<'a, 'a>> {
    node.children().find(|node| node.has_tag_name(name))
}

fn number(node: Node, name: &str) -> i64 {
    child(node, name)
        .and_then(|node| node.text())
        .and_then(|text| text.parse().ok())
        .unwrap_or(0)
}

/// How many of `text`'s export are `<name>`.
fn count(text: &str, name: &str) -> usize {
    let out = xml(text);
    opened(&out).descendants().filter(|node| node.has_tag_name(name)).count()
}

/// Every text in a `<name>`, in order.
fn texts(text: &str, name: &str) -> Vec<String> {
    let out = xml(text);
    opened(&out)
        .descendants()
        .filter(|node| node.has_tag_name(name))
        .map(|node| node.text().unwrap_or_default().to_owned())
        .collect()
}

/// What a value is, in the score's divisions.
fn drawn(note: Node, divisions: i64) -> Option<i64> {
    let whole = divisions * 4;
    let mut length = match child(note, "type")?.text()? {
        "whole" => whole,
        "half" => whole / 2,
        "quarter" => whole / 4,
        "eighth" => whole / 8,
        "16th" => whole / 16,
        "32nd" => whole / 32,
        "64th" => whole / 64,
        other => panic!("a value of {other}"),
    };
    let dots = note.children().filter(|node| node.has_tag_name("dot")).count();
    length = length * 2 - (length >> dots);
    if let Some(tuplet) = child(note, "time-modification") {
        length = length * number(tuplet, "normal-notes") / number(tuplet, "actual-notes");
    }
    Some(length)
}

#[test]
fn every_bar_is_full_in_every_voice_and_every_value_as_long_as_it_is_drawn() {
    for case in CASES {
        let out = xml(case.text);
        let score = opened(&out);
        let divisions = score
            .descendants()
            .find(|node| node.has_tag_name("divisions"))
            .and_then(|node| node.text()?.parse().ok())
            .expect("divisions");
        let mut meter = (4, 4);
        for bar in score.descendants().filter(|node| node.has_tag_name("measure")) {
            let which = format!("{}, bar {}", case.name, bar.attribute("number").unwrap_or("?"));
            if let Some(time) = bar.descendants().find(|node| node.has_tag_name("time")) {
                meter = (number(time, "beats"), number(time, "beat-type"));
            }
            let full = divisions * 4 * meter.0 / meter.1;
            let mut at = 0;
            for node in bar.children() {
                match node.tag_name().name() {
                    "note" if child(node, "chord").is_none() => {
                        let length = number(node, "duration");
                        assert!(length > 0, "{which}: a note with no length");
                        if let Some(drawn) = drawn(node, divisions) {
                            assert_eq!(drawn, length, "{which}: drawn as long as it is");
                        }
                        at += length;
                    }
                    "backup" => {
                        assert_eq!(at, full, "{which}: a voice ends with the bar");
                        at -= number(node, "duration");
                    }
                    "forward" => at += number(node, "duration"),
                    _ => {}
                }
                assert!((0..=full).contains(&at), "{which}: inside the bar");
            }
            assert_eq!(at, full, "{which}: full");
        }
    }
}

#[test]
fn ties_slurs_tuplets_and_hairpins_all_close() {
    for case in CASES {
        let out = xml(case.text);
        let score = opened(&out);
        for (name, starts, stops) in [
            ("tie", &["start"][..], "stop"),
            ("slur", &["start"], "stop"),
            ("tuplet", &["start"], "stop"),
            ("wedge", &["crescendo", "diminuendo"], "stop"),
        ] {
            let of = |kinds: &[&str]| {
                let is = |node: &Node| {
                    node.has_tag_name(name)
                        && node.attribute("type").is_some_and(|kind| kinds.contains(&kind))
                        && node.parent().is_none_or(|note| child(note, "chord").is_none())
                };
                score.descendants().filter(is).count()
            };
            assert_eq!(of(starts), of(&[stops]), "{}: {name}", case.name);
        }
    }
}

/// Slurs open together have a number each, so a reader pairs the right ends.
#[test]
fn a_slur_inside_another_has_its_own_number() {
    let out = xml(&format!(
        "{HEAD}VS\n<< Eb ; m{{ (Eb:44 (F:44 G:44) }} >>\n<< Ab ; m{{ Ab:44 G:44) (F:44) }} >>\n"
    ));
    let score = opened(&out);
    let slurs: Vec<_> = score
        .descendants()
        .filter(|node| node.has_tag_name("slur"))
        .filter_map(|slur| Some((slur.attribute("type")?, slur.attribute("number")?)))
        .collect();
    assert_eq!(slurs[..4], [("start", "1"), ("start", "2"), ("stop", "2"), ("stop", "1")]);
}

const HEAD: &str = "Made Up (The Small Print) - Nobody Real\nTranscribed By A Bot\n#Eb 96bpm 3/4 bass\n\n";

#[test]
fn the_heading_is_the_score_s_title_credits_key_meter_tempo_and_clef() {
    let text = format!("{HEAD}VS\nEb Ab\n");
    assert_eq!(texts(&text, "work-title"), ["Made Up"]);
    let credits = texts(&text, "credit-words");
    for said in ["Made Up", "The Small Print", "Nobody Real"] {
        assert!(credits.iter().any(|credit| credit.contains(said)), "{said}: {credits:?}");
    }
    assert!(credits.iter().any(|credit| credit.contains("A Bot")), "{credits:?}");
    assert_eq!(
        (texts(&text, "fifths"), texts(&text, "beats"), texts(&text, "beat-type")),
        (vec!["-3".into()], vec!["3".into()], vec!["4".into()])
    );
    assert_eq!(
        (texts(&text, "per-minute"), texts(&text, "beat-unit")),
        (vec!["96".into()], vec!["quarter".into()])
    );
    assert_eq!(texts(&text, "sign"), ["F"]);
    assert_eq!(texts(&text, "rehearsal"), ["Verse"]);
}

#[test]
fn short_notes_are_beamed_by_the_beat_and_plain_beats_never() {
    let beams = |meter: &str, bar: &str| texts(&format!("Beams - Nobody\n#G 100bpm {meter}\n\nVS\n{bar}\n"), "beam").join(" ");
    assert_eq!(beams("4/4", "G_8 C_8 D_8 r8 G_4 C_8 D_8"), "begin end begin end");
    assert_eq!(
        beams("4/4", "G_16 C_16 D_8 G_4 C_8. D_16 G_4"),
        "begin begin continue end end begin end backward hook"
    );
    assert_eq!(beams("6/8", "G_8 C_8 D_8 G_8 C_8 D_8"), "begin continue end begin continue end");
    assert_eq!(
        beams("7/8", "G_8 C_8 D_8 G_8 C_8 D_8 G_8"),
        "begin end begin end begin continue end"
    );
    assert_eq!(
        beams("4/4", "<< G ; m{ G:48[ A:48 B:48] G:48[] A:48 B:48 G:44 } >>"),
        "begin continue end begin end",
        "beams written by hand"
    );
    assert_eq!(beams("5/8", "G_8 C_8 D_8 G_8 C_8"), "begin continue end begin end");
    assert_eq!(beams("3/8", "G_8 C_8 D_8"), "begin continue end");
    assert_eq!(beams("7/8", "G"), "", "slashes for beats have no stems to beam");
}

#[test]
fn six_eight_counts_dotted_quarters() {
    let text = "Rocking - Nobody\n#D 4.=60bpm 6/8\n\nVS\nD G\n";
    assert_eq!(texts(text, "beat-unit"), ["quarter"]);
    assert_eq!(count(text, "beat-unit-dot"), 1);
    // Heard: quarters a minute.
    assert!(xml(text).contains("tempo=\"90\""));
}

/// `symbol` as (kind, degrees, bass).
fn harmony(symbol: &str) -> (String, Vec<String>, Option<String>) {
    let out = xml(&format!("Symbols - Nobody\n#C 100bpm 4/4\n\nVS\n{symbol}\n"));
    let score = opened(&out);
    let node = score
        .descendants()
        .find(|node| node.has_tag_name("harmony"))
        .expect("a chord symbol");
    let text = |node: Node, name: &str| {
        node.descendants()
            .find(|node| node.has_tag_name(name))
            .and_then(|node| node.text())
            .unwrap_or_default()
            .to_owned()
    };
    let degrees = node
        .children()
        .filter(|node| node.has_tag_name("degree"))
        .map(|node| {
            format!(
                "{} {} {}",
                text(node, "degree-type"),
                text(node, "degree-value"),
                text(node, "degree-alter")
            )
        })
        .collect();
    (
        text(node, "kind"),
        degrees,
        child(node, "bass").map(|bass| text(bass, "bass-step") + &text(bass, "bass-alter")),
    )
}

#[test]
fn chord_symbols_are_kinds_and_degrees() {
    for (symbol, kind, degrees) in [
        ("C", "major", &[][..]),
        ("Cm", "minor", &[]),
        ("Cmaj7", "major-seventh", &[]),
        ("C7", "dominant", &[]),
        ("Cm7b5", "half-diminished", &[]),
        ("Cdim7", "diminished-seventh", &[]),
        ("CmMaj7", "major-minor", &[]),
        ("Csus4", "suspended-fourth", &[]),
        ("C7sus4", "suspended-fourth", &["add 7 0"]),
        ("C13", "dominant-13th", &[]),
        ("Cadd9", "major", &["add 9 0"]),
        ("C7b9", "dominant", &["add 9 -1"]),
        ("C7(b9,#9)", "dominant", &["add 9 -1", "add 9 1"]),
        ("Cmaj7#11", "major-seventh", &["add 11 1"]),
        ("C7b5", "dominant", &["alter 5 -1"]),
        ("C5", "power", &[]),
        ("Caug", "augmented", &[]),
        ("Cdim", "diminished", &[]),
        ("Caugmaj7", "major-seventh", &["alter 5 1"]),
        ("Cdimmaj7", "major-minor", &["alter 5 -1"]),
    ] {
        let (is, has, bass) = harmony(symbol);
        assert_eq!(
            (is.as_str(), has.iter().map(String::as_str).collect::<Vec<_>>().as_slice(), bass),
            (kind, degrees, None),
            "{symbol}"
        );
    }
    assert_eq!(harmony("Gb/Bb"), ("major".into(), vec![], Some("B-1".into())));
}

#[test]
fn a_push_is_written_as_the_rhythm_it_makes_and_said() {
    let text = "Pushes - Nobody\n#G 100bpm 4/4\n\nVS\nG // 'C //\n";
    let out = export(&chart(text), Format::MusicXml);
    assert_eq!(
        out.notes,
        ["Pushes and pulls (1 in the chart): written out as the rhythm they make"]
    );
    assert!(out.losses.is_empty(), "{:?}", out.losses);
    // A beat, the next one's first half, the push tied into beat three, beat four.
    assert_eq!(texts(text, "type"), ["quarter", "eighth", "eighth", "quarter", "quarter"]);
    assert_eq!(count(text, "tied"), 2);
}

#[test]
fn repeats_endings_jumps_long_rests_and_breaks_are_signs() {
    let of = |name: &str| CASES.iter().find(|case| case.name == name).expect("the chart").text;
    let out = xml(of("repeats"));
    assert_eq!(
        (
            out.matches("direction=\"forward\"").count(),
            out.matches("direction=\"backward\"").count()
        ),
        (4, 4)
    );
    assert!(
        out.contains("times=\"4\"") && out.contains("<ending number=\"1,2\" type=\"start\""),
        "{out}"
    );
    let out = xml(of("jumps"));
    for sign in ["<segno", "<coda", ">D.S. al Coda<", ">To Coda<", "dalsegno=", "tocoda="] {
        assert!(out.contains(sign), "{sign}");
    }
    let out = xml(of("fine"));
    assert!(out.contains("fine=\"yes\"") && out.contains("dacapo=\"yes\""), "{out}");
    assert_eq!(texts(of("rests"), "multiple-rest"), ["4", "2"]);
    let out = xml(of("breaks"));
    assert!(out.contains("new-system=\"yes\"") && out.contains("new-page=\"yes\""), "{out}");
    // The last runs to the end: it needs no stop.
    assert_eq!(count(of("simile"), "measure-repeat"), 3);
}

#[test]
fn words_are_on_the_notes_they_are_sung_on() {
    let of = |name: &str| CASES.iter().find(|case| case.name == name).expect("the chart").text;
    let out = xml(of("words"));
    let score = opened(&out);
    let sung: Vec<(String, String, String)> = score
        .descendants()
        .filter(|node| node.has_tag_name("lyric"))
        .map(|lyric| {
            let text = |name: &str| child(lyric, name).and_then(|node| node.text()).unwrap_or_default().to_owned();
            (
                lyric.attribute("number").unwrap_or_default().to_owned(),
                text("syllabic"),
                text("text"),
            )
        })
        .collect();
    let has = |verse: &str, syllabic: &str, text: &str| {
        assert!(
            sung.contains(&(verse.into(), syllabic.into(), text.into())),
            "{verse} {syllabic} {text}: {sung:?}"
        )
    };
    has("1", "begin", "Pa");
    has("1", "end", "per");
    has("1", "single", "boats");
    has("2", "single", "string");
    assert_eq!(count(of("words"), "extend"), 1);
}

#[test]
fn a_hyphen_inside_a_syllable_is_a_plain_one() {
    let out = xml("Sung - Nobody\n#C 100bpm 4/4\n\nVS\n<< C ; m{ E:41 } >>\n[lyrics lrc]\n@1 twenty\u{2011}one\n");
    assert!(out.contains("<text>twenty-one</text>"), "{out}");
}

#[test]
fn what_the_score_can_t_hold_is_said() {
    let said = |text: &str| export(&chart(text), Format::MusicXml).losses;
    assert_eq!(
        said("Free - Nobody\n#C 100bpm 4/4\n\nVS\nC\n[lyrics]\nla la\n"),
        ["Lines of lyrics that name no beat (`[lyrics]` without `@` places) (1 in the chart): left out"]
    );
    for case in CASES {
        assert!(said(case.text).is_empty(), "{}: {:?}", case.name, said(case.text));
    }
}

#[test]
fn words_with_marks_of_their_own_are_escaped() {
    let text = "Salt & <Pepper> - Nobody\n#C 100bpm 4/4\n\nVS\n\"Rock & roll <loud>\" C\n";
    assert!(texts(text, "words").contains(&"Rock & roll <loud>".to_owned()));
    assert_eq!(texts(text, "work-title"), ["Salt & <Pepper>"]);
}

#[test]
fn an_empty_chart_is_still_a_score() {
    for text in ["Nothing - Nobody\n#C 100bpm 4/4\n", "Nothing - Nobody\n\nVS\n"] {
        let Ok(empty) = keyflow_lang::text::chart::parse_chart(text) else {
            continue;
        };
        for format in [Format::MusicXml, Format::Midi] {
            assert!(!export(&empty, format).bytes.is_empty());
        }
        assert_eq!(count(text, "divisions"), 1, "a rest's length is counted in them");
        assert!(count(text, "measure") >= 1, "a part needs a bar");
    }
}

#[test]
fn a_pickup_is_bar_nought_in_the_songs_meter_and_reads_back() {
    let text = "Song - Nobody\n#C 100bpm 3/4\n\nVS\n<< !T1/4 pickup C ; m{ G:44 } >>\n<< C ; m{ C:52. } >>\nF\n";
    let out = xml(text);
    let score = opened(&out);
    let bars: Vec<_> = score
        .descendants()
        .filter(|node| node.has_tag_name("measure"))
        .map(|bar| (bar.attribute("number").unwrap_or_default(), bar.attribute("implicit")))
        .collect();
    assert_eq!(bars, [("0", Some("yes")), ("1", None), ("2", None)]);
    assert_eq!(texts(text, "beats"), ["3"], "one meter, the song's");
    let back = keyflow_import::import("song.musicxml", out.as_bytes()).expect("read back").text;
    assert!(back.contains("!T1/4 pickup"), "{back}");
    let read = keyflow_lang::text::chart::parse_chart(&back).expect("it reads");
    let meters: Vec<_> = read
        .sections
        .iter()
        .flat_map(|section| section.measures())
        .map(|bar| (bar.time_signature, bar.pickup))
        .collect();
    assert_eq!(meters, [((1, 4), Some((3, 4))), ((3, 4), None), ((3, 4), None)], "{back}");
}

#[test]
fn a_rit_is_its_word_and_dashes_to_where_it_ends() {
    let text = format!("{HEAD}VS\nEb\nrit 1..+1 ->72bpm\nAb\nBb\na tempo\nEb\n");
    let words = texts(&text, "words");
    assert!(
        words.iter().any(|word| word == "rit.") && words.iter().any(|word| word == "a tempo"),
        "{words:?}"
    );
    let out = xml(&text);
    let score = opened(&out);
    let dashes: Vec<&str> = score
        .descendants()
        .filter(|node| node.has_tag_name("dashes"))
        .filter_map(|node| node.attribute("type"))
        .collect();
    assert_eq!(dashes, ["start", "stop"]);
    let tempos: Vec<&str> = score
        .descendants()
        .filter(|node| node.has_tag_name("sound"))
        .filter_map(|node| node.attribute("tempo"))
        .collect();
    assert_eq!(tempos, ["96", "72", "96"], "what it gets to, and back");
}

/// Each note's step, and the ties it stops and starts.
#[test]
fn a_tie_between_chords_is_on_the_notes_they_share() {
    let out = xml("T - N\n#C 120bpm 4/4\n\nVS\n<< C ; m{ <C:4 E:4>2~ <C:4 G:4>2 } >>\n");
    let document = opened(&out);
    let notes: Vec<(String, Vec<&str>)> = document
        .descendants()
        .filter(|node| node.has_tag_name("note"))
        .filter_map(|note| {
            let step = child(child(note, "pitch")?, "step")?.text()?.to_owned();
            Some((
                step,
                note.children()
                    .filter(|node| node.has_tag_name("tie"))
                    .filter_map(|tie| tie.attribute("type"))
                    .collect(),
            ))
        })
        .collect();
    assert_eq!(
        notes[..4],
        [
            ("C".into(), vec!["start"]),
            ("E".into(), vec![]),
            ("C".into(), vec!["stop"]),
            ("G".into(), vec![])
        ]
    );
}

#[test]
fn a_tuplet_is_written_in_the_ratio_the_chart_gives() {
    let text = "T - N\n#C 120bpm 6/8\n\nVS\n<< C ; m{ C:48t5:3 D:48t5:3 E:48t5:3 F:48t5:3 G:48t5:3 A:44. } >>\n";
    assert_eq!(texts(text, "actual-notes"), ["5"; 5]);
    assert_eq!(texts(text, "normal-notes"), ["3"; 5]);
    let out = xml(text);
    let ties = opened(&out).descendants().filter(|node| node.has_tag_name("tie")).count();
    assert_eq!(ties, 0, "no note is cut in two");
}

/// The pitches of `text`'s melody notes, as `F#4`.
fn pitches(text: &str) -> Vec<String> {
    let out = xml(text);
    let score = opened(&out);
    let pitched = score.descendants().filter(|node| node.has_tag_name("pitch"));
    pitched
        .filter(|pitch| {
            let note = pitch.parent().expect("a pitch is a note's");
            !note.children().any(|node| node.has_tag_name("notehead"))
        })
        .map(|pitch| {
            let sign = match child(pitch, "alter").and_then(|alter| alter.text()) {
                Some("1") => "#",
                Some("-1") => "b",
                _ => "",
            };
            let text = |name| child(pitch, name).and_then(|node| node.text()).unwrap_or_default();
            format!("{}{sign}{}", text("step"), text("octave"))
        })
        .collect()
}

#[test]
fn a_melody_in_scale_degrees_is_in_its_key_with_its_accidentals() {
    let text = "Degrees - Nobody\n#D 100bpm 4/4\n\nVS\n<< D ; m{ 1_4 3_4 7b_4 4#_4 } >>\n";
    assert_eq!(pitches(text), ["D4", "F#4", "C5", "G#4"]);
    let changed = "Degrees - Nobody\n#C 100bpm 4/4\n\nVS\n<< C ; m{ 1_1 } >>\n\nCH\n#G\n<< G ; m{ 7_1 } >>\n";
    assert_eq!(pitches(changed), ["C4", "F#3"]);
}

#[test]
fn a_natural_is_its_letter() {
    let text = "Naturals - Nobody\n#G 100bpm 4/4\n\nVS\n<< G ; m{ Fn:44 F#:44 G:44 A:44 } >>\n";
    assert_eq!(pitches(text), ["F4", "F#4", "G4", "A4"]);
}

#[test]
fn a_repeat_after_an_ending_opens_where_it_is_played_from() {
    let out = xml("Repeats - Nobody\n#C 100bpm 4/4\n\nVS\n|: C | [1] G :| [2] D :| E | F :|\n");
    let score = opened(&out);
    let opening: Vec<_> = score
        .descendants()
        .filter(|node| node.has_tag_name("measure"))
        .enumerate()
        .filter(|(_, bar)| {
            bar.descendants()
                .any(|node| node.has_tag_name("repeat") && node.attribute("direction") == Some("forward"))
        })
        .map(|(at, _)| at)
        .collect();
    assert_eq!(opening, [0, 3]);
}

#[test]
fn cue_notes_are_cues_beside_the_players_own_slashes() {
    let out = xml("Cues - Nobody\n#C 100bpm 4/4\n\nVS\n<< C ; m{ cue C:52 G:42 } >>\n");
    let score = opened(&out);
    let notes: Vec<_> = score.descendants().filter(|node| node.has_tag_name("note")).collect();
    let cues = notes.iter().filter(|note| child(**note, "cue").is_some()).count();
    assert_eq!(cues, 2, "{out}");
    assert!(
        notes.iter().any(|note| child(*note, "notehead").is_some()),
        "the chord's beats are there too"
    );
}

#[test]
fn the_marks_that_change_a_note_are_written() {
    let out = xml("Marks - Nobody\n#C 100bpm 4/4\n\nVS 2\n\
         << C ; m{ C:54-grace:B4 D:54-trem2 E:54-x F:54-ghost } >>\n\
         << C ; m{ C:54-flam D:54-drag E:54-lv F:54-down } >>\n");
    let score = opened(&out);
    let notes: Vec<_> = score.descendants().filter(|node| node.has_tag_name("note")).collect();
    let graces: Vec<_> = notes
        .iter()
        .filter(|note| child(**note, "grace").is_some())
        .map(|note| {
            let pitch = child(*note, "pitch").unwrap();
            let read = |name: &str| child(pitch, name).unwrap().text().unwrap().to_owned();
            read("step") + &read("octave")
        })
        .collect();
    assert_eq!(graces, ["B4", "C5", "D5", "D5"], "{out}");
    assert!(
        notes
            .iter()
            .all(|note| child(*note, "grace").is_none() || child(*note, "duration").is_none())
    );
    assert!(out.contains("<tremolo type=\"single\">2</tremolo>"));
    let heads: Vec<_> = notes.iter().filter_map(|note| child(*note, "notehead")).collect();
    assert_eq!(heads[0].text(), Some("x"));
    assert_eq!(heads[1].attribute("parentheses"), Some("yes"));
    assert!(out.contains("let-ring") && out.contains("<stem>down</stem>"));
}

#[test]
fn a_chord_pushed_into_a_simile_bar_is_named() {
    let out = xml("Pushed - Nobody\n#C 100bpm 4/4\n\nVS\nC | % | 'F\n");
    let score = opened(&out);
    let shown: Vec<_> = score
        .descendants()
        .filter(|node| node.has_tag_name("harmony") && node.attribute("print-object") != Some("no"))
        .filter_map(|node| node.descendants().find(|node| node.has_tag_name("root-step"))?.text())
        .collect();
    assert_eq!(shown, ["C", "F"], "{out}");
}

#[test]
fn a_number_before_a_key_change_in_its_bar_is_in_the_key_before() {
    for (bar, meter) in [("1 // #G 1 //", "4/4"), ("1 // #G '1 //", "4/4"), ("1 /// #G 1 ///", "6/8")] {
        let text = format!("Song - Nobody\n#C 100bpm {meter}\n\nVS\n{bar}\n");
        assert_eq!(texts(&text, "root-step"), ["C", "G"], "{bar}");
    }
}

#[test]
fn a_tune_in_numbers_changes_key_where_its_chords_do() {
    let text = "Song - Nobody\n#C 100bpm 4/4\n\nVS\n<< 1 // #G 1 // ; m{ 1:4_2 1:4_2 } >>\n";
    assert_eq!(texts(text, "root-step"), ["C", "G"]);
    assert_eq!(texts(text, "step"), ["C", "G"]);
}
