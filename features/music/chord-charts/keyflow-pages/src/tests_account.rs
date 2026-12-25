//! Home with an account's songs beside the device's charts: two lists, and a
//! chart of the device moved only when asked twice.
//! `KEYFLOW_SHOTS=<folder>` keeps pictures.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use headless_window::Headless;

use crate::state::{Entry, Keyflow};
use crate::supply::{Banner, Offer, Shelf, Supply};
use crate::window::KeyflowWindow;

thread_local! {
    static STATE: Cell<Option<Keyflow>> = const { Cell::new(None) };
    static SIZE: Cell<(u32, u32)> = const { Cell::new((1440, 900)) };
    static BROUGHT: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn entry(title: &str, from: &str) -> Entry {
    Entry {
        title: title.into(),
        from: from.into(),
        text: format!("{title} - Keyflow\n#G 92bpm 4/4\n\nVS 4\nG C Em D\n"),
        song: None,
        snippet: false,
        unread: from.starts_with("Studio/"),
    }
}

#[component]
fn Root() -> Element {
    let supply = use_hook(|| Supply {
        home_first: true,
        alone: true,
        banner: Some(Banner {
            text: "Signed in as ann@example.com · The Band".into(),
            offer: None,
        }),
        also: vec![Offer {
            label: "Sign out".into(),
            press: Rc::new(|| {}),
        }],
        shelf: Some(Shelf {
            name: "Your account".into(),
            holds: |from| from.starts_with("Studio/"),
            bring: Rc::new(|entry| BROUGHT.with(|brought| brought.borrow_mut().push(entry.title.clone()))),
        }),
        ..Supply::default()
    });
    let library = use_hook(|| {
        vec![
            entry("Paper Boats", "/home/ann/Documents/Keyflow/paper-boats.kf"),
            entry("Quiet Harbor", "/home/ann/Documents/Keyflow/quiet-harbor.kf"),
            entry("Harbor Lights", "Studio/Songs/Harbor Lights/Harbor Lights.session"),
            entry("Anchor", "Studio/Songs/Anchor/Anchor.session"),
        ]
    });
    let (width, height) = SIZE.get();
    rsx! { KeyflowWindow { title: "Keyflow", library, open: None, supply: Some(supply), size: Some((f64::from(width), f64::from(height))), ready: move |keyflow| STATE.set(Some(keyflow)) } }
}

fn click(window: &mut Headless, selector: &str, now_ms: f64) {
    let (x, y, width, height) = window.find(selector).unwrap_or_else(|| panic!("{selector} is drawn"));
    let middle = (x + width / 2.0, y + height / 2.0);
    window.down(middle, now_ms);
    window.up(middle, now_ms + 30.0);
    window.settle(now_ms + 60.0);
}

#[test]
fn the_accounts_songs_have_a_list_of_their_own_and_a_chart_moves_when_asked_twice() {
    for (name, size) in [("desktop", (1440, 900)), ("phone", (402, 874))] {
        SIZE.set(size);
        BROUGHT.with(|brought| brought.borrow_mut().clear());
        let mut window = Headless::new(VirtualDom::new(Root), size, 0.0);
        window.settle(10.0);
        let keyflow = STATE.get().expect("the window told its state");
        let shot = |window: &mut Headless, what: &str| {
            if let Some(folder) = std::env::var_os("KEYFLOW_SHOTS") {
                let to = std::path::Path::new(&folder).join(format!("account-{name}-{what}.png"));
                headless_window::write_png(&to, &window.pixels()).expect("written");
            }
        };
        shot(&mut window, "home");
        let tree = window.tree();
        let asks = tree
            .elements
            .iter()
            .filter(|element| element.attr("data-action") == Some("library.bring-ask"))
            .count();
        assert_eq!(asks, 2, "{name}: the device's charts, and none of the account's");
        click(&mut window, "[data-action=library.bring-ask]", 20.0);
        shot(&mut window, "asked");
        assert!(BROUGHT.with(|brought| brought.borrow().is_empty()), "{name}: asked first");
        click(&mut window, "[data-action=library.bring]", 1000.0);
        assert_eq!(BROUGHT.with(|brought| brought.borrow().clone()), ["Paper Boats"], "{name}");
        assert!(
            window.in_runtime(|| keyflow.open_charts().is_empty()),
            "{name}: its row didn't open under the button"
        );
    }
}
