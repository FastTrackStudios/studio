//! Music that was changed or lost on its way in.

use super::*;

/// The chart text `sheet` comes to.
fn text_of(name: &str, sheet: &str) -> String {
    imported(name, sheet.as_bytes()).text
}

fn chords(name: &str, sheet: &str) -> String {
    chords_of(&text_of(name, sheet)).join(" | ")
}

// ---- ChordPro ----

#[test]
fn chords_beside_a_plain_heading_are_its_bars() {
    let text = text_of("a.cho", "Intro: [G] [D]\n\n[C]Amazing [F]grace\n");
    assert_eq!(chords_of(&text), ["G", "D", "C", "F"], "{text}");
    assert_eq!(bars_of(&text), [2, 2], "{text}");
}

#[test]
fn a_heading_with_a_colon_or_a_comma_is_still_one() {
    let text = text_of("a.txt", "[Intro]\nG D\n\n[Verse 1: Ed]\nC F\n\n[Chorus, loud]\nC\n");
    assert_eq!(bars_of(&text), [2, 2, 1], "{text}");
    let text = text_of("a.cho", "{sov: Verse 1, softly: now}\n[C]a [G]b\n{eov}\n");
    assert_eq!(bars_of(&text), [2], "{text}");
}

#[test]
fn a_comment_over_an_environment_heads_the_same_section() {
    let text = text_of("a.cho", "{c: Chorus}\n{soc}\n[G]Sing [D]it\n{eoc}\n{c: Verse}\n[C]a\n{c: Chorus}\n");
    assert_eq!(chords_of(&text), ["G", "D", "C", "G", "D"], "{text}");
}

#[test]
fn a_recalled_chorus_keeps_what_is_said_of_it() {
    let text = text_of("a.cho", "{soc}\n[G]Sing [D]it\n{eoc}\n{c: Twice as loud}\n{chorus}\n");
    assert_eq!(chords_of(&text), ["G", "D", "G", "D"], "{text}");
    assert!(text.contains("\"Twice as loud\""), "{text}");
}

#[test]
fn headings_in_brackets_over_inline_chords_are_headings() {
    let done = import_text("[Verse 1]\n[G]Hello [C]world\n\n[Chorus]\n[F]Sing\n\n[Guitar Break]\n[A]\n").unwrap();
    assert_eq!(done.format, Format::ChordPro);
    assert_eq!(chords_of(&done.text), ["G", "C", "F", "A"], "{}", done.text);
    assert!(done.text.contains("\nCH 1\n"), "{}", done.text);
    assert!(done.losses.is_empty(), "{:?}", done.losses);
}

#[test]
fn a_later_verse_of_words_goes_over_the_first_ones_chords() {
    for (name, sheet) in [
        (
            "a.txt",
            "[Verse 1]\nG    D\nfirst words\nEm   C\nmore words\n\n[Verse 2]\nsecond verse\nis here\n",
        ),
        (
            "a.cho",
            "{sov}\n[G]first [D]words\n[Em]more [C]words\n{eov}\n{sov}\nsecond verse\nis here\n{eov}\n",
        ),
    ] {
        let done = imported(name, sheet.as_bytes());
        let text = &done.text;
        assert_eq!(chords_of(text), ["G", "D", "Em", "C", "G", "D", "Em", "C"], "{text}");
        assert!(text.contains("@1 second @2 verse") && text.contains("@3 is @4 here"), "{text}");
        assert!(done.notes.iter().any(|note| note.contains("no chords")), "{:?}", done.notes);
    }
}

#[test]
fn chordpro_chords_are_read_whole_or_said() {
    let done = imported("a.cho", b"[C7-9]x [Am7-5]y [Cmin7]z [G/B]w");
    assert_eq!(chords_of(&done.text), ["C7b9", "Am7b5", "Cm7", "G/B"], "{}", done.text);
}

#[test]
fn a_title_is_kept_whatever_is_in_it() {
    for title in [
        "(I Can't Get No) Rest",
        "Harbor - Live",
        "One; Two",
        "Interlude",
        "Solo",
        "C",
        "Été",
    ] {
        let text = text_of("a.cho", &format!("{{title: {title}}}\n{{artist: Amy}}\n{{key: Eb}}\n[Eb]a [Bb]b\n"));
        let chart = keyflow_lang::text::chart::parse_chart(&text).unwrap();
        let wanted = title.replace(';', ",");
        assert_eq!(chart.metadata.title.as_deref(), Some(wanted.as_str()), "{text}");
        assert_eq!(chart.metadata.artist.as_deref(), Some("Amy"), "{text}");
        assert_eq!(chords_of(&text), ["Eb", "Bb"], "{text}");
        assert!(chart.initial_key.is_some(), "{text}");
    }
}

