//! What a row and the panel's top show: a plug-in's whole name when it's
//! pointed at, which track its + adds to, and no chips or link with nothing
//! to filter or follow.

use std::rc::Rc;

use crate::{Browser, Item, Kind, Libraries, Library, Source};
use dioxus::prelude::*;

/// One plug-in with a version, added to `0` (the track selected).
struct Plugins(Option<&'static str>);

impl Library for Plugins {
    fn sources(&self) -> Vec<Source> {
        vec![Source {
            id: "plugins".into(),
            name: "Plug-ins".into(),
            kind: Kind::Plugin,
            group: 0,
        }]
    }

    fn items(&self, _: &str, _: &[String]) -> Vec<Item> {
        vec![Item {
            id: "tester".into(),
            name: "Tester".into(),
            kind: Kind::Plugin,
            tip: "Tester · A maker · CLAP".into(),
            tags: vec!["A maker".into()],
            opens: true,
            adds: true,
            ..Item::default()
        }]
    }

    fn load(&self, _: &str, _: &[String], _: &Item) {}

    fn adds_to(&self) -> Option<String> {
        self.0.map(str::to_owned)
    }
}

#[derive(Clone, Copy)]
struct Shown {
    track: Option<&'static str>,
    follows: bool,
}

#[component]
fn Window() -> Element {
    let shown: Shown = use_context();
    use_context_provider(|| Libraries(Rc::new(Plugins(shown.track))));
    rsx! { Browser { follows: shown.follows } }
}

fn html(track: Option<&'static str>, follows: bool) -> String {
    let mut dom = VirtualDom::new(Window).with_root_context(Shown { track, follows });
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

#[test]
fn a_plugins_row_says_its_whole_name_and_which_track_it_adds_to() {
    let html_of = html(Some("Drums"), true);
    assert!(html_of.contains(r#"title="Tester · A maker · CLAP""#), "{html_of}");
    assert!(html_of.contains(r#"title="Add to Drums""#), "{html_of}");
    assert!(html_of.contains(r#"data-browser-open="Tester""#), "an arrow to its versions");
    let none = html(None, true);
    assert!(
        none.contains(r#"title="No track selected""#) && none.contains("opacity:0.4"),
        "dim: {none}"
    );
}

#[test]
fn no_chips_until_somethings_searched_for() {
    assert!(!html(None, true).contains("data-browser-chip"));
}

#[test]
fn the_link_is_drawn_only_beside_what_it_follows() {
    assert!(html(None, true).contains("data-browser-link"));
    assert!(!html(None, false).contains("data-browser-link"));
}

/// A sheet under a finger, up to add an effect; one was used lately.
struct Sheet;

impl Library for Sheet {
    fn sources(&self) -> Vec<Source> {
        ["Effects", "Samples"]
            .map(|name| Source {
                id: name.to_lowercase(),
                name: name.into(),
                kind: Kind::Block,
                group: 0,
            })
            .into()
    }

    fn items(&self, _: &str, _: &[String]) -> Vec<Item> {
        let effect = |name: &str, symbol, recent| Item {
            id: name.into(),
            name: name.into(),
            kind: Kind::Plugin,
            adds: true,
            colour: Some("#e0b23a".into()),
            symbol: Some(symbol),
            recent,
            ..Item::default()
        };
        vec![
            effect("Gate", "M1 1h1", true),
            effect("EQ", "M2 2h2", false),
            effect("Delay", "M3 3h3", false),
        ]
    }

    fn load(&self, _: &str, _: &[String], _: &Item) {}

    fn target(&self) -> Option<String> {
        Some("Add to the master".into())
    }
}

#[component]
fn SheetWindow() -> Element {
    use_context_provider(|| Libraries(Rc::new(Sheet)));
    rsx! { Browser { touch: true } }
}

#[test]
fn under_a_finger_it_is_a_title_one_choice_and_whole_rows() {
    let mut dom = VirtualDom::new(SheetWindow);
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(&dom);
    assert!(html.contains(r#"data-browser-target="Add to the master""#), "{html}");
    assert!(html.contains(r#"data-browser-choice="effects""#), "what's listed, by name");
    for gone in [
        "data-browser-sources",
        "data-browser-add",
        "data-browser-footer",
        "data-browser-path",
    ] {
        assert!(!html.contains(gone), "{gone}: {html}");
    }
    assert!(
        html.contains(r#"d="M1 1h1""#) && html.contains("#e0b23a"),
        "its own sign, in its colour"
    );
}

#[test]
fn what_was_used_lately_is_said_over_the_rest() {
    let mut dom = VirtualDom::new(SheetWindow);
    dom.rebuild_in_place();
    let html = dioxus_ssr::render(&dom);
    let at = |what: &str| html.find(what).unwrap_or_else(|| panic!("no {what}: {html}"));
    let order = [
        r#"data-browser-heading="Recently used""#,
        r#"data-browser-item="Gate""#,
        r#"data-browser-heading="All""#,
        r#"data-browser-item="EQ""#,
    ]
    .map(at);
    assert!(order.is_sorted(), "{order:?}");
    assert_eq!(html.matches("data-browser-heading").count(), 2);
}
