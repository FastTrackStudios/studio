//! A thumb on a phone: every control in sight is what a press on its middle
//! reaches, and is big enough to press.

use dioxus::prelude::VirtualDom;
use headless_window::{Element, Headless, Tree};

use super::made_up::{Asked, MadeUp, MadeUpProps, State};

const SCREEN: (u32, u32) = (402, 874);

/// Every page, and the ones that open over it.
const PAGES: &[&str] = &[
    "",
    "queued",
    "auto",
    "lead",
    "show",
    "black",
    "home",
    "home,signed-out",
    "home,link=up",
    "link=lost",
    "tab=show,at=40,show",
    "tab=show,at=40,show,queued",
    "tab=looks",
    "tab=colours",
    "tab=groups",
    "tab=fx",
    "tab=rig",
    "tab=rig,fault",
    COLOUR,
    GELS,
    "tab=groups>[data-desk-pick=all]>[data-seg=family] [data-seg-option=Position]",
    "tab=looks>[data-look-press=edit]>[data-look]",
    "tab=colours>[data-colour-press=edit]>[data-colour-preset]",
];

/// The programmer's colours, and the gels over them.
const COLOUR: &str = "tab=groups>[data-seg=family] [data-seg-option=Colour]";
const GELS: &str = "tab=groups>[data-seg=family] [data-seg-option=Colour]>[data-gels=open]";

pub fn open(words: &str) -> (Headless, Asked) {
    open_at(words, SCREEN)
}

/// `words`: a state, then what's pressed in it, each after a `>`.
fn open_at(words: &str, size: (u32, u32)) -> (Headless, Asked) {
    let mut presses = words.split('>');
    let words = presses.next().unwrap_or_default();
    let vdom = VirtualDom::new_with_props(
        MadeUp,
        MadeUpProps {
            state: State {
                size,
                words: words.to_owned(),
            },
        },
    );
    let asked = Asked::default();
    vdom.provide_root_context(asked.clone());
    let mut window = Headless::new(vdom, size, 0.0);
    window.settle(100.0);
    for (n, key) in presses.enumerate() {
        let at = window.middle(key).unwrap_or_else(|| panic!("no {key} at {size:?}"));
        press(&mut window, at, 200.0 + 1000.0 * n as f64);
    }
    (window, asked)
}

pub fn press(window: &mut Headless, at: (f32, f32), now: f64) {
    window.down(at, now);
    window.settle(now + 20.0);
    window.up(at, now + 40.0);
    window.settle(now + 60.0);
}

/// The middle of the bottom bar's button `word`.
fn in_the_foot(tree: &Tree, word: &str) -> (f32, f32) {
    let said = tree
        .elements
        .iter()
        .filter(|element| element.text == word && element.shown.1 > 780.0);
    let (x, y, w, h) = said
        .map(|element| element.shown)
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap_or_else(|| panic!("no {word} at the bottom"));
    (x + w / 2.0, y + h / 2.0)
}

/// A page's lists turned down: what they scroll out of sight takes no press
/// meant for the bars over and under them.
#[test]
fn the_bars_are_pressed_over_a_scrolled_list() {
    for page in ["tab=looks", "tab=colours", "tab=groups", "tab=fx", "tab=rig", "tab=show,at=40,show"] {
        for lines in [0.0, 6.0] {
            let (mut window, asked) = open(page);
            if lines > 0.0 {
                window.wheel((200.0, 420.0), lines, 200.0);
                window.settle(400.0);
            }
            let at = in_the_foot(&window.tree(), "Busk");
            press(&mut window, at, 1000.0);
            assert_eq!(
                *asked.borrow(),
                ["Open(Ignition)"],
                "{page}, {lines} lines down: Live at the bottom"
            );
            asked.borrow_mut().clear();
            let at = window.middle("[data-strip-press=output]").expect("the output on the strip");
            press(&mut window, at, 2000.0);
            assert_eq!(*asked.borrow(), ["Output"], "{page}, {lines} lines down: the output at the top");
        }
    }
}

#[test]
fn home_opens_the_settings() {
    let (mut window, asked) = open_at("home", (402, 1400));
    let at = window.middle("[data-home-press=settings]").expect("Settings on Home");
    press(&mut window, at, 1000.0);
    assert_eq!(*asked.borrow(), ["Settings"]);
}

/// With nobody signed in (a browser) Home says how to keep setlists where
/// the set's songs would be.
#[test]
fn signed_out_home_signs_in_where_the_set_would_be() {
    let (mut window, asked) = open_at("home,signed-out", (402, 1400));
    let at = window.middle("[data-home-press=sign-in]").expect("Sign in on Home");
    press(&mut window, at, 1000.0);
    assert_eq!(*asked.borrow(), ["SignIn"]);
}