#[test]
fn a_change_of_key_time_or_tempo_is_at_its_bar() {
    let text = text_of(
        "a.cho",
        "{key: G}\n{time: 4/4}\n{tempo: 80}\n[G]a\n{time: 3/4}\n{key: A}\n{tempo: 120}\n[A]b [D]c\n",
    );
    let chart = keyflow_lang::text::chart::parse_chart(&text).unwrap();
    let meters: Vec<(u8, u8)> = chart
        .sections
        .iter()
        .flat_map(|section| section.measures())
        .map(|bar| bar.time_signature)
        .collect();
    assert_eq!(meters, [(4, 4), (3, 4), (3, 4)], "{text}");
    assert!(text.contains("\n#A\n") && text.contains("\n->120bpm\n"), "{text}");
}

#[test]
fn old_and_wide_files_read() {
    assert!(imported("a.cho", b"{title: Caf\xe9}\n[G]Caf\xe9\n").text.contains("Café"));
    let wide = |text: &str| -> Vec<u8> {
        std::iter::once(0xFEFF_u16)
            .chain(text.encode_utf16())
            .flat_map(u16::to_le_bytes)
            .collect()
    };
    assert!(imported("a.txt", &wide("Café\n\n[Verse]\nG  C\nla la\n")).text.contains("Café"));
}

// ---- Chord sheets ----

#[test]
fn slashes_and_dots_are_beats_wherever_they_stand() {
    for (sheet, bars) in [
        ("[Verse]\n| G | / / D / |\n", "G G // D //"),
        ("[Verse]\n| G D | / / / / |\n", "G // D // D"),
        ("[Verse]\n| G . . D |\n", "G /// D /"),
        ("[Verse]\n| G - - D |\n", "G /// D /"),
        ("[Verse]\n| G - D |\n", "G // D //"),
    ] {
        let text = text_of("a.txt", sheet);
        assert!(text.lines().any(|line| line == bars), "{sheet}:\n{text}");
    }
}

#[test]
fn a_remark_after_a_line_of_chords_does_not_make_it_words() {
    let sheet = "[Verse]\nG  D  Em  C\nwords\nAm  F  C  G  riff\nA man\n";
    assert_eq!(chords("a.txt", sheet), "G | D | Em | C | Am | F | C | G");
    assert!(text_of("a.txt", sheet).contains("\"riff\""));
}

#[test]
fn no_chord_is_a_bar_of_rest() {
    let done = imported("a.kf", b"T - A\n#C 80bpm 4/4\n\nVS 3\nC | N.C. | G\n");
    assert_eq!(chords_of(&done.text), ["C", "", "G"]);
}

// ---- MusicXML ----

const HARMONY: &str = "<harmony><root><root-step>X</root-step></root><kind>major</kind></harmony>";

fn over(root: char) -> String {
    HARMONY.replace('X', &root.to_string())
}

fn slash(length: u32) -> String {
    format!(
        "<note><pitch><step>B</step><octave>4</octave></pitch><duration>{length}</duration><voice>1</voice>\
         <stem>none</stem><notehead>slash</notehead></note>"
    )
}

/// `count` fours of `score`'s divisions of rest.
fn quarter(length: u32) -> String {
    format!("<note><rest/><duration>{length}</duration><voice>1</voice></note>")
}

fn from_bars(bars: &[String]) -> Imported {
    let bars: Vec<&str> = bars.iter().map(String::as_str).collect();
    imported("s.musicxml", &score(&bars))
}

#[test]
fn slashes_shorter_than_the_beat_keep_their_chords() {
    let time = "<attributes><divisions>4</divisions><time><beats>2</beats><beat-type>2</beat-type></time></attributes>\
                <direction><direction-type><words>Easy</words></direction-type></direction>";
    let first = format!(
        "{time}{}{}{}{}{}{}{}{}",
        over('C'),
        slash(4),
        over('D'),
        slash(4),
        over('E'),
        slash(4),
        over('F'),
        slash(4)
    );
    let second = format!("{}{}{}{}{}{}", over('C'), slash(4), slash(4), slash(4), over('G'), slash(4));
    let done = from_bars(&[first, second]);
    assert_eq!(chords_of(&done.text), ["C D E F", "C G"], "{}", done.text);
}

