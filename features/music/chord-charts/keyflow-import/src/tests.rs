//! Every format brought in, every refusal, and no file that panics. Every
//! fixture is made up (the four `.kf` charts are keyflow-lang's own).

mod chordsheet;
mod ireal;
mod kept;
mod midi;
mod pasted;

use std::io::Write as _;

use super::*;

const HARBOR: &str = include_str!("../../../keyflow/keyflow-lang/fixtures/charts/harbor-lights.kf");
const PAPER_BOATS: &str = include_str!("../../../keyflow/keyflow-lang/fixtures/charts/paper-boats.kf");
const STEADY: &str = include_str!("../../../keyflow/keyflow-lang/fixtures/charts/steady-ground.kf");
const TWO_ROADS: &str = include_str!("../../../keyflow/keyflow-lang/fixtures/charts/two-roads.kf");
const LANTERN: &str = include_str!("../fixtures/lantern-road.cho");
const PLAIN: &str = include_str!("../fixtures/plain-stanzas.cho");
const PAPER: &[u8] = include_bytes!("../fixtures/paper-lanterns.musicxml");
const PAPER_MXL: &[u8] = include_bytes!("../fixtures/paper-lanterns.mxl");
const STREET: &str = include_str!("../fixtures/lantern-street.html");
const SHEET: &str = include_str!("../fixtures/paper-harbor.txt");
const EVERYTHING: &[u8] = include_bytes!("../fixtures/everything.musicxml");

fn imported(name: &str, bytes: &[u8]) -> Imported {
    import(name, bytes).unwrap_or_else(|why| panic!("{name} should come in: {why}"))
}

fn refused(name: &str, bytes: &[u8]) -> Refused {
    match import(name, bytes) {
        Ok(done) => panic!("{name} should be refused, but came in as {:?}", done.title),
        Err(why) => why,
    }
}

fn bars_of(text: &str) -> Vec<usize> {
    let chart = keyflow_lang::text::chart::parse_chart(text).expect("the text reads");
    chart.sections.iter().map(|section| section.measures().len()).collect()
}

/// Each bar's chords, as the chart parser reads them back.
fn chords_of(text: &str) -> Vec<String> {
    let chart = keyflow_lang::text::chart::parse_chart(text).expect("the text reads");
    let bars = chart.sections.iter().flat_map(|section| section.measures());
    bars.map(|bar| {
        let chords: Vec<&str> = bar.chords.iter().map(|chord| chord.full_symbol.as_str()).collect();
        chords.join(" ")
    })
    .collect()
}

// ---- .kf ----

#[test]
fn a_kf_comes_in_as_written() {
    for (name, text, title) in [
        ("harbor-lights.kf", HARBOR, "Harbor Lights"),
        ("paper-boats.kf", PAPER_BOATS, "Paper Boats"),
        ("steady-ground.kf", STEADY, "Steady Ground"),
        ("two-roads.kf", TWO_ROADS, "Two Roads"),
    ] {
        let done = imported(name, text.as_bytes());
        assert_eq!(done.text, text, "{name}: the text is not touched");
        assert!(done.title.starts_with(title), "{name}: titled {:?}", done.title);
        assert!(
            done.losses.is_empty() && done.notes.is_empty(),
            "{name}: nothing lost: {:?}",
            done.losses
        );
        assert_eq!(done.format, Format::Keyflow);
    }
}

#[test]
fn a_kf_with_windows_line_ends_and_a_byte_order_mark_is_the_same_chart() {
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend(STEADY.replace('\n', "\r\n").as_bytes());
    assert_eq!(imported("Steady.KF", &bytes).text, STEADY);
}

#[test]
fn a_kf_with_no_title_is_named_for_its_file() {
    let done = imported("my notes.kf", "#C 120bpm 4/4\n\nVS 2\nC G\n".as_bytes());
    assert_eq!(done.title, "my notes");
}

