//! A phone linked to a lights machine: the strip says how the link stands,
//! and it and Home open the sheet that picks the machine.

use crate::integration::touch::{open, press};

/// The output's words on the strip, and its state.
fn output(words: &str) -> (Vec<String>, String) {
    let (window, _) = open(words);
    let tree = window.tree();
    let cell = tree
        .elements
        .iter()
        .find(|e| e.attr("data-strip-press") == Some("output"))
        .expect("the output on the strip");
    let (x, y, w, h) = cell.rect;
    let inside = tree
        .elements
        .iter()
        .filter(|e| e.rect.0 >= x && e.rect.1 >= y && e.rect.0 + e.rect.2 <= x + w && e.rect.1 + e.rect.3 <= y + h);
    (
        inside
            .map(|e| e.text.replace('\u{a0}', " "))
            .filter(|text| !text.is_empty())
            .collect(),
        cell.attr("data-output").unwrap_or_default().to_owned(),
    )
}

#[test]
fn the_strip_says_the_lights_machines_link_not_this_phones_output() {
    for (words, said, class) in [
        ("link=up", "LINKED", "live"),
        ("link=waiting", "LINKING", "off"),
        ("link=late", "NO LINK", "fault"),
        ("link=lost", "NO LINK", "fault"),
        ("link=here", "OUTPUT", "live"),
        ("", "OUTPUT", "live"),
    ] {
        let (text, shown) = output(words);
        assert!(text.iter().any(|text| text == said) && shown == class, "{words}: {text:?} {shown}");
    }
}

#[test]
fn the_link_is_opened_from_the_strip_and_from_home() {
    let (mut window, asked) = open("link=lost");
    let at = window.middle("[data-strip-press=output]").expect("the output");
    press(&mut window, at, 1000.0);
    assert_eq!(*asked.borrow(), ["LinkSheet"]);
    for words in ["home,link=here", "home,link=up"] {
        let (mut window, asked) = open(words);
        let at = window.middle("[data-ignition-link]").expect("the lights machine on Home");
        press(&mut window, at, 1000.0);
        assert_eq!(*asked.borrow(), ["LinkSheet"], "{words}");
    }
    let (window, _) = open("home");
    assert!(window.find("[data-ignition-link]").is_none(), "nothing to link, no row");
}