#[test]
fn an_ending_of_two_bars_is_repeated_whole() {
    let ending = |number: u8, kind: &str| {
        let side = if kind == "start" { "left" } else { "right" };
        format!("<barline location=\"{side}\"><ending number=\"{number}\" type=\"{kind}\"/>")
    };
    let four = "<attributes><divisions>4</divisions></attributes>";
    let again = "<repeat direction=\"backward\"/></barline>";
    let done = from_bars(&[
        format!(
            "{four}<barline location=\"left\"><repeat direction=\"forward\"/></barline>{}{}",
            over('C'),
            quarter(16)
        ),
        format!("{}{}", over('D'), quarter(16)),
        format!("{}</barline>{}{}", ending(1, "start"), over('E'), quarter(16)),
        format!("{}{}{}{again}", over('F'), quarter(16), ending(1, "stop")),
        format!("{}</barline>{}{}", ending(2, "start"), over('G'), quarter(16)),
        format!("{}{}{}{again}", over('A'), quarter(16), ending(2, "stop")),
        format!(
            "{}</barline>{}{}{}</barline>",
            ending(3, "start"),
            over('B'),
            quarter(16),
            ending(3, "stop")
        ),
    ]);
    assert_eq!(done.text.matches("|:").count(), 1, "{}", done.text);
}

#[test]
fn chords_over_a_repeat_sign_are_the_bars_own() {
    let sign =
        |kind: &str| format!("<attributes><measure-style><measure-repeat type=\"{kind}\">1</measure-repeat></measure-style></attributes>");
    let four = "<attributes><divisions>4</divisions></attributes>";
    let done = from_bars(&[
        format!("{four}{}{}", over('C'), quarter(16)),
        format!("{}{}{}", sign("start"), over('F'), quarter(16)),
        format!("{}{}", over('G'), quarter(16)),
        format!("{}{}{}", sign("stop"), over('A'), quarter(16)),
    ]);
    assert_eq!(chords_of(&done.text), ["C", "F", "G", "A"], "{}", done.text);
}

#[test]
fn chords_at_one_place_share_it_and_a_late_one_opens_the_next_bar() {
    let four = "<attributes><divisions>4</divisions></attributes>";
    let done = from_bars(&[
        format!("{four}{}{}{}", over('C'), over('G'), quarter(16)),
        format!("{}{}{}", over('F'), quarter(16), over('A')),
        quarter(16),
    ]);
    assert_eq!(chords_of(&done.text), ["C G", "F", "A"], "{}", done.text);
}

#[test]
fn chords_over_the_lower_staff_are_read_when_the_upper_has_none() {
    let four = "<attributes><divisions>4</divisions><staves>2</staves></attributes>";
    let low = |root| over(root).replace("</harmony>", "<staff>2</staff></harmony>");
    let done = from_bars(&[format!("{four}{}{}", low('C'), quarter(16)), format!("{}{}", low('G'), quarter(16))]);
    assert_eq!(chords_of(&done.text), ["C", "G"], "{}", done.text);
}

#[test]
fn a_score_called_interlude_keeps_its_name_key_and_meter() {
    for title in ["Interlude", "Solo", "Bm", "[Untitled]"] {
        let four = "<attributes><divisions>4</divisions><key><fifths>-3</fifths></key>\
                    <time><beats>3</beats><beat-type>4</beat-type></time></attributes>";
        let xml = String::from_utf8(score(&[&format!("{four}{}{}", over('C'), quarter(12)), &quarter(12)])).unwrap();
        let at = xml.find("<part-list>").expect("a part list");
        let xml = format!("{}<work><work-title>{title}</work-title></work>{}", &xml[..at], &xml[at..]);
        let done = imported("s.musicxml", xml.as_bytes());
        let chart = keyflow_lang::text::chart::parse_chart(&done.text).unwrap();
        assert_eq!(chart.metadata.title.as_deref(), Some(title), "{}", done.text);
        assert_eq!(
            chart.initial_time_signature.map(|time| (time.numerator, time.denominator)),
            Some((3, 4)),
            "{}",
            done.text
        );
        assert_eq!(bars_of(&done.text).iter().sum::<usize>(), 2, "{}", done.text);
    }
}

