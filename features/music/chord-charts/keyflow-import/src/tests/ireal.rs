//! iReal Pro songs: the exported page (its music scrambled), and links in the clear.

use chord_chart::chart::RepeatMark;

use super::*;

/// A link in the clear, as iReal Pro's own description of them has it.
fn typed(music: &str) -> String {
    format!("irealbook://Paper Road=Quill Ada=Bossa Nova=D-=n={music}")
}

fn song(music: &str) -> Imported {
    imported("road.irealb", typed(music).as_bytes())
}

#[test]
fn an_exported_page_is_its_first_song() {
    let done = imported("Made-up Tunes.html", STREET.as_bytes());
    assert_eq!((done.format, done.title.as_str()), (Format::IReal, "Lantern Street"));
    assert!(
        done.text.starts_with("Lantern Street - Mara Quill\nbEb 132bpm 4/4\n"),
        "{}",
        done.text
    );
    assert_eq!(bars_of(&done.text), [10, 4, 9], "{}", done.text);
    for kept in [
        "[A] 10\n|: \"Medium Swing\" Cmaj7 ////\nAm7 // D7b9 //  Dm7  G7sus4 // G7 //\n",
        "[1:4] Cmaj7 ////\n%  Dm7\nG7 //// :|\n",
        "[2:2] C6 ////\n^\"N.C.\" r1\n",
        "[B] 4\nT3/4\nFm7  Bb7 // Eb /\n^\"Segno\" Abmaj7 ///\n^\"To Coda\" \"Softly\" Abmaj7/G // Fm7 /\n",
        "[C] 9\nT4/4\nDm7  G7  C7  F7\nC7  F7\n^\"D.C. al Coda\" G7 ////\n^\"Coda\" Cmaj7 ////\nC6 //// \\fermata\n",
    ] {
        assert!(done.text.contains(kept), "{kept}is in\n{}", done.text);
    }
}

#[test]
fn what_an_exported_page_loses_is_said() {
    let losses = imported("Made-up Tunes.html", STREET.as_bytes()).losses;
    let said = losses.join("\n");
    for expected in [
        "Only the first song of the playlist “Made-up Tunes” is brought over: 2 other songs not (“The Glass Kite”, “Third Lantern”)",
        "1 alternate chord over the chords (Db7)",
        "The backing style, “Jazz-Medium Swing”",
        "goes round it (3)",
    ] {
        assert!(said.contains(expected), "{expected:?} is said:\n{said}");
    }
    assert_eq!(losses.len(), 4, "and nothing else is:\n{said}");
}

#[test]
fn a_link_in_the_clear_comes_in_too() {
    let link = typed("T44[*AD-7   |G7   |*BC^7 A7 |D-7   Z")
        .replace(' ', "%20")
        .replace('^', "%5E");
    let done = imported("road.irealb", link.as_bytes());
    assert_eq!(done.title, "Paper Road");
    assert!(done.text.contains("\n#Dm 4/4\n"), "{}", done.text);
    assert_eq!(bars_of(&done.text), [2, 2]);
    assert!(done.text.contains("Cmaj7 // A7 //"), "{}", done.text);
    assert!(done.losses.is_empty(), "{:?}", done.losses);
}

#[test]
fn links_in_the_clear_run_one_after_another() {
    let two = format!("{}={}", typed("[*AD-7   Z"), "Road Two=Quill Ada=Swing=C=n=[C   Z");
    let done = imported("road.irealb", two.as_bytes());
    assert_eq!(bars_of(&done.text), [1]);
    assert!(done.losses.iter().any(|said| said.contains("“Road Two”")), "{:?}", done.losses);
}

#[test]
fn a_repeat_over_two_sections_is_written_out() {
    let done = song("{*AT44D-7   |G7   |*BC^7   |N1A7   }|N2C6   ][*CD-7   Z");
    // A and B with their first ending, A and B with their second, C.
    assert_eq!(bars_of(&done.text), [2, 2, 2, 2, 1], "{}", done.text);
    assert!(!done.text.contains("|:"), "{}", done.text);
    assert!(
        done.text.contains("[B] 2\nCmaj7  A7\n") && done.text.contains("[B] 2\nCmaj7  C6\n"),
        "{}",
        done.text
    );
    assert!(done.losses.iter().any(|said| said.contains("written out")), "{:?}", done.losses);
}

#[test]
fn a_repeat_says_how_often() {
    let done = song("{*AT44D-7   |<3x>G7   }[*BC^7   Z");
    assert_eq!(bars_of(&done.text), [2, 1]);
    assert_eq!(chords_of(&done.text), ["Dm7", "G7", "Cmaj7"], "{}", done.text);
    let chart = keyflow_lang::text::chart::parse_chart(&done.text).expect("it reads");
    let bars = chart.sections[0].measures();
    assert_eq!(
        (bars[0].start_repeat, bars[1].end_repeat, bars[1].repeat_count),
        (RepeatMark::Forward, RepeatMark::Backward, 3),
        "{}",
        done.text
    );
}

#[test]
fn a_bar_holds_the_chord_before_where_it_names_none() {
    let done = song("[*AT44D-7   |    |ppG7 |C7ppF7Z");
    assert_eq!(chords_of(&done.text), ["Dm7", "Dm7", "Dm7 G7", "C7 F7"], "{}", done.text);
    assert!(done.text.contains("Dm7 // G7 //  C7 /// F7 /"), "{}", done.text);
}

#[test]
fn a_two_bar_repeat_drawn_alone_is_two_bars() {
    let done = song("[*AT44D-7   |G7   | r|C^7   Z");
    assert_eq!(chords_of(&done.text), ["Dm7", "G7", "Dm7", "G7", "Cmaj7"], "{}", done.text);
}

#[test]
fn a_chord_that_does_not_read_keeps_what_does() {
    let done = song("[*AT44C*wild*   |D-7   Z");
    assert_eq!(bars_of(&done.text), [2], "{}", done.text);
    assert!(done.losses.iter().any(|said| said.contains("is written “C”")), "{:?}", done.losses);
}

#[test]
fn a_page_with_no_song_or_a_cut_link_is_refused() {
    for (text, said) in [
        ("<html><body>hello</body></html>", "no iReal Pro song"),
        ("irealb://Only%20a%20Title=Someone", "cut short"),
        ("irealbook://Title=Someone=Swing=C=n", "cut short"),
        ("irealbook://Title=Someone=Swing=C=n=[T44   |   Z", "no chords"),
    ] {
        let Refused::DoesNotRead { format, why } = refused("x.html", text.as_bytes()) else {
            panic!("not DoesNotRead")
        };
        assert_eq!(format, Format::IReal);
        assert!(why.contains(said), "{text}: {why}");
    }
}

#[test]
fn music_with_no_end_does_not_panic() {
    for music in [
        "C|".repeat(200_000),
        "{*A".repeat(50_000),
        "{C|*BC}".repeat(5_000),
        "N1C}".repeat(50_000),
        "r|".repeat(50_000),
        "C,".repeat(100_000),
        "T00T99T9*<(".to_owned(),
        "W/CW*é*Cé^".to_owned(),
        "<*éé>C*".to_owned(),
    ] {
        let _ = import("x.irealb", typed(&music).as_bytes());
    }
}
