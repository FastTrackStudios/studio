//! What each part draws, and which presses are its own.

use dioxus::prelude::*;

use crate::press::{Focus, presses};
use crate::*;

fn drawn(app: fn() -> Element) -> String {
    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

#[test]
fn keys_press_a_part_only_when_the_keyboard_went_to_it() {
    let clicked = Focus::Pressed.arrived();
    let tabbed = Focus::Away.arrived();
    assert!(!presses(clicked, " "), "after a click, Space is still the window's");
    assert!(presses(tabbed, " ") && presses(tabbed, "Enter"));
    assert!(!presses(tabbed, "s"), "any other key is the window's");
}

#[test]
fn a_button_says_what_its_for_and_that_its_off() {
    let html = drawn(|| {
        rsx! {
            Button { tone: Tone::Main, onpress: |()| {}, "Store" }
            Button { bar: true, disabled: true, onpress: |()| {}, "data-mark": "recall", "Recall" }
        }
    });
    assert!(html.contains("fts-w-button main"), "{html}");
    assert!(html.contains("fts-w-button bar off"), "{html}");
    assert!(html.contains("data-mark=\"recall\""), "its own attributes are kept: {html}");
}

#[test]
fn choices_light_the_ones_chosen() {
    let html = drawn(|| {
        rsx! { Choices { mark: "part", names: vec!["Levels".to_owned(), "Pan".to_owned()], lit: vec![1], onpick: |_| {} } }
    });
    let pan = html.find("data-choice=\"part-Pan\"").expect("found by name");
    assert_eq!(html.matches("fts-w-choice lit").count(), 1, "{html}");
    assert!(html.find("fts-w-choice lit").is_some_and(|lit| lit.abs_diff(pan) < 160), "{html}");
}

#[test]
fn a_dialog_has_its_title_its_close_and_what_it_holds() {
    let html = drawn(|| {
        rsx! { Dialog { title: "Master loudness", onclose: |()| {}, "data-loudness": "", "Measuring" } }
    });
    for part in [
        "Master loudness",
        "aria-label=\"Close\"",
        "data-loudness",
        "Measuring",
        "fts-w-shade",
    ] {
        assert!(html.contains(part), "{part}: {html}");
    }
}

/// The colours a window draws with itself are the sheet's.
#[test]
fn the_sheet_and_the_named_colours_are_one_set() {
    let sheet = include_str!("window_parts.css");
    for colour in [
        look::GROUND,
        look::CARD,
        look::RAISED,
        look::HOVER,
        look::LINE,
        look::TEXT,
        look::SECOND,
        look::LIT,
        look::WARN,
    ] {
        assert!(sheet.contains(colour), "{colour}");
    }
    assert!(!sheet.contains("sans-serif"), "the window's own font");
}

#[test]
fn a_filter_keeps_what_has_every_word_somewhere() {
    let said = ["Kick In", "Drums"];
    assert!(matches("", &said) && matches("  ", &said));
    assert!(matches("kick drum", &said), "words in different columns");
    assert!(!matches("kick bass", &said));
    assert_eq!(counted(12, 12, "tracks"), "12 tracks");
    assert_eq!(counted(3, 12, "tracks"), "3 of 12 tracks");
}

#[test]
fn a_lists_head_and_rows_say_what_they_hold() {
    let html = drawn(|| {
        rsx! {
            ListHead { title: "Markers", mark: "marks", hint: "Find", words: "ver", onwords: |_| {}, count: counted(1, 4, "marks"), "Which" }
            ListRow { picked: true, look: "mark", "data-mark-row": "3", onpress: |_| {}, "Verse" }
        }
    });
    assert!(
        html.contains("data-list-filter=\"marks\"") && html.contains("1 of 4 marks"),
        "{html}"
    );
    assert!(
        html.contains("fts-w-line mark picked") && html.contains("data-mark-row=\"3\""),
        "{html}"
    );
}