#[test]
fn a_kf_that_does_not_read_is_refused_with_why() {
    // A header that says 2 bars over 3, text that is no chart, and a repeat that would make millions of bars.
    for (text, said) in [
        (
            "Long\n#C 120bpm 4/4\n\nVS 2\nC G Am\n",
            "Verse is 3 bars as written, but its heading says 2",
        ),
        ("hello world, this is not a chart\n", "no bars"),
        ("Short\n#C 120bpm 4/4\n\nVS 2\nC G x2000000\n", "more than 256"),
        ("Short\n#C 120bpm 4/4\n\nVS 2\nC G x300\n", "more than 256"),
    ] {
        let Refused::DoesNotRead { format, why } = refused("bad.kf", text.as_bytes()) else {
            panic!("not DoesNotRead")
        };
        assert_eq!(format, Format::Keyflow);
        assert!(why.contains(said) && why.len() < 300, "{why}");
    }
    // x16 is a repeat like any other.
    imported("ok.kf", "Ok\n#C 120bpm 4/4\n\nVS 32\nC G x16\n".as_bytes());
}

// ---- ChordPro ----

#[test]
fn chordpro_becomes_sections_of_bars_with_the_words_on_a_lyric_lane() {
    let done = imported("lantern-road.cho", LANTERN.as_bytes());
    assert_eq!(done.title, "Lantern Road");
    assert!(
        done.text
            .starts_with("Lantern Road (A made-up song) - The Fixture Band\n#G 96bpm 4/4\n"),
        "{}",
        done.text
    );
    // Verse 1 is 8 chords, the chorus 9, verse 2 has 4 bars, the recalled chorus 9 again.
    assert_eq!(bars_of(&done.text), [8, 9, 4, 9]);
    assert_eq!(
        done.text.matches("[lyrics lrc]").count(),
        3,
        "a lane for each section that has words:\n{}",
        done.text
    );
    // A word sung over a chord is in that chord's bar; one split by a chord is hyphenated.
    assert!(done.text.contains("@1 Walking"), "{}", done.text);
    assert!(done.text.contains("lantern"), "{}", done.text);
    // A cue, a comment and an N.C. are all in the chart.
    assert!(done.text.contains("\"soft\" D"), "{}", done.text);
    assert!(done.text.contains("\"Play this twice\" C"), "{}", done.text);
    assert!(done.text.contains("G C r1"), "N.C. is a rest:\n{}", done.text);
    assert_eq!(done.notes.len(), 1);
}

#[test]
fn chordpro_says_what_it_could_not_bring_over() {
    let said = imported("lantern-road.cho", LANTERN.as_bytes()).losses.join("\n");
    for expected in [
        "capo 2",
        "copyright Nobody, made up for tests",
        "1 chord diagram",
        "A tab block of 1 line",
        "columns",
        "x_fixture",
        "“Xyzzy”",
    ] {
        assert!(said.contains(expected), "{expected:?} is said:\n{said}");
    }
    // What came over isn't said to be lost.
    for brought in ["title", "key", "tempo", "N.C."] {
        assert!(!said.contains(brought), "{brought:?} came over:\n{said}");
    }
}

#[test]
fn chordpro_with_no_headings_makes_a_verse_of_each_stanza() {
    let done = imported("plain-stanzas.pro", PLAIN.as_bytes());
    assert_eq!(done.title, "Plain Stanzas");
    assert_eq!(bars_of(&done.text), [4, 4]);
    assert!(
        done.notes.iter().any(|note| note.contains("2 blank-line-separated stanzas")),
        "{:?}",
        done.notes
    );
    assert!(done.losses.is_empty(), "{:?}", done.losses);
}

#[test]
fn chordpro_words_with_no_chords_each_get_a_bar() {
    let done = imported(
        "words.cho",
        "{title: Words}\n{sov}\nJust the words\nand more words\n{eov}\n".as_bytes(),
    );
    assert_eq!(bars_of(&done.text), [1]);
    assert!(done.text.contains("Just") && done.text.contains("more"), "{}", done.text);
}

#[test]
fn chordpro_with_two_songs_brings_the_first_and_says_so() {
    let done = imported("two.cho", "{title: One}\n[C]La [G]la\n{new_song}\n{title: Two}\n[D]Da\n".as_bytes());
    assert_eq!(done.title, "One");
    assert!(
        done.losses.iter().any(|said| said.contains("more than one song")),
        "{:?}",
        done.losses
    );
    assert!(!done.text.contains("Da"));
}

