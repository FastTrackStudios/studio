//! What's under a song's name, drawn as a phone draws it.
//! `ELSEWHERE_SHOTS=<folder>` keeps the pictures.

use dioxus::prelude::*;
use headless_window::Headless;

use session::PersonId;
use session_people::{Here, Other};

use crate::{Line, People, SongLine, There, there::tests::there};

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

#[test]
fn whoever_else_is_here_fits_a_phone_whatever_theyre_called() {
    fn page() -> Element {
        let other = |id: u64, name: &str, followed: bool, follows_me: bool| Other {
            id: PersonId(id),
            name: name.into(),
            hue: (id * 90) as u16,
            followed,
            follows_me,
            looks: id != 3,
            claim: (id == 2).then_some(session_people::Claimed {
                what: session::claims::Target::Tempo,
                doing: "is changing the tempo",
                may_end: true,
            }),
        };
        let others = vec![
            other(1, "Tablet", true, false),
            other(2, "The computer in the room at the far end of the hall", false, true),
            other(3, "Phone", false, false),
        ];
        rsx! {
            div { style: PAGE,
                People { here: Here { others, may_gather: true }, on: |_| {} }
            }
        }
    }
    let window = drawn("people.png", page);
    for person in [1, 2, 3] {
        let at = |part: &str| window.find(&format!("[data-person=\"{person}\"]{part}")).expect("drawn");
        let (row, button) = (at(""), at(" [data-follow]"));
        assert!(
            button.0 + button.2 <= row.0 + row.2 + 0.5 && row.0 + row.2 <= 402.0,
            "{row:?} {button:?}"
        );
        assert!(row.3 <= 48.0, "one row high: {row:?}");
    }
}
