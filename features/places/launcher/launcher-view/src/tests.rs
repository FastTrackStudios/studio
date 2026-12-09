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
fn every_tab_of_a_set_has_its_own_icon_and_ignition_is_the_stages() {
    use launcher_model::navigation::{More, Tab, TabSet};
    for set in [TabSet::Overview, TabSet::Session, TabSet::Signal, TabSet::Ignition] {
        for cued in [false, true] {
            let icons: Vec<String> = set.tabs(cued).iter().map(|tab| format!("{:?}", crate::chrome::tab_icon(*tab))).collect();
            let mut distinct = icons.clone();
            distinct.sort();
            distinct.dedup();
            assert_eq!(distinct.len(), icons.len(), "{set:?}: {icons:?}");
        }
    }
    assert_eq!(
        format!("{:?}", crate::chrome::tab_icon(Tab::Ignition)),
        format!("{:?}", crate::chrome::more_icon(More::LightingVisualizer)),
        "the 3D stage's, as More's visualizer has it"
    );
}

#[test]
fn each_sets_main_tab_is_drawn_in_its_colour_and_overview_as_it_is() {
    use launcher_model::navigation::Tab;
    assert_eq!(crate::chrome::lead_class(Tab::Overview), "tab fav");
    assert_eq!(crate::chrome::lead_class(Tab::Session), "tab fav lead blue");
    assert_eq!(crate::chrome::lead_class(Tab::Signal), "tab fav lead green");
    assert_eq!(crate::chrome::lead_class(Tab::Ignition), "tab fav lead orange");
    assert_eq!(crate::chrome::lead_class(Tab::Mixer), "tab fav", "only the main tab");
}

#[test]
fn a_drag_across_the_pill_swipes_a_set_and_a_short_one_doesnt() {
    use crate::chrome::{SWIPE, swipe_by};
    assert_eq!(swipe_by(-SWIPE), 1, "left: the next");
    assert_eq!(swipe_by(SWIPE + 1.0), -1, "right: the one before");
    assert_eq!(swipe_by(-10.0), 0);
}

#[test]
fn ignitions_main_tab_says_where_the_lights_go() {
    use crate::pages::lights::{OUTPUTS, sections};
    use launcher_model::navigation::Tab;
    assert_eq!(sections(Tab::Ignition).first(), Some(&"Output"));
    assert_eq!(OUTPUTS.iter().filter(|(_, works)| *works).map(|(name, _)| *name).collect::<Vec<_>>(), ["Preview only"]);
    for tab in [Tab::Looks, Tab::LightFx, Tab::Rig, Tab::Cues] {
        assert!(!sections(tab).is_empty(), "{tab:?}");
    }
}

#[test]
fn the_lights_feed_is_16_9_across_the_panel() {
    assert_eq!(crate::feed_height(402.0), 226.0, "a phone's 402 pt");
    assert_eq!(crate::feed_height(1280.0), 720.0);
    assert_eq!(crate::FEED_ASPECT, (16, 9));
}

#[test]
fn a_press_on_the_feed_shows_the_visualizers_settings_and_another_hides_them() {
    use crate::pages::lights::{SETTINGS, settings_after_press};
    assert!(settings_after_press(false));
    assert!(!settings_after_press(true));
    let names: Vec<&str> = SETTINGS.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, ["View", "Quality", "Haze", "Settings"]);
}