#[test]
fn a_rehearsal_mark_called_melody_is_a_section() {
    let mark = |name: &str| format!("<direction><direction-type><rehearsal>{name}</rehearsal></direction-type></direction>");
    let four = "<attributes><divisions>4</divisions></attributes>";
    let done = from_bars(&[
        format!("{four}{}{}{}", mark("Verse"), over('C'), quarter(16)),
        format!("{}{}{}", mark("Melody"), over('F'), quarter(16)),
        format!("{}{}{}", mark("Chorus"), over('G'), quarter(16)),
    ]);
    assert_eq!(chords_of(&done.text), ["C", "F", "G"], "{}", done.text);
    assert_eq!(bars_of(&done.text), [1, 1, 1], "{}", done.text);
}

#[test]
fn a_score_in_another_encoding_reads() {
    let xml = String::from_utf8(score(&[&format!("{}{}", over('C'), quarter(4))])).unwrap();
    let wide: Vec<u8> = std::iter::once(0xFEFF_u16)
        .chain(xml.encode_utf16())
        .flat_map(u16::to_be_bytes)
        .collect();
    assert_eq!(chords_of(&imported("s.musicxml", &wide).text), ["C"]);
}

#[test]
fn a_change_after_a_sections_last_bar_is_on_the_next_ones_first() {
    let text = text_of(
        "a.cho",
        "{key: G}\n{c: Verse}\n[G]a\n{time: 3/4}\n{key: A}\n{c: Chorus}\n[A]b\n{key: G}\n{c: Verse}\n[G]c\n",
    );
    let chart = keyflow_lang::text::chart::parse_chart(&text).unwrap();
    let meters: Vec<_> = chart
        .sections
        .iter()
        .flat_map(|s| s.measures())
        .map(|bar| bar.time_signature)
        .collect();
    assert_eq!(meters, [(4, 4), (3, 4), (3, 4)], "{text}");
    let keys: Vec<_> = chart
        .key_changes
        .iter()
        .map(|change| (change.section_index, change.to_key.short_name()))
        .collect();
    assert_eq!(
        keys.iter().map(|(at, _)| *at).collect::<Vec<_>>(),
        [1, 2],
        "there, and home again: {text}"
    );
}

#[test]
fn a_change_to_a_key_of_four_letters_is_read() {
    let text = text_of("a.cho", "{key: A}\n{c: Verse}\n[A]a\n{key: F#m}\n{c: Chorus}\n[F#m]b\n");
    let chart = keyflow_lang::text::chart::parse_chart(&text).unwrap();
    assert_eq!(chart.key_changes.len(), 1, "{text}");
    assert_eq!(chords_of(&text), ["A", "F#m"], "{text}");
}

#[test]
fn a_section_of_no_chord_isnt_given_the_last_ones_chords() {
    let text = text_of("a.cho", "{sov}\n[G]a [D]b\n{eov}\n{sov}\n[N.C.]spoken\n{eov}\n");
    assert_eq!(chords_of(&text), ["G", "D", ""], "{text}");
    assert_eq!(bars_of(&text), [2, 1], "{text}");
}

#[test]
fn a_chord_nobody_reads_is_said_and_no_heading() {
    for name in ["H7", "Hm", "Fis", "Hbm", "h"] {
        let done = imported("a.cho", format!("[C]a\n[{name}]\n[G]b\n").as_bytes());
        assert_eq!(bars_of(&done.text), [3], "{name}: {}", done.text);
        assert!(done.losses.iter().any(|loss| loss.contains(name)), "{name}: {:?}", done.losses);
    }
}

#[test]
fn a_short_heading_that_is_no_chord_opens_its_section() {
    for name in ["End", "Out", "V1", "B-part", "D.C."] {
        let done = imported("a.cho", format!("[C]a\n[{name}]\n[G]b\n").as_bytes());
        assert_eq!(bars_of(&done.text), [1, 1], "{name}: {}", done.text);
        assert_eq!(done.losses, Vec::<String>::new(), "{name}");
    }
}

