//! What's under a song's name, drawn as a phone draws it.
//! `ELSEWHERE_SHOTS=<folder>` keeps the pictures.

use dioxus::prelude::*;
use headless_window::Headless;

use crate::{Line, SongLine, There, there::tests::there};

const PHONE: (u32, u32) = (402, 874);
const PAGE: &str = "position:absolute; inset:0; padding:8px 12px; background:#0e141d; font-family:system-ui, sans-serif;";

fn drawn(name: &str, page: fn() -> Element) -> Headless {
    let mut window = Headless::new(VirtualDom::new(page), PHONE, 0.0);
    window.settle(50.0);
    if let Some(folder) = std::env::var_os("ELSEWHERE_SHOTS") {
        headless_window::write_png(&std::path::Path::new(&folder).join(name), &window.pixels()).expect("kept");
    }
    window
}

#[test]
fn what_waits_for_the_line_is_said_without_making_its_row_taller() {
    fn page() -> Element {
        let lost = |waiting| There {
            line: Line::Dropped,
            waiting,
            ..there()
        };
        rsx! {
            div { style: PAGE,
                for waiting in [0, 1, 24] {
                    div { "data-waits": "{waiting}", SongLine { there: lost(waiting), on: |_| {} } }
                }
            }
        }
    }
    let window = drawn("waiting.png", page);
    let height = |waits: u32| window.find(&format!("[data-waits=\"{waits}\"]")).expect("its line").3;
    assert_eq!((height(1), height(24)), (height(0), height(0)));
}