/// A tap on BLACK OUT blacks nothing out: it opens the two keys, and a tap
/// on either does nothing. Held, panic gives everything back.
#[test]
fn black_out_and_panic_are_never_a_tap_away() {
    let (mut window, asked) = open("");
    let at = window.middle("[data-strip-press=black]").expect("BLACK OUT on the strip");
    press(&mut window, at, 1000.0);
    for key in ["[data-safety-press=black]", "[data-safety-press=panic]"] {
        let at = window.middle(key).unwrap_or_else(|| panic!("no {key}"));
        press(&mut window, at, 2000.0);
        assert!(asked.borrow().is_empty(), "{key} tapped: {:?}", asked.borrow());
    }
    let at = window.middle("[data-safety-press=panic]").expect("panic");
    window.down(at, 3000.0);
    window.settle(3010.0);
    std::thread::sleep(std::time::Duration::from_millis(500));
    window.settle(3600.0);
    window.up(at, 3700.0);
    window.settle(3800.0);
    let said = asked.borrow().join("\n");
    assert!(said.starts_with("ReleaseAll") && said.contains("Manual(false)"), "{said}");
    assert!(window.middle("[data-safety]").is_none(), "it closes");
}

/// A gel no group has a button of is asked for, then lit as any colour is,
/// and is one tap away from then on.
#[test]
fn a_gel_lights_the_picked_groups() {
    let (mut window, asked) = open(GELS);
    let at = window.middle("[data-gel=\"201\"]").expect("the near-whites are first");
    press(&mut window, at, 5000.0);
    let said = asked.borrow().join("\n");
    assert!(
        said.starts_with(r##"Gel { name: "L201 Full CT Blue", css: "#b4d4ff", columns: ["##) && said.contains("Select {"),
        "{said}"
    );
    asked.borrow_mut().clear();
    let at = window.middle("[data-gels=close]").expect("back");
    press(&mut window, at, 6000.0);
    let at = window
        .middle("[data-recent=\"L201\u{a0}Full\u{a0}CT\u{a0}Blue\"]")
        .expect("kept with the last colours");
    press(&mut window, at, 7000.0);
    let said = asked.borrow().join("\n");
    assert!(said.contains("Select {") && !said.contains("Gel"), "it has a button now: {said}");
}

/// The pad says nothing while it's dragged, and one colour let go.
#[test]
fn the_hue_pad_lights_where_its_let_go() {
    let (mut window, asked) = open(GELS);
    let (x, y) = window.middle("[data-hue-pad]").expect("the pad");
    window.down((x, y), 5000.0);
    window.settle(5010.0);
    window.move_to((x + 60.0, y - 30.0), true, 5020.0);
    window.settle(5030.0);
    assert!(asked.borrow().is_empty(), "dragging: {:?}", asked.borrow());
    window.up((x + 60.0, y - 30.0), 5040.0);
    window.settle(5060.0);
    let gels = asked.borrow().iter().filter(|said| said.starts_with("Gel { name: \"Mix ")).count();
    assert_eq!(gels, 1, "{:?}", asked.borrow());
}

#[test]
fn a_look_edit_is_taken_back() {
    let (mut window, asked) = open("tab=looks");
    for (key, now) in [("[data-look-press=redo]", 1000.0), ("[data-look-press=undo]", 2000.0)] {
        let at = window.middle(key).unwrap_or_else(|| panic!("no {key}"));
        press(&mut window, at, now);
    }
    assert_eq!(*asked.borrow(), ["Undo"], "nothing to redo");
}

/// A phone upright and on its side (a small one too), an iPad both ways.
const SIZES: [(u32, u32); 5] = [SCREEN, (844, 390), (667, 375), (834, 1194), (1194, 834)];

/// A thumb's smallest target, points.
const THUMB: f32 = 44.0;

fn shown_whole(element: &Element) -> bool {
    (element.shown.2 - element.rect.2).abs() < 0.5 && (element.shown.3 - element.rect.3).abs() < 0.5 && element.shown.2 > 0.0
}

#[test]
fn every_control_is_big_enough_for_a_thumb() {
    let mut small = Vec::new();
    for (size, page) in SIZES.iter().flat_map(|size| PAGES.iter().map(move |page| (*size, page))) {
        let (window, _) = open_at(page, size);
        for element in window
            .tree()
            .elements
            .iter()
            .filter(|element| element.tag == "button" && shown_whole(element))
        {
            let (_, _, w, h) = element.rect;
            // The narrow side may be a little under (a matrix of dots, five
            // keys in a row); the area may not.
            if h < THUMB - 0.5 || w < THUMB - 4.5 {
                small.push(format!("{size:?} {page:?}: {w}x{h} {:?} {:?}", element.attrs, element.text));
            }
        }
    }
    small.sort();
    small.dedup();
    assert!(small.is_empty(), "{} too small:\n{}", small.len(), small.join("\n"));
}

/// A phone on its side: every page inside its window, nothing past an edge.
#[test]
fn nothing_runs_off_a_phone_on_its_side() {
    let mut out = Vec::new();
    for size in [(844, 390), (667, 375)] {
        for page in PAGES {
            let (window, _) = open_at(page, size);
            // A row of chips scrolls; every other button is in sight, or scrolled down to.
            for element in window
                .tree()
                .elements
                .iter()
                .filter(|element| element.tag == "button" && element.attr("data-desk-cluster").is_none())
            {
                let (x, _, w, _) = element.rect;
                if x < -0.5 || x + w > size.0 as f32 + 0.5 {
                    out.push(format!("{size:?} {page:?}: {x}+{w} {:?} {:?}", element.attrs, element.text));
                }
            }
        }
    }
    assert!(out.is_empty(), "{}", out.join("\n"));
}
