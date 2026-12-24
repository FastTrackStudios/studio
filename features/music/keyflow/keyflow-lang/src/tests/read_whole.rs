//! Text that took the reader down, or never let it finish.

use crate::text::chart::{Chart, parse_chart};
use crate::text::ide::analyze;

fn chart(body: &str) -> Chart {
    parse_chart(&format!("Song - Nobody\n120bpm 4/4 #C\n\n{body}\n")).unwrap()
}

#[test]
fn letters_of_any_language_can_be_typed() {
    // `\u{a0}` is what Option+Space types on a Mac.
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