#[test]
fn a_flat_minor_is_minor() {
    let text = text_of("a.cho", "{key: C}\n{c: Verse}\n[C]a\n{key: Abm}\n{c: Chorus}\n[Abm]b\n");
    let chart = keyflow_lang::text::chart::parse_chart(&text).unwrap();
    assert_eq!(chart.key_changes[0].to_key.short_name(), "Abm", "{text}");
}

#[test]
fn a_block_nobody_ended_ends_where_the_next_begins() {
    let done = imported("a.cho", b"[C]a\n{sot}\ne|--0--|\n\n{soc}\n[G]Sing\n{eoc}\n");
    assert_eq!(chords_of(&done.text), ["C", "G"], "{}", done.text);
    assert!(done.losses.iter().any(|loss| loss.contains("tab")), "{:?}", done.losses);
}

#[test]
fn music_beside_a_directive_is_read() {
    let text = text_of("a.cho", "{soc}[G]Sing [D]it{eoc}\n{c: softly} [C]Hello\n");
    assert_eq!(chords_of(&text), ["G", "D", "C"], "{text}");
    assert_eq!(bars_of(&text), [2, 1], "{text}");
    let text = text_of("a.cho", "[G]Sing {x2} [D]it\n");
    assert_eq!(chords_of(&text), ["G", "D"], "{text}");
}

#[test]
fn a_section_of_the_writers_own_is_called_that() {
    let sheet = "{start_of_prechorus}\n[F]x\n{end_of_prechorus}\n{start_of_abc}\nX:1\nCDEF|\n{end_of_abc}\n\
                 {start_of_verse: label=\"Verse 1\"}\n[C]a\n{end_of_verse}\n{cb: Chorus}\n[G]b\n";
    let done = imported("a.cho", sheet.as_bytes());
    assert_eq!(chords_of(&done.text), ["F", "C", "G"], "{}", done.text);
    assert!(done.text.contains("\nPRE") && done.text.contains("\nCH"), "{}", done.text);
    assert!(!done.text.contains("label") && !done.text.contains("CDEF"), "{}", done.text);
}

#[test]
fn chords_in_brackets_with_a_space_after_are_chords() {
    let text = text_of("a.txt", "[Am] Hello [G] world\n");
    assert_eq!(chords_of(&text), ["Am", "G"], "{text}");
}

#[test]
fn a_minor_key_is_minor_however_it_is_written() {
    for key in ["A Minor", "Am", "A min", "A minor", "Amin"] {
        let text = text_of("a.txt", &format!("Key: {key}\n\n[Verse]\nAm  G\nla la\n"));
        assert!(text.contains("#Am"), "{key}: {text}");
        let text = text_of("a.cho", &format!("{{key: {key}}}\n[Am]la [G]la\n"));
        assert!(text.contains("#Am"), "{key}: {text}");
    }
}

#[test]
fn a_chord_inside_a_word_joins_only_its_syllables() {
    let text = text_of("a.cho", "[G]Hal-[C]le[D]lu [G]love[C], oh\n");
    assert!(!text.contains("--") && !text.contains("love-") && text.contains("Hal-"), "{text}");
    assert!(text.contains("le-"), "{text}");
}

/// A score of two parts, `top`'s bars over `low`'s.
fn two_parts(top: &[&str], low: &[&str]) -> Vec<u8> {
    let part = |id: &str, bars: &[&str]| {
        let bars: String = bars
            .iter()
            .enumerate()
            .map(|(n, bar)| format!("<measure number=\"{}\">{bar}</measure>", n + 1))
            .collect();
        format!("<part id=\"{id}\">{bars}</part>")
    };
    format!(
        "<?xml version=\"1.0\"?><score-partwise><part-list><score-part id=\"P1\"><part-name>Flute</part-name></score-part>\
         <score-part id=\"P2\"><part-name>Piano</part-name></score-part></part-list>{}{}</score-partwise>",
        part("P1", top),
        part("P2", low)
    )
    .into_bytes()
}

const FOUR: &str = "<attributes><divisions>4</divisions></attributes>";

#[test]
fn marks_over_the_top_part_are_the_whole_scores() {
    let rest = quarter(16);
    let first = format!(
        "{FOUR}<direction><direction-type><rehearsal>Chorus</rehearsal></direction-type></direction>\
         <direction><direction-type><metronome><beat-unit>quarter</beat-unit><per-minute>132</per-minute></metronome>\
         </direction-type></direction>{rest}"
    );
    let last = format!("{rest}<direction><direction-type><words>D.S. al Coda</words></direction-type></direction>");
    let low = [format!("{FOUR}{}{rest}", over('C')), format!("{}{rest}", over('G'))];
    let done = imported("s.musicxml", &two_parts(&[&first, &last], &[&low[0], &low[1]]));
    assert_eq!(chords_of(&done.text), ["C", "G"], "{}", done.text);
    for kept in ["132bpm", "CH", "D.S. al Coda"] {
        assert!(done.text.contains(kept), "{kept}: {}", done.text);
    }
}

