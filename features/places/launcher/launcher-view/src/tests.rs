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

#[test]
fn every_setlist_tab_has_its_own_icon_and_lights_is_the_stages() {
    use launcher_model::navigation::{More, Opened, Tab};
    let tabs = Opened::Setlist(setlist::SetlistId("s".into())).tabs();
    let icons: Vec<String> = tabs.iter().map(|tab| format!("{:?}", crate::chrome::tab_icon(*tab))).collect();
    let mut distinct = icons.clone();
    distinct.sort();
    distinct.dedup();
    assert_eq!(distinct.len(), tabs.len(), "{icons:?}");
    assert_eq!(
        format!("{:?}", crate::chrome::tab_icon(Tab::Lights)),
        format!("{:?}", crate::chrome::more_icon(More::LightingVisualizer)),
        "the 3D stage's, as More's visualizer has it"
    );
}