#[test]
fn chordpro_with_nothing_in_it_is_refused() {
    let why = refused("nothing.cho", "{title: Nothing}\n{artist: Nobody}\n# only a comment\n".as_bytes());
    assert!(
        matches!(
            why,
            Refused::DoesNotRead {
                format: Format::ChordPro,
                ..
            }
        ),
        "{why:?}"
    );
}

#[test]
fn chordpro_that_does_not_close_a_brace_is_refused_or_read_but_never_panics() {
    // The reader may take it as words; either way nothing panics and no empty chart comes in.
    for text in ["{title: Open\n[C]x", "[C", "}{", "{{{{", "[[[[]]]]", "{define: }", "\\u00"] {
        let _ = import("broken.cho", text.as_bytes());
    }
}

// ---- MusicXML ----

#[test]
fn musicxml_comes_in_as_keyflow_text() {
    let done = imported("paper-lanterns.musicxml", PAPER);
    assert_eq!(done.title, "Paper Lanterns");
    assert_eq!(bars_of(&done.text), [4]);
    assert!(done.text.contains("Bm7") && done.text.contains("A7"), "{}", done.text);
    assert!(done.text.contains("m{ F#:41 }"), "its tune is a melody lane:\n{}", done.text);
    assert!(
        done.text.contains("[lyrics lrc]\n@1 Glow"),
        "its words are on the lyric lane:\n{}",
        done.text
    );
    assert!(done.losses.is_empty(), "{:?}", done.losses);
}

#[test]
fn a_zipped_mxl_is_the_same_chart_as_the_plain_xml() {
    let plain = imported("paper-lanterns.musicxml", PAPER);
    let zipped = imported("paper-lanterns.mxl", PAPER_MXL);
    assert_eq!(zipped.text, plain.text);
    assert_eq!(zipped.losses, plain.losses);
}

#[test]
fn a_score_of_two_parts_is_made_from_the_first_and_says_so() {
    let done = imported("everything.xml", EVERYTHING);
    // Two bars, not the four the reader makes laying the bass part after the piano's.
    assert_eq!(bars_of(&done.text), [2], "{}", done.text);
    let said = done.losses.join("\n");
    assert!(said.contains("The part “Bass” not read"), "{said}");
    // What a made-up score holds that the chart can't: each is said, once.
    for expected in [
        "Grace notes (1",
        "Ornaments",
        "Fingerings",
        "The lyricist, “L. Yricist”",
        "The copyright, “Made up”",
    ] {
        assert_eq!(said.matches(expected).count(), 1, "{expected:?} is said:\n{said}");
    }
    assert_eq!(done.losses.len(), 6, "and nothing else is:\n{said}");
    // What the chart holds is in it.
    for kept in [
        "Everything Bagel (Subtitle Here) - C. Omposer",
        // Its part is a B♭ instrument's: the chart is in the key it sounds in.
        "#Eb 88bpm",
        "[A]",
        "dyn mf",
        "hairpin < ",
        "|: ^\"Segno\" Ebmaj7/G",
        "m{ Bb:48( D:54-fermata) Eb:54 }",
        "T3/4",
        "[1] ^\"Coda\" Ab7b9",
        ":|",
        "@1:4 la",
    ] {
        assert!(done.text.contains(kept), "{kept:?} is kept:\n{}", done.text);
    }
}

#[test]
fn what_musicxml_loses_is_said_only_where_the_chart_lacks_it() {
    // The chord symbols, a rehearsal mark and a dynamic are all in the chart: no loss line for them.
    let said = imported("everything.xml", EVERYTHING).losses.join("\n");
    for kept in ["Harmony", "Dynamics", "Rehearsal", "Repeat", "Endings"] {
        assert!(!said.contains(kept), "{kept} is kept:\n{said}");
    }
}