#[test]
fn a_to_coda_drawn_with_the_sign_is_a_to_coda() {
    let sign = |inside: &str, sound: &str| {
        let direction = format!("<direction><direction-type>{inside}</direction-type>{sound}</direction>");
        let done = from_bars(&[format!("{FOUR}{direction}{}{}", over('C'), quarter(16))]);
        let chart = keyflow_lang::text::chart::parse_chart(&done.text).unwrap();
        let bar = &chart.sections[0].measures()[0];
        let texts = bar.staff_text.iter().map(|text| text.text.as_str());
        texts.filter_map(chord_chart::chart::RoadSign::read).collect::<Vec<_>>()
    };
    use chord_chart::chart::RoadSign;
    assert_eq!(sign("<coda/>", "<sound tocoda=\"coda\"/>"), [RoadSign::ToCoda]);
    assert_eq!(sign("<words>To Coda</words><coda/>", ""), [RoadSign::ToCoda]);
    assert_eq!(sign("<words>To</words><coda/>", ""), [RoadSign::ToCoda]);
    assert_eq!(sign("<coda/>", "<sound coda=\"coda\"/>"), [RoadSign::Coda]);
    assert_eq!(sign("<segno/>", ""), [RoadSign::Segno]);
}

fn pitched(step: char, voice: u8, more: &str, length: u32) -> String {
    let (before, after) = if more == "<chord/>" { (more, "") } else { ("", more) };
    format!(
        "<note>{before}<pitch><step>{step}</step><octave>4</octave></pitch><duration>{length}</duration><voice>{voice}</voice>{after}</note>"
    )
}

#[test]
fn a_repeat_sign_on_the_left_hand_leaves_the_right_hand() {
    let sign = "<attributes><measure-style number=\"2\"><measure-repeat type=\"start\">1</measure-repeat></measure-style></attributes>";
    let done = from_bars(&[
        format!("{FOUR}{}{}", over('C'), pitched('E', 1, "", 16)),
        format!("{sign}{}", pitched('G', 1, "", 16)),
    ]);
    assert!(done.text.contains("G:4") && !done.text.contains('%'), "{}", done.text);
}

#[test]
fn a_chord_goes_on_in_its_own_voice() {
    let back = "<backup><duration>4</duration></backup>";
    let done = from_bars(&[format!(
        "{FOUR}{}{back}{}{}{}{}",
        pitched('C', 1, "", 4),
        pitched('E', 2, "", 4),
        pitched('G', 1, "", 4),
        pitched('B', 1, "<chord/>", 4),
        quarter(8)
    )]);
    assert!(done.text.contains("<G:4 B:4>"), "{}", done.text);
}

#[test]
fn a_tie_on_a_chords_second_note_holds() {
    let tied = |step: char, kind: &str| {
        format!(
            "<note><chord/><pitch><step>{step}</step><octave>4</octave></pitch><duration>16</duration><tie type=\"{kind}\"/><voice>1</voice></note>"
        )
    };
    let done = from_bars(&[
        format!("{FOUR}{}{}", pitched('C', 1, "", 16), tied('G', "start")),
        format!("{}{}", pitched('D', 1, "", 16), tied('G', "stop")),
    ]);
    assert!(done.text.contains('~'), "{}", done.text);
}

#[test]
fn hits_with_no_chord_keep_their_rhythm() {
    let hit = |length: u32| format!("<note><unpitched/><duration>{length}</duration><voice>1</voice></note>");
    let done = from_bars(&[
        format!("{FOUR}{}{}{}{}", hit(4), hit(2), hit(2), hit(8)),
        format!("{}{}", over('C'), quarter(16)),
    ]);
    assert!(done.text.contains("m{ /4 /8 /8 /2 }"), "{}", done.text);
}

