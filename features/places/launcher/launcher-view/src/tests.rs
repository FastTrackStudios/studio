use crate::pages::detail::section_hue;
use crate::{PHONE_WIDTH, count_words, page_width, songs_words};

#[test]
fn songs_are_counted_in_words() {
    assert_eq!(songs_words(0), "0 songs");
    assert_eq!(songs_words(1), "1 song");
    assert_eq!(songs_words(12), "12 songs");
    assert_eq!(count_words(1, "rig", "rigs"), "1 rig");
}

#[test]
fn a_chart_is_a_phone_wide_or_the_page_beside_the_sidebar() {
    assert_eq!(page_width(390.0), 390.0, "a phone's chart is the page edge to edge");
    assert!(page_width(PHONE_WIDTH + 1.0) < PHONE_WIDTH);
    assert_eq!(page_width(4000.0), 1000.0, "a sheet of paper: never wider than one reads");
}

#[test]
fn a_sections_colour_is_its_kinds() {
    assert_eq!(section_hue("Verse 1"), section_hue("Verse 2"));
    assert_ne!(section_hue("Verse"), section_hue("Chorus"));
}