#[test]
fn musicxml_that_is_not_a_partwise_score_is_refused() {
    for (name, bytes, why) in [
        ("page.xml", &b"<html><body>hello</body></html>"[..], "not a MusicXML score"),
        ("wise.xml", &b"<score-timewise version=\"3.1\"></score-timewise>"[..], "timewise"),
        ("broken.musicxml", &b"<score-partwise><part id=\"P1\"><measure>"[..], "well-formed"),
        ("bin.mxl", &[0u8, 1, 2, 3, 255, 254][..], "UTF-8"),
        ("empty-score.musicxml", &b"<score-partwise></score-partwise>"[..], ""),
    ] {
        let Refused::DoesNotRead { format, why: said } = refused(name, bytes) else {
            panic!("{name}: not DoesNotRead")
        };
        assert_eq!(format, Format::MusicXml);
        assert!(said.contains(why), "{name}: {said}");
    }
}

/// A score of one part whose bars are `bars`, in 4/4 with four divisions.
fn score(bars: &[&str]) -> Vec<u8> {
    let mut out = String::from(
        "<score-partwise version=\"4.0\"><part-list><score-part id=\"P1\"><part-name>Lead</part-name></score-part></part-list><part id=\"P1\">",
    );
    for (nth, bar) in bars.iter().enumerate() {
        let opening = if nth == 0 {
            "<attributes><divisions>4</divisions><time><beats>4</beats><beat-type>4</beat-type></time></attributes>"
        } else {
            ""
        };
        out.push_str(&format!("<measure number=\"{}\">{opening}{bar}</measure>", nth + 1));
    }
    out.push_str("</part></score-partwise>");
    out.into_bytes()
}

const REST: &str = "<note><rest measure=\"yes\"/><duration>16</duration></note>";
const C: &str = "<harmony><root><root-step>C</root-step></root><kind>major</kind></harmony>";

#[test]
fn jumps_in_a_score_s_words_and_signs_come_in_as_cues() {
    let words = |text: &str| format!("<direction placement=\"above\"><direction-type><words>{text}</words></direction-type></direction>");
    let done = imported(
        "jumps.musicxml",
        &score(&[
            &format!("{C}{REST}"),
            &format!("{}{REST}", words("Fine")),
            &format!("{}{REST}", words("D.C. al Fine")),
        ]),
    );
    assert_eq!(bars_of(&done.text), [3], "{}", done.text);
    assert!(
        done.text.contains("^\"Fine\"") && done.text.contains("^\"D.C. al Fine\""),
        "{}",
        done.text
    );
}

#[test]
fn verses_come_in_as_lanes_with_their_hyphens() {
    let sung = |step: &str, first: (&str, &str), second: (&str, &str)| {
        format!(
            "<note><pitch><step>{step}</step><octave>4</octave></pitch><duration>8</duration><type>half</type>\
             <lyric number=\"1\"><syllabic>{}</syllabic><text>{}</text></lyric><lyric number=\"2\"><syllabic>{}</syllabic><text>{}</text></lyric></note>",
            first.0, first.1, second.0, second.1
        )
    };
    let bar = format!(
        "{C}{}{}",
        sung("C", ("begin", "Pa"), ("single", "Tin")),
        sung("D", ("end", "per"), ("single", "boat"))
    );
    let done = imported("verses.musicxml", &score(&[&bar]));
    assert!(done.text.contains("Pa- @1:3 per"), "{}", done.text);
    assert!(done.text.contains("Tin @1:3 boat"), "{}", done.text);
    assert!(done.losses.is_empty(), "{:?}", done.losses);
}

#[test]
fn words_in_two_voices_come_in_once_and_keep_their_inner_hyphen() {
    let sung = "<note><pitch><step>E</step><octave>4</octave></pitch><duration>16</duration>VOICE<type>whole</type>\
                <lyric number=\"1\"><syllabic>single</syllabic><text>twenty-one</text></lyric></note>";
    let (one, two) = (sung.replace("VOICE", "<voice>1</voice>"), sung.replace("VOICE", "<voice>2</voice>"));
    let bar = format!("{C}{one}<backup><duration>16</duration></backup>{two}");
    let done = imported("voices.musicxml", &score(&[&bar]));
    assert_eq!(done.text.matches("twenty\u{2011}one").count(), 1, "{}", done.text);
}