#[test]
fn a_meter_of_two_units_is_their_sum() {
    let time = "<attributes><divisions>4</divisions><time><beats>3</beats><beat-type>4</beat-type><beats>2</beats><beat-type>8</beat-type></time></attributes>";
    let done = from_bars(&[format!("{time}{}{}", over('C'), quarter(16)), String::new()]);
    assert!(done.text.contains("8/8") && !done.text.contains("5/4"), "{}", done.text);
}

#[test]
fn what_is_commented_out_stays_out() {
    let text = text_of("a.cho", "{key: C}\n#{soc}\n# {key: A}\n[C]a [G]b\n");
    assert_eq!(chords_of(&text), ["C", "G"], "{text}");
    assert!(!text.contains("CH") && !text.contains("#A"), "{text}");
}

#[test]
fn letters_in_brackets_over_a_chord_sheet_leave_it_one() {
    let text = text_of("a.txt", "Form: [A] [B] [A]\n\nVerse\nG   C\nla  la\n");
    assert!(
        chords("a.txt", "Form: [A] [B] [A]\n\nVerse\nG   C\nla  la\n").ends_with("G | C"),
        "{text}"
    );
}

#[test]
fn a_heading_in_a_comment_ends_an_unended_tab() {
    let text = text_of("a.cho", "{sot}\ne|--0--|\n{c: Chorus}\n[G]Sing\n");
    assert_eq!(chords_of(&text), ["G"], "{text}");
    let text = text_of("a.cho", "{sot}\n{c: Intro}\ne|--3--|\n{eot}\n{cb}\n[G]Sing\n");
    assert_eq!(chords_of(&text), ["G"], "{text}");
    assert!(!text.contains("--3--") && !text.contains("\"\""), "{text}");
}

#[test]
fn a_chord_whose_first_note_is_the_left_hands_is_on_its_beat() {
    let done = from_bars(&[format!(
        "{FOUR}{}{}{}{}",
        pitched('C', 1, "", 4),
        pitched('E', 1, "<staff>2</staff>", 4),
        pitched('G', 1, "<chord/>", 4),
        quarter(8)
    )]);
    assert!(done.text.contains("C:44 G:44"), "{}", done.text);
}

#[test]
fn a_repeat_round_part_of_a_line_repeats_that_part() {
    let sheet = |line: &str| chords("a.txt", &format!("[Verse]\n{line}\n"));
    assert_eq!(sheet("|: G | D :| Em | C |"), "G | D | G | D | Em | C");
    assert_eq!(sheet("|: G | D :|: Em | C :|"), "G | D | G | D | Em | C | Em | C");
    assert_eq!(sheet("G | D |: Em :| x3 C |"), "G | D | Em | Em | Em | C");
    assert_eq!(sheet("|: G | D :| x2"), "G | D | G | D");
    assert_eq!(sheet("|: G :| Em | x2"), "G | G | Em | G | G | Em");
    assert_eq!(sheet("|: G x3 :| Em |"), "G | G | G | Em");
    let text = text_of("a.txt", "[Verse]\nC |: % | D :| Em |\n");
    assert_eq!(bars_of(&text), [6], "{text}");
    assert_eq!(text.matches('D').count(), 2, "{text}");
}

#[test]
fn chords_in_brackets_are_chords() {
    assert_eq!(chords("a.txt", "[Verse]\nC  (F G)  C\n"), "C | F | G | C");
    let text = text_of("a.txt", "[Verse]\nC  (hold)  C\n");
    assert!(text.contains("\"hold\""), "{text}");
}

#[test]
fn a_key_and_a_tempo_later_on_start_where_they_are() {
    let text = text_of("a.txt", "Key: G\nTempo: 80\n\n[Verse]\nG C\n\n[Chorus]\nKey: A\nTempo: 120\nA D\n");
    assert!(text.contains("#G 80bpm"), "{text}");
    let chorus = &text[text.find("CH 2").expect("a chorus")..];
    assert!(chorus.contains("#A") && chorus.contains("->120bpm"), "{text}");
    assert_eq!(chords_of(&text), ["G", "C", "A", "D"], "{text}");
    let text = text_of("a.cho", "[C]a [F]b\n{key: D}\n{tempo: 140}\n[D]c [G]d\n");
    let (first, rest) = text.split_once("F").expect("the first line");
    assert!(
        !first.contains("#D") && !first.contains("140") && rest.contains("#D") && rest.contains("->140bpm"),
        "{text}"
    );
}

