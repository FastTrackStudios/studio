//! Text pasted: told by what it looks like.

use super::*;

#[test]
fn pasted_text_is_read_as_what_it_is() {
    for (text, format) in [
        (STREET, Format::IReal),
        ("irealbook://A=B=Swing=C=n=[C   Z", Format::IReal),
        (SHEET, Format::ChordSheet),
        (LANTERN, Format::ChordPro),
        (PLAIN, Format::ChordPro),
        ("La [G]la la [C]la", Format::ChordPro),
        (STEADY, Format::Keyflow),
        (HARBOR, Format::Keyflow),
        ("[Verse]\nG  C\nla la", Format::ChordSheet),
        ("96bpm\n[Verse]\nG  C\nla la", Format::ChordSheet),
    ] {
        let done = import_text(text).unwrap_or_else(|why| panic!("{why}:\n{text}"));
        assert_eq!(done.format, format, "{text}");
    }
    let score = std::str::from_utf8(PAPER).expect("it is text");
    assert_eq!(import_text(score).expect("it reads").format, Format::MusicXml);
}

#[test]
fn a_sheet_with_a_charts_header_keeps_it() {
    let done = import_text("Paper Tide\n#Em 96 bpm 3/4\n\n[Verse]\nG  C\nla la").expect("it reads");
    assert_eq!((done.format, done.title.as_str()), (Format::ChordSheet, "Paper Tide"));
    assert!(done.text.starts_with("Paper Tide\n#Em 96bpm 3/4\n"), "{}", done.text);
    assert_eq!(chords_of(&done.text), ["G", "C"], "{}", done.text);
}

#[test]
fn a_pasted_song_with_no_title_has_a_name() {
    assert_eq!(import_text("G  C\nla la").expect("it reads").title, "Imported chart");
}

#[test]
fn a_file_saved_as_plain_text_is_read_as_what_it_is() {
    assert_eq!(imported("song.txt", LANTERN.as_bytes()).format, Format::ChordPro);
    assert_eq!(imported("song.txt", STEADY.as_bytes()).format, Format::Keyflow);
}

#[test]
fn nothing_and_nonsense_are_refused() {
    assert_eq!(import_text("  \n "), Err(Refused::Empty));
    assert!(matches!(import_text("just words"), Err(Refused::DoesNotRead { .. })));
    assert!(matches!(import_text(&"C ".repeat(3_000_000)), Err(Refused::TooBig { .. })));
}