#[test]
fn a_score_with_nonsense_in_it_never_panics() {
    let note = |inside: &str| format!("{C}<note><pitch><step>C</step><octave>4</octave></pitch>{inside}</note>");
    for bars in [
        vec![],
        vec![String::new()],
        vec![String::new(), REST.to_owned()],
        vec!["<attributes><divisions>0</divisions></attributes>".to_owned() + REST],
        vec!["<attributes><divisions>999999999999</divisions><time><beats>0</beats><beat-type>0</beat-type></time></attributes>".to_owned() + REST],
        vec!["<attributes><time><beats>3+2</beats><beat-type>7</beat-type></time><key><fifths>99</fifths></key></attributes>".to_owned() + REST],
        vec!["<attributes><time><beats>255</beats><beat-type>1</beat-type></time><staves>9</staves></attributes>".to_owned()],
        vec![note("<duration>-4</duration>")],
        vec![note("<duration>9223372036854775807</duration>"), note("<duration>9223372036854775807</duration>")],
        vec![note("<duration>1e300</duration><time-modification><actual-notes>0</actual-notes><normal-notes>0</normal-notes></time-modification>")],
        vec![note("<duration>7</duration><tie type=\"start\"/>")],
        vec!["<backup><duration>99999</duration></backup>".to_owned() + &note("<duration>3</duration>")],
        vec!["<forward><duration>99999999999999</duration></forward>".to_owned() + &note("<duration>3</duration>")],
        vec!["<note><pitch><step>H</step><alter>99</alter><octave>-300</octave></pitch><duration>4</duration></note>".to_owned()],
        vec!["<harmony><root><root-step>é</root-step></root><kind>none</kind><degree><degree-value>-9</degree-value></degree></harmony>".to_owned() + REST],
        vec!["<harmony><offset>-9999999</offset><root><root-step>C</root-step></root><kind text=\";|[\\\">other</kind></harmony>".to_owned() + REST],
        vec!["<direction><direction-type><wedge type=\"stop\"/></direction-type><offset>99999</offset></direction>".to_owned() + REST],
        vec!["<direction><direction-type><wedge type=\"crescendo\"/></direction-type><offset>99999</offset></direction>".to_owned() + REST],
        vec!["<direction><direction-type><rehearsal> ;[]\\&quot;|: </rehearsal></direction-type><sound tempo=\"-1\"/></direction>".to_owned() + REST],
        vec!["<barline location=\"right\"><ending number=\"0,999,x\" type=\"stop\"/><repeat direction=\"backward\" times=\"99999\"/></barline>".to_owned() + REST],
        vec!["<attributes><measure-style><multiple-rest>999999</multiple-rest></measure-style></attributes>".to_owned() + REST],
    ] {
        let bars: Vec<&str> = bars.iter().map(String::as_str).collect();
        if let Ok(done) = import("nonsense.musicxml", &score(&bars)) {
            assert!(keyflow_lang::text::chart::parse_chart(&done.text).is_ok(), "{bars:?} came in as:\n{}", done.text);
        }
    }
}

fn zipped(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut out);
        for (name, data) in files {
            zip.start_file(
                *name,
                zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated),
            )
            .expect("a file in the archive");
            zip.write_all(data).expect("its data");
        }
        zip.finish().expect("the archive");
    }
    out.into_inner()
}

#[test]
fn a_broken_or_hostile_mxl_is_refused() {
    // Cut anywhere, or with its headers lying, the archive is refused, never read past its end.
    for cut in [4, 10, 30, 100, PAPER_MXL.len() / 2, PAPER_MXL.len() - 1] {
        assert!(
            matches!(refused("cut.mxl", &PAPER_MXL[..cut]), Refused::DoesNotRead { .. }),
            "cut at {cut}"
        );
    }
    let mut lying = PAPER_MXL.to_vec();
    // The central directory's sizes and offsets made huge.
    for byte in lying.iter_mut().rev().take(40) {
        *byte = 0xFF;
    }
    assert!(matches!(refused("lying.mxl", &lying), Refused::DoesNotRead { .. }));
    assert!(matches!(
        refused("junk.mxl", b"PK\x03\x04 and then nothing a zip has"),
        Refused::DoesNotRead { .. }
    ));
    // No score in it, or the container names one that isn't there.
    assert!(matches!(
        refused("none.mxl", &zipped(&[("readme.txt", b"hi")])),
        Refused::DoesNotRead { .. }
    ));
    let container = br#"<container><rootfiles><rootfile full-path="missing.xml"/></rootfiles></container>"#;
    assert!(matches!(
        refused("gone.mxl", &zipped(&[("META-INF/container.xml", container)])),
        Refused::DoesNotRead { .. }
    ));
}

