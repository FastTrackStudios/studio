//! The cells drawn as the app draws them (Blitz), and touched.

use std::cell::RefCell;

use dioxus::prelude::*;
use headless_window::Headless;

use crate::{Knob, MacroCell, MacroCells, Turn};

thread_local! {
    // layout:allow(static) what a test's window was told, read after
    static TOLD: RefCell<Vec<(String, Turn)>> = const { RefCell::new(Vec::new()) };
}

/// Two cells 200 px wide in a page that scrolls. `leaves`: they go away as
/// soon as one is turned.
#[component]
fn Page(leaves: bool) -> Element {
    let mut value = use_signal(|| 0.5);
    let mut there = use_signal(|| true);
    let knob = |name: &str| Knob {
        name: name.to_owned(),
        label: name.to_owned(),
        colour: "#facc15".to_owned(),
        value: value(),
        ..Knob::default()
    };
    rsx! {
        div { style: "height: 200px; overflow-y: auto;",
            if there() {
                MacroCells {
                    style: "display: grid; grid-template-columns: repeat(2, 200px); padding: 80px 0 600px;",
                    scrolls: true,
                    on_turn: move |(id, turn): (String, Turn)| {
                        if let Turn::To(to) = turn {
                            value.set(to);
                            there.set(!leaves);
                        }
                        TOLD.with_borrow_mut(|told| told.push((id, turn)));
                    },
                    MacroCell { knob: knob("Punch") }
                    MacroCell { knob: knob("Air") }
                }
            }
        }
    }
}

/// A finger comes down on Punch and goes to each of `by` from there: what was
/// told of it.
fn slid(window: &mut Headless, by: &[(f32, f32)]) -> Vec<(String, Turn)> {
    window.by_finger(true);
    window.settle(10.0);
    let (x, y) = window.middle("[data-macro=Punch]").expect("the cell");
    window.down((x, y), 20.0);
    for (across, down) in by {
        window.move_to((x + across, y + down), true, 30.0);
    }
    TOLD.take()
}

fn opened(leaves: bool) -> Headless {
    Headless::new(VirtualDom::new_with_props(Page, PageProps { leaves }), (400, 200), 0.0)
}

fn told(turns: &[Turn]) -> Vec<(String, Turn)> {
    turns.iter().map(|turn| ("Punch".to_owned(), *turn)).collect()
}

#[test]
fn a_finger_along_a_cell_turns_that_one() {
    let mut window = opened(false);
    assert_eq!(slid(&mut window, &[(12.0, 0.0), (62.0, 0.0)]), told(&[Turn::Took, Turn::To(0.6)]));
    let at = window.middle("[data-macro-value=60%]").expect("it reads so");
    window.up(at, 40.0);
    assert_eq!(TOLD.take(), told(&[Turn::Let]));
}

#[test]
fn a_finger_down_a_cell_scrolls_the_page() {
    let mut window = opened(false);
    let top = |window: &Headless| window.find("[data-macro=Air]").expect("the cell").1;
    let before = top(&window);
    let turns = slid(&mut window, &[(0.0, -12.0), (0.0, -52.0)]);
    assert!(turns.is_empty(), "{turns:?}");
    assert!(top(&window) < before, "scrolled under the finger");
}

#[test]
fn cells_that_go_away_under_a_finger_let_go() {
    let mut window = opened(true);
    let turns = slid(&mut window, &[(12.0, 0.0), (62.0, 0.0)]);
    assert!(window.find("[data-macro=Punch]").is_none(), "gone");
    assert_eq!(turns, told(&[Turn::Took, Turn::To(0.6), Turn::Let]));
}
