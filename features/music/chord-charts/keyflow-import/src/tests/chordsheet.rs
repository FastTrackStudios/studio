//! Chord sheets, as chord sites print them.

use super::*;

#[test]
fn a_chord_sheet_becomes_sections_of_bars_with_the_words_on_a_lyric_lane() {
    let done = imported("paper-harbor.txt", SHEET.as_bytes());
    assert_eq!((done.format, done.title.as_str()), (Format::ChordSheet, "Paper Harbor"));
    assert!(
        done.text.starts_with("Paper Harbor - The Fixture Band\n#G 96bpm 4/4\n"),
        "{}",
        done.text
    );
    // The intro's two bars twice; the chorus's second line twice; the chorus again.
    assert_eq!(bars_of(&done.text), [4, 7, 6, 2, 6, 2], "{}", done.text);
    for kept in [
        "IN 4\n\"Capo 2\" G // D/F# // Em7 // C // G // D/F# // Em7 // C //\n",
        "VS 7\nG D/F# Em7 Cadd9 G D \"hold\" G\n",
        "CH 6\nC G C D C D\n",
        "OUT 2\nr1 G\n",
        "Paper",
        "Harbor,",
        "carry",
    ] {
        assert!(done.text.contains(kept), "{kept:?} is in\n{}", done.text);
    }
    assert_eq!(done.text.matches("[lyrics lrc]").count(), 3, "{}", done.text);
    assert_eq!(done.notes.len(), 1, "{:?}", done.notes);
}

#[test]
fn what_a_chord_sheet_loses_is_said() {
    let losses = imported("paper-harbor.txt", SHEET.as_bytes()).losses;
    let said = losses.join("\n");
    assert!(said.contains("1 block of guitar tablature (2 lines)"), "{said}");
    assert!(said.contains("“Tuning: made up”"), "{said}");
    assert_eq!(losses.len(), 2, "{said}");
}

#[test]
fn a_word_is_in_the_bar_of_the_chord_over_it() {
    let done = imported("a.txt", "Verse\nC       G\nSailing home\n".as_bytes());
    assert!(done.text.contains("@1 Sailing @2 home"), "{}", done.text);
}

#[test]
fn a_heading_may_have_its_chords_beside_it_and_say_how_often() {
    let done = imported("a.txt", "Intro: C G\n\nChorus x2\nF  G\n\nBridge:\nAm\n".as_bytes());
    assert_eq!(bars_of(&done.text), [2, 2, 2, 1], "{}", done.text);
    assert_eq!(done.text.matches("CH 2").count(), 2, "{}", done.text);
}

#[test]
fn bar_lines_are_the_charts_bars() {
    let done = imported("a.txt", "Time: 3/4\n\n[Verse]\n| C | F  G | % |\n|: Am / G | D :| x3\n".as_bytes());
    assert!(done.text.contains("\n3/4\n"), "{}", done.text);
    assert_eq!(bars_of(&done.text), [9], "{}", done.text);
    assert!(done.text.contains("C F // G / F // G / Am // G / D"), "{}", done.text);
    assert!(done.notes.is_empty(), "its bars are its own: {:?}", done.notes);
}

#[test]
fn a_sheet_from_an_old_program_reads() {
    let done = imported("old.txt", b"Caf\xe9 Song\n\nVerse\nC   G\nDon\x92t go\n");
    assert_eq!(done.title, "Café Song");
    assert!(done.text.contains("Don't"), "{}", done.text);
}

#[test]
fn a_sheet_with_no_headings_is_one_verse_and_says_so() {
    let done = imported("a.txt", "C  G\nla la\n\nF  G\nla la\n".as_bytes());
    assert_eq!(done.title, "a");
    assert_eq!(bars_of(&done.text), [4]);
    assert!(
        done.notes.iter().any(|note| note.contains("no section headings")),
        "{:?}",
        done.notes
    );
}

#[test]
fn text_with_no_chords_is_refused() {
    for text in ["Dear diary,\ntoday it rained.\n", "[Verse]\n\n[Chorus]\n", "e|--1--2--|\n"] {
        let Refused::DoesNotRead { format, why } = refused("a.txt", text.as_bytes()) else {
            panic!("not DoesNotRead")
        };
        assert_eq!(format, Format::ChordSheet);
        assert!(why.contains("no chords"), "{why}");
    }
    assert_eq!(refused("a.txt", &[0, 1, 2, 3]), Refused::NotText);
    assert_eq!(refused("a.txt", &[0xFF, 0x01, 0xE9]), Refused::NotText);
}

#[test]
fn a_sheet_with_no_end_does_not_panic() {
    for text in [
        "C G Am F x16\n".repeat(50_000),
        "[Chorus] x16\n".repeat(50_000),
        "| C ".repeat(100_000),
        "|:".repeat(100_000),
        "(".repeat(100_000),
        "\tC\tG\nla\tla\n".repeat(5_000),
        "Key:\nTempo:\nCapo\nTime:\nCapo é\nKEY: İ\nC\n".to_owned(),
    ] {
        let _ = import("x.txt", text.as_bytes());
    }
}

#[test]
fn a_capo_is_read_however_it_is_said() {
    let sheet = |head: &str| {
        imported(
            "made-up.txt",
            format!("Made Up\n{head}\n\n[Verse]\nG D Em C\nG D Em C\n").as_bytes(),
        )
    };
    for (head, cue) in [
        ("Capo: III", "\"Capo 3\""),
        ("Capo: 2nd fret", "\"Capo 2nd fret\""),
        ("Key: G (capo 2)", "\"Capo 2\""),
        ("Capo 2\nCapo 4", "\"Capo 2\""),
    ] {
        let done = sheet(head);
        assert!(done.text.contains(cue), "{head}: {}", done.text);
        assert_eq!(done.title, "Made Up", "{head}");
    }
    for head in ["Capo: 99", "Capo: -1", "Capo 2\nCapo 4"] {
        assert!(sheet(head).losses.join("\n").contains("apo"), "{head}: said");
    }
    let none = sheet("Capo: None");
    assert!(
        !none.text.contains("apo") && none.losses.is_empty(),
        "{} {:?}",
        none.text,
        none.losses
    );
}