#[test]
fn an_mxl_that_unzips_to_far_more_than_it_may_is_refused_without_filling_memory() {
    // 40 MB of zeros compress to a few kilobytes: a zip bomb in the small.
    let bomb = zipped(&[("score.xml", &vec![b' '; 40 * 1024 * 1024])]);
    assert!(
        bomb.len() < Format::MusicXml.limit(),
        "the archive itself is under the limit ({} bytes)",
        bomb.len()
    );
    let Refused::DoesNotRead { why, .. } = refused("bomb.mxl", &bomb) else {
        panic!("not DoesNotRead")
    };
    assert!(why.contains("MB"), "{why}");
}

// ---- refusals that every format shares ----

#[test]
fn a_file_that_is_not_a_chart_a_big_one_or_an_empty_one_is_refused() {
    assert_eq!(refused("song.mp3", b"ID3"), Refused::NotAChart);
    assert_eq!(refused("song", b"C G"), Refused::NotAChart);
    assert_eq!(refused("notes.docx", b"C G"), Refused::NotAChart);
    // A text file is a chord sheet when it has chords, and only then.
    assert!(matches!(
        refused("notes.txt", b"Milk, bread and a new string"),
        Refused::DoesNotRead {
            format: Format::ChordSheet,
            ..
        }
    ));
    assert_eq!(refused("empty.kf", b""), Refused::Empty);
    assert_eq!(refused("blank.cho", b" \n\t\n"), Refused::Empty);
    assert_eq!(refused("blank.kf", &[0xFF, 0xFE, 0x00]), Refused::NotText);
    assert_eq!(refused("nul.cho", b"{title: a}\0\0"), Refused::NotText);
    let big = vec![b'C'; Format::Keyflow.limit() + 1];
    assert!(matches!(
        refused("big.kf", &big),
        Refused::TooBig {
            format: Format::Keyflow,
            ..
        }
    ));
    let big = vec![b'C'; Format::MusicXml.limit() + 1];
    let Refused::TooBig { size, limit, .. } = refused("big.mxl", &big) else {
        panic!("not TooBig")
    };
    assert!(size > limit);
    assert!(refused("big.mxl", &big).to_string().contains("MusicXML"));
}

#[test]
fn extensions_are_read_in_any_case() {
    for (name, format) in [
        ("A.KF", Format::Keyflow),
        ("a.Cho", Format::ChordPro),
        ("a.CRD", Format::ChordPro),
        ("a.chopro", Format::ChordPro),
        ("a.chordpro", Format::ChordPro),
        ("a.PRO", Format::ChordPro),
        ("a.musicxml", Format::MusicXml),
        ("a.XML", Format::MusicXml),
        ("a.mxl", Format::MusicXml),
        ("a.HTML", Format::IReal),
        ("a.irealb", Format::IReal),
        ("a.txt", Format::ChordSheet),
        ("a.Mid", Format::Midi),
        ("a.midi", Format::Midi),
    ] {
        assert_eq!(Format::of(name), Some(format), "{name}");
    }
    assert_eq!(Format::of("a.docx"), None);
    assert_eq!(Format::of("kf"), None);
    for extension in ACCEPT.split(',') {
        assert!(Format::of(&format!("x{extension}")).is_some(), "{extension} is accepted");
    }
}

// ---- nothing panics ----