#[test]
fn a_key_that_isnt_a_change_isnt_one() {
    let text = text_of("a.txt", "Key: G\n[Verse]\nG C\n\nOriginal key: Bb\n[Chorus]\nG D\n");
    assert!(text.contains("#G") && !text.contains("Bb"), "{text}");
    let text = text_of("a.txt", "Key: G\nG D Em C\nKey: A\nA E\n");
    assert!(text.contains("#G") && text.contains("#A"), "{text}");
    let text = text_of("a.cho", "[G]a [C]b\n{key: G}\n");
    assert!(text.lines().nth(1).is_some_and(|head| head.contains("#G")), "{text}");
    let done = imported("a.cho", b"{soc}\n[G]Sing [D]it\n{eoc}\n{chorus}\n{c: D.S. al Fine}\n");
    assert!(
        !done.text.contains("D.S.") && done.losses.join(" ").contains("D.S. al Fine"),
        "{} {:?}",
        done.text,
        done.losses
    );
}

#[test]
fn a_jump_after_the_last_section_is_kept() {
    let text = text_of("a.cho", "{soc}\n[G]Sing [D]it\n{eoc}\n{c: D.S. al Fine}\n");
    assert!(text.contains("D.S. al Fine"), "{text}");
    assert_eq!(chords_of(&text), ["G", "D"], "{text}");
}

#[test]
fn a_tempo_at_the_end_of_a_bar_is_the_next_ones() {
    let bar = |step: &str, after: &str| {
        format!(
            "<harmony><root><root-step>{step}</root-step></root><kind>major</kind></harmony><note><rest measure=\"yes\"/><duration>16</duration></note>{after}"
        )
    };
    let first = bar("C", "<sound tempo=\"80\"/>");
    let done = imported("late.musicxml", &score(&[&first, &bar("D", "")]));
    let (before, after) = done.text.split_once("->80bpm").unwrap_or_else(|| panic!("{}", done.text));
    assert!(before.contains('C') && after.contains('D') && !after.contains('C'), "{}", done.text);
}

// ---- Lines of chords with other things in them ----

#[test]
fn a_word_between_bar_lines_loses_no_chord() {
    let text = text_of("a.txt", "[Verse]\n| Am | F |\n|1. Em  C |\n| G | D | 4 times\n");
    assert_eq!(chords_of(&text), ["Am", "F", "Em C", "G", "D"], "{text}");
    for head in ["", "[Intro]\n"] {
        let text = text_of("a.txt", &format!("{head}3/4 | Am | F |\n| C | G |\n"));
        assert_eq!(chords_of(&text), ["Am", "F", "C", "G"], "{text}");
        assert!(text.contains("3/4") && !text.contains("4/4") && bars_of(&text) == [4], "{text}");
    }
    let text = text_of("a.txt", "[Verse]\n| Am | F | x 2 times\n");
    assert_eq!(chords_of(&text), ["Am", "F", "Am", "F"], "{text}");
}

#[test]
fn a_bass_alone_is_the_chord_before_over_it() {
    assert_eq!(chords("a.txt", "[Verse]\nC  /B  Am  /G\nla la la la\n"), "C | C/B | Am | Am/G");
}

#[test]
fn a_riff_with_its_chords_is_a_section_and_words_are_not() {
    let text = text_of("a.txt", "[Verse]\nC  F\nla la\n\nRiff 1: Am G\n");
    assert_eq!(chords_of(&text), ["C", "F", "Am", "G"], "{text}");
    assert_eq!(bars_of(&text), [2, 2], "{text}");
    let text = text_of("a.txt", "[Verse]\nC  F\nBreak it down: A\n");
    assert_eq!(chords_of(&text), ["C", "F"], "{text}");
}

#[test]
fn a_note_left_to_ring_is_not_tied_to_the_next() {
    let note = |more: &str| {
        format!(
            "<note><pitch><step>C</step><octave>5</octave></pitch><duration>8</duration><type>half</type><notations>{more}</notations></note>"
        )
    };
    let chord = "<harmony><root><root-step>C</root-step></root><kind>major</kind></harmony>";
    let bar = format!("{chord}{}{}", note("<tied type=\"let-ring\"/>"), note(""));
    let text = imported("ring.musicxml", &score(&[&bar])).text;
    assert!(text.contains("-lv") && !text.contains('~'), "{text}");
}