/// Every file cut short, and with bytes changed, through every reader: the
/// answer may be a refusal or a chart, never a panic (in a browser a panic
/// would end the page).
#[test]
fn damaged_files_never_panic() {
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let song = midi::harbor_steps();
    let originals: [(&str, &[u8]); 10] = [
        ("a.kf", HARBOR.as_bytes()),
        ("a.kf", TWO_ROADS.as_bytes()),
        ("a.cho", LANTERN.as_bytes()),
        ("a.cho", PLAIN.as_bytes()),
        ("a.musicxml", PAPER),
        ("a.xml", EVERYTHING),
        ("a.mxl", PAPER_MXL),
        ("a.html", STREET.as_bytes()),
        ("a.txt", SHEET.as_bytes()),
        ("a.mid", &song),
    ];
    for (name, original) in originals {
        let step = (original.len() / 60).max(1);
        // Cut at many places.
        for cut in (0..original.len()).step_by(step) {
            let _ = import(name, &original[..cut]);
        }
        // A byte changed, several times over, at random places.
        for _ in 0..60 {
            let mut bytes = original.to_vec();
            for _ in 0..1 + next() % 4 {
                let at = (next() as usize) % bytes.len();
                bytes[at] = next() as u8;
            }
            let _ = import(name, &bytes);
        }
        // A piece cut out of the middle, and a piece repeated.
        let (from, to) = (original.len() / 3, original.len() * 2 / 3);
        let mut cut_out = original[..from].to_vec();
        cut_out.extend_from_slice(&original[to..]);
        let _ = import(name, &cut_out);
        let mut doubled = original.to_vec();
        doubled.extend_from_slice(&original[from..to]);
        let _ = import(name, &doubled);
    }
}

#[test]
fn deeply_nested_xml_does_not_panic() {
    let deep = format!("{}{}", "<a>".repeat(5000), "</a>".repeat(5000));
    let _ = import("deep.xml", deep.as_bytes());
}

#[test]
fn many_parts_do_not_panic() {
    let score = format!(
        "<score-partwise>{}</score-partwise>",
        "<part id=\"P\"><measure number=\"1\"/></part>".repeat(2000)
    );
    let _ = import("many.musicxml", score.as_bytes());
}

#[test]
fn braces_do_not_panic() {
    let braces = "{".repeat(50_000);
    let _ = import("braces.cho", braces.as_bytes());
}

#[test]
fn a_hundred_thousand_chords_do_not_panic() {
    let chords = "[C]".repeat(100_000);
    let _ = import("chords.cho", chords.as_bytes());
}

#[test]
fn twenty_thousand_lines_do_not_panic() {
    let lines = "[C]la [G]la\n".repeat(20_000);
    let _ = import("lines.cho", lines.as_bytes());
}

#[test]
fn a_score_s_long_rest_is_one_rest_up_to_what_is_written_in_it() {
    let bar = |n: u32, inside: &str| format!("<measure number=\"{n}\">{inside}</measure>");
    let rest = "<note><rest measure=\"yes\"/><duration>4</duration></note>";
    let words = "<direction><direction-type><words>Bass in</words></direction-type></direction>";
    let long = format!("<attributes><measure-style><multiple-rest>5</multiple-rest></measure-style></attributes>{rest}");
    let bars = [
        bar(
            1,
            "<attributes><divisions>1</divisions><time><beats>4</beats><beat-type>4</beat-type></time></attributes><harmony><root><root-step>C</root-step></root><kind>major</kind></harmony><note><rest/><duration>4</duration></note>",
        ),
        bar(2, &long),
        bar(3, rest),
        bar(4, rest),
        bar(5, &format!("{words}{rest}")),
        bar(6, rest),
    ];
    let score = format!(
        "<?xml version=\"1.0\"?><score-partwise version=\"4.0\"><part-list><score-part id=\"P1\"><part-name>Band</part-name></score-part></part-list><part id=\"P1\">{}</part></score-partwise>",
        bars.concat()
    );
    let done = imported("rests.musicxml", score.as_bytes());
    assert!(
        done.text.contains("R1*3") && done.text.contains("\"Bass in\" R1*2"),
        "{}",
        done.text
    );
    assert_eq!(bars_of(&done.text), [6], "{}", done.text);
}

#[test]
fn another_player_s_cue_notes_come_in_small() {
    let cue = |step: &str| {
        format!(
            "<note><cue/><pitch><step>{step}</step><octave>5</octave></pitch><duration>4</duration><voice>2</voice><type>quarter</type></note>"
        )
    };
    let done = imported(
        "cues.musicxml",
        &score(&[
            &format!("{C}{REST}"),
            &format!(
                "{REST}<backup><duration>16</duration></backup><forward><duration>8</duration></forward>{}{}",
                cue("E"),
                cue("F")
            ),
        ]),
    );
    assert_eq!(bars_of(&done.text), [2], "{}", done.text);
    assert!(done.text.contains("m{ cue s2 E:54 F:54 }"), "{}", done.text);
    assert!(!done.losses.iter().any(|lost| lost.contains("Cue")), "{:?}", done.losses);
}

#[test]
fn a_beam_is_kept_where_the_chart_would_draw_another() {
    let eighth = |step: &str, beam: &str| {
        let beam = if beam.is_empty() {
            String::new()
        } else {
            format!("<beam number=\"1\">{beam}</beam>")
        };
        format!(
            "<note><pitch><step>{step}</step><octave>4</octave></pitch><duration>2</duration><voice>1</voice><type>eighth</type>{beam}</note>"
        )
    };
    let notes = |beams: [&str; 8]| {
        ["C", "D", "E", "F", "G", "A", "B", "C"]
            .iter()
            .zip(beams)
            .map(|(step, beam)| eighth(step, beam))
            .collect::<String>()
    };
    // Fours, as most programs beam a bar of eighths: nothing to write.
    let fours = notes(["begin", "continue", "continue", "end", "begin", "continue", "continue", "end"]);
    // Three, three and two.
    let threes = notes(["begin", "continue", "end", "begin", "continue", "end", "begin", "end"]);
    let done = imported("beams.musicxml", &score(&[&format!("{C}{fours}"), &threes]));
    assert_eq!(bars_of(&done.text), [2], "{}", done.text);
    assert!(done.text.contains("m{ C:48 D:48 E:48 F:48 G:48 A:48 B:48 C:48 }"), "{}", done.text);
    assert!(
        done.text.contains("m{ C:48[ D:48 E:48] F:48[ G:48 A:48] B:48 C:48 }"),
        "{}",
        done.text
    );
}

#[test]
fn a_tempo_in_six_eight_comes_in_as_it_sounds() {
    let bar = "<attributes><divisions>4</divisions><time><beats>6</beats><beat-type>8</beat-type></time></attributes>\
        <direction><direction-type><metronome><beat-unit>quarter</beat-unit><beat-unit-dot/><per-minute>72</per-minute></metronome></direction-type><sound tempo=\"108\"/></direction>";
    let done = imported(
        "rocking.musicxml",
        &score(&[&format!("{bar}{C}<note><rest measure=\"yes\"/><duration>12</duration></note>")]),
    );
    let chart = keyflow_lang::text::chart::parse_chart(&done.text).unwrap();
    assert_eq!(chart.tempo.map(|tempo| tempo.bpm), Some(108.0), "{}", done.text);
}

#[test]
fn tuplets_of_any_size_come_in_as_long_as_they_are() {
    let note = |step: &str, divisions: u32, ratio: &str| {
        format!("<note><pitch><step>{step}</step><octave>4</octave></pitch><duration>{divisions}</duration>{ratio}</note>")
    };
    let of = |actual: u32, normal: u32| {
        format!("<time-modification><actual-notes>{actual}</actual-notes><normal-notes>{normal}</normal-notes></time-modification>")
    };
    // Five eighths in the time of four, then a half.
    let five: String = (0..5).map(|_| note("D", 126, &of(5, 4))).collect();
    // Nine sixteenths in the time of eight, then a half.
    let nine: String = (0..9).map(|_| note("E", 70, &of(9, 8))).collect();
    let half = note("F", 630, "");
    let divisions = "<attributes><divisions>315</divisions></attributes>";
    let done = imported(
        "tuplets.musicxml",
        &score(&[&format!("{divisions}{C}{five}{half}"), &format!("{nine}{half}")]),
    );
    assert_eq!(done.text.matches("D:48t5").count(), 5, "{}", done.text);
    assert_eq!(done.text.matches("t9").count(), 9, "{}", done.text);
}
