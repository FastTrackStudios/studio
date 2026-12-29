//! A dropdown: what's chosen and a chevron; pressed, the list to choose
//! from, as a [`Menu`]. Pressed again, the list is put away. A double-click
//! puts back what it starts with; with Alt it's typed, where it can be.
//!
//! It stands in for the page's `<select>`: the apps' own windows don't draw
//! that one, so its field stays empty and opens nothing. A browser draws
//! both, so one screen serves both.
//!
//! The list is drawn by the [`DropdownRoom`] round it, over all that room
//! has in it: a card or a scrolled page would cut it off.

use std::rc::Rc;

use dioxus::html::{geometry::PixelsRect, input_data::MouseButton};
use dioxus::prelude::*;
use web_time::{Duration, Instant};

use crate::menu::{Menu, MenuRow, flatten};

/// A second press on the field this soon after the list dropped is a
/// double-click: it lands on the menu, not on the dropdown.
const DOUBLE: Duration = Duration::from_millis(350);

/// How narrow a list may be, px: a dropdown can be narrower than its words.
const NARROWEST: f64 = 150.0;

/// The list that's down.
#[derive(Clone)]
struct Down {
    /// The dropdown it's of.
    of: ScopeId,
    /// When a press dropped it; none when a key did, so that the first press
    /// after it is no double-click.
    pressed: Option<Instant>,
    /// As they were when it dropped: a list on screen never shifts under the
    /// hand.
    rows: Vec<MenuRow>,
    /// The dropdown's own box, in the window.
    field: PixelsRect,
    /// Where, in the room: the dropdown's left and its foot.
    at: (f64, f64),
    width: f64,
    room: (f64, f64),
    /// Told these rows and which of them.
    onpick: EventHandler<(Vec<MenuRow>, usize)>,
    onreset: Option<EventHandler<()>>,
    ontype: Option<EventHandler<()>>,
}

/// A press on the field while its list is down, till the next press.
#[derive(Clone, Copy)]
struct Again {
    of: ScopeId,
    /// What a double-click asks for. Done as the button's let go: the menu has
    /// given the window its keys back by then, so what's typed in keeps them.
    asks: Option<EventHandler<()>>,
}

#[derive(Clone, Copy)]
struct Room {
    down: Signal<Option<Down>>,
    again: Signal<Option<Again>>,
    root: Signal<Option<Rc<MountedData>>>,
}

/// Each of `names` as a row, the one `at` ticked.
#[must_use]
pub fn choices<T: ToString>(names: impl IntoIterator<Item = T>, at: Option<usize>) -> Vec<MenuRow> {
    let rows = names.into_iter().enumerate();
    rows.map(|(n, name)| MenuRow::item(name.to_string(), at == Some(n))).collect()
}

/// Where row `n` of the rows `shown` is in the rows as they are `now`: the
/// one that says the same (of several that do, the second stays the second).
/// None when it has gone.
fn same_row(shown: &[MenuRow], n: usize, now: &[MenuRow]) -> Option<usize> {
    let said = |rows| flatten(rows).into_iter().map(|(row, _)| row.choice()).collect::<Vec<_>>();
    let (shown, now) = (said(shown), said(now));
    let picked = shown.get(n).copied().filter(Option::is_some)?;
    let before = shown[..n].iter().filter(|row| **row == picked).count();
    now.iter()
        .enumerate()
        .filter(|(_, row)| **row == picked)
        .nth(before)
        .map(|(at, _)| at)
}

/// Round every [`Dropdown`] of a page: where their lists are drawn, whole.
/// It is placed itself (`position:relative`, or absolute), and not what
/// scrolls: that goes inside it.
#[component]
pub fn DropdownRoom(#[props(extends = GlobalAttributes, extends = div)] attributes: Vec<Attribute>, children: Element) -> Element {
    let Room {
        mut down,
        mut again,
        mut root,
    } = use_context_provider(|| Room {
        down: Signal::new(None),
        again: Signal::new(None),
        root: Signal::new(None),
    });
    let list = down();
    rsx! {
        div {
            onmounted: move |event| root.set(Some(event.data())),
            onpointerdown: move |_| again.set(None),
            onmouseup: move |_| {
                let asked = again.write().as_mut().and_then(|again| again.asks.take());
                if let Some(asked) = asked {
                    asked.call(());
                }
            },
            ..attributes,
            {children}
            if let Some(list) = list {
                Menu {
                    rows: list.rows,
                    left: list.at.0,
                    top: list.at.1,
                    width: list.width,
                    room: Some(list.room),
                    // The field is under the list where that was moved up to
                    // be whole, else under the layer round it.
                    on_press: move |press: MouseEvent| {
                        let Some(list) = down.peek().clone() else { return };
                        if !list.field.contains(press.client_coordinates().cast_unit()) {
                            return;
                        }
                        let soon = list.pressed.is_some_and(|pressed| pressed.elapsed() < DOUBLE);
                        let double = soon && press.trigger_button() == Some(MouseButton::Primary);
                        let asks = if press.modifiers().alt() { list.ontype } else { list.onreset };
                        again.set(Some(Again { of: list.of, asks: asks.filter(|_| double) }));
                        if double {
                            down.set(None);
                        }
                    },
                    on_pick: move |n| {
                        // None left when the press was a double-click's.
                        let picked = down.write().take();
                        if let Some(list) = picked {
                            list.onpick.call((list.rows, n));
                        }
                    },
                    on_close: move |()| down.set(None),
                }
            }
        }
    }
}

/// The dropdown, inside a [`DropdownRoom`]. `onpick` is told the row's index,
/// in [`flatten`](crate::flatten)'s count, in `rows` as they are at the pick;
/// it isn't told of a row that has gone since the list dropped.
#[component]
pub fn Dropdown(
    /// What's chosen, in words.
    shown: String,
    /// What there is to choose ([`choices`]).
    rows: Vec<MenuRow>,
    #[props(default)] disabled: bool,
    /// Its colours and its size, over the plain ones.
    #[props(default, into)]
    style: String,
    onpick: EventHandler<usize>,
    /// A double-click: back to what it starts with.
    #[props(default)]
    onreset: Option<EventHandler<()>>,
    /// A double-click with Alt held: to be typed.
    #[props(default)]
    ontype: Option<EventHandler<()>>,
    #[props(extends = GlobalAttributes, extends = button)] attributes: Vec<Attribute>,
) -> Element {
    let Room { mut down, mut again, root } = use_context::<Room>();
    let mut face = use_signal(|| None::<Rc<MountedData>>);
    let me = use_hook(|| dioxus::core::current_scope_id());
    use_drop(move || {
        // A list left behind would call what's gone, and so would a press.
        if down.try_peek().is_ok_and(|down| down.as_ref().is_some_and(|list| list.of == me)) {
            down.set(None);
        }
        if again
            .try_peek()
            .is_ok_and(|again| again.as_ref().is_some_and(|press| press.of == me))
        {
            again.set(None);
        }
    });
    let now = rows.clone();
    let picked = use_callback(move |(shown, n): (Vec<MenuRow>, usize)| {
        if let Some(n) = same_row(&shown, n, &now) {
            onpick.call(n);
        }
    });
    // Measured at the press: as it's mounted nothing is laid out yet, and
    // later the page is scrolled and the window resized.
    let drop_list = use_callback(move |pressed: bool| {
        let rows = rows.clone();
        spawn(async move {
            let (Some(root), Some(face)) = (root.peek().clone(), face.peek().clone()) else {
                return;
            };
            let (Ok(root), Ok(face)) = (root.get_client_rect().await, face.get_client_rect().await) else {
                return;
            };
            down.set(Some(Down {
                of: me,
                pressed: pressed.then(Instant::now),
                rows,
                field: face,
                at: (face.min_x() - root.min_x(), face.max_y() - root.min_y()),
                width: face.width().max(NARROWEST),
                room: (root.width(), root.height()),
                onpick: picked,
                onreset,
                ontype,
            }));
        });
    });
    let open = down.read().as_ref().is_some_and(|list| list.of == me);
    let chevron = if open { "M4 10l4-4 4 4" } else { "M4 6l4 4 4-4" };
    rsx! {
        button {
            r#type: "button",
            tabindex: "0",
            disabled,
            aria_haspopup: "listbox",
            aria_expanded: "{open}",
            "data-chosen": "{shown}",
            style: "display:flex; align-items:center; gap:6px; box-sizing:border-box; min-width:0; text-align:left; cursor:pointer; {style}",
            onmounted: move |event| face.set(Some(event.data())),
            onclick: move |_| {
                // In the apps' windows the press that put its list away ends
                // as a click here, the list being gone; in a browser as none.
                let puts_away = again.write().take().is_some();
                if !disabled && !puts_away {
                    drop_list.call(true);
                }
            },
            // The list has been told of it: not what the dropdown is in too.
            ondoubleclick: move |event| event.stop_propagation(),
            onkeydown: move |event| {
                if disabled || !matches!(event.key().to_string().as_str(), "Enter" | " " | "Space" | "ArrowDown") {
                    return;
                }
                event.prevent_default();
                event.stop_propagation();
                if !event.is_auto_repeating() {
                    drop_list.call(false);
                }
            },
            ..attributes,
            span { style: "flex:1 1 0; min-width:0; white-space:nowrap; overflow:hidden; text-overflow:ellipsis;", "{shown}" }
            svg { key: "{open}", width: "12", height: "12", view_box: "0 0 16 16", style: "flex:none; width:12px; height:12px; pointer-events:none;",
                path { d: chevron, fill: "none", stroke: "currentColor", stroke_width: "1.6", stroke_linecap: "round", stroke_linejoin: "round" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;

    /// What the page was told, and the names its list is made from.
    #[derive(Clone, Default)]
    struct Told {
        said: Rc<RefCell<Vec<String>>>,
        names: Rc<Cell<Option<Signal<Vec<&'static str>>>>>,
    }

    /// A scrolled card, shorter than its dropdown's list.
    #[component]
    fn Page() -> Element {
        let told = use_context::<Told>();
        let mut at = use_signal(|| 0_usize);
        let names = use_signal(|| vec!["Bell", "Low shelf", "High shelf", "Notch", "Low cut", "High cut", "Tilt"]);
        told.names.set(Some(names));
        let say = move |what: &str| told.said.borrow_mut().push(what.to_owned());
        let (picked, reset, typed, twice) = (say.clone(), say.clone(), say.clone(), say);
        rsx! {
            DropdownRoom { style: "position:absolute; inset:0; background:#101010;",
                div {
                    style: "position:absolute; left:40px; top:140px; width:220px; height:50px; overflow:auto;",
                    ondoubleclick: move |_| twice("the card"),
                    Dropdown {
                        "data-type": "",
                        shown: names().get(at()).copied().unwrap_or_default(),
                        rows: choices(names(), Some(at())),
                        style: "width:120px; height:26px; color:#ffffff; background:#202b38;",
                        onpick: move |n: usize| if let Some(name) = names.peek().get(n) {
                            at.set(n);
                            picked(name);
                        },
                        onreset: move |()| reset("reset"),
                        ontype: move |()| typed("type"),
                    }
                }
            }
        }
    }

    /// In a window this tall the list lies over its field: it's moved up to
    /// be whole.
    const SHORT: u32 = 240;
    /// And in this one it hangs below it.
    const TALL: u32 = 400;
    /// Nowhere near the field, nor its list.
    const BESIDE: (f32, f32) = (300.0, 20.0);

    fn page(tall: u32) -> (headless_window::Headless, Told) {
        let told = Told::default();
        let vdom = VirtualDom::new(Page).with_root_context(told.clone());
        let mut window = headless_window::Headless::new(vdom, (400, tall), 0.0);
        window.settle(16.0);
        (window, told)
    }

    fn press(window: &mut headless_window::Headless, at: (f32, f32), now: f64) {
        window.down(at, now);
        window.up(at, now + 20.0);
        window.settle(now + 40.0);
    }

    /// Two presses at one moment of the window's clock: it counts them as a
    /// double-click too.
    fn double_click(window: &mut headless_window::Headless, at: (f32, f32), now: f64) {
        for _ in 0..2 {
            window.down(at, now);
            window.up(at, now);
        }
        window.settle(now + 20.0);
    }

    /// The list, dropped by the field's key: no press before the next one to
    /// make a double-click with.
    fn by_key(window: &mut headless_window::Headless, now: f64) {
        let at = window.middle("[data-type]").unwrap();
        // Let go beside it: nothing opens, and it has the keys.
        window.down(at, now);
        window.move_to(BESIDE, true, now + 10.0);
        window.up(BESIDE, now + 10.0);
        assert!(window.find("[data-menu]").is_none());
        window.key("Enter", now + 20.0);
        window.settle(now + 40.0);
        assert!(window.find("[data-menu]").is_some(), "its list, by its key");
    }

    #[test]
    fn its_choice_is_said_and_its_list_is_whole_and_picks() {
        let (mut window, told) = page(SHORT);
        let field = window.find("[data-type]").expect("the dropdown");
        assert!(window.find("[data-type][data-chosen=Bell]").is_some(), "the choice made is said");
        let at = window.middle("[data-type]").unwrap();
        press(&mut window, at, 100.0);
        let (x, y, wide, tall) = window.find("[data-menu]").expect("its list");
        assert!(
            (x - field.0).abs() < 1.0 && f64::from(wide) >= NARROWEST,
            "under the field, as wide as its words need: {x} {wide}"
        );
        assert!(y >= 0.0 && y + tall <= 240.0, "whole in the window: {y} to {}", y + tall);
        let row = window.middle("[data-menu-item=Tilt]").expect("a choice");
        press(&mut window, row, 1000.0);
        assert!(window.find("[data-menu]").is_none(), "shut by the pick");
        assert!(window.find("[data-type][data-chosen=Tilt]").is_some());
        assert_eq!(*told.said.borrow(), ["Tilt"]);
    }

    #[test]
    fn a_double_click_puts_back_what_it_starts_with() {
        for tall in [SHORT, TALL] {
            let (mut window, told) = page(tall);
            let at = window.middle("[data-type]").unwrap();
            double_click(&mut window, at, 100.0);
            assert!(window.find("[data-menu]").is_none(), "{tall}: put away, and not dropped again");
            assert_eq!(*told.said.borrow(), ["reset"], "{tall}: once, and no row picked");
        }
    }

    #[test]
    fn a_double_click_with_alt_held_types_and_resets_nothing() {
        for tall in [SHORT, TALL] {
            let (mut window, told) = page(tall);
            let at = window.middle("[data-type]").unwrap();
            window.hold(headless_window::Modifiers::ALT);
            double_click(&mut window, at, 100.0);
            assert!(window.find("[data-menu]").is_none(), "{tall}");
            assert_eq!(*told.said.borrow(), ["type"], "{tall}");
        }
    }

    #[test]
    fn escape_and_a_press_elsewhere_only_put_the_list_away() {
        let (mut window, told) = page(TALL);
        let at = window.middle("[data-type]").unwrap();
        press(&mut window, at, 100.0);
        assert!(window.find("[data-menu]").is_some());
        window.key("Escape", 150.0);
        assert!(window.find("[data-menu]").is_none(), "by Escape, straight away");
        press(&mut window, at, 200.0);
        assert!(window.find("[data-menu]").is_some());
        press(&mut window, BESIDE, 250.0);
        assert!(window.find("[data-menu]").is_none(), "by a press beside it");
        assert!(told.said.borrow().is_empty(), "nothing changed: {:?}", told.said.borrow());
    }

    #[test]
    fn a_press_on_the_field_of_an_open_list_puts_it_away() {
        let (mut window, told) = page(TALL);
        let at = window.middle("[data-type]").unwrap();
        by_key(&mut window, 100.0);
        press(&mut window, at, 200.0);
        assert!(window.find("[data-menu]").is_none(), "and it stays away as the button's let go");
        // A browser sends the field no click for that press, and here none
        // comes either: the next press drops the list all the same.
        by_key(&mut window, 300.0);
        window.down(at, 400.0);
        window.up(BESIDE, 420.0);
        assert!(window.find("[data-menu]").is_none());
        press(&mut window, at, 500.0);
        assert!(window.find("[data-menu]").is_some(), "dropped by the next press");
        assert!(told.said.borrow().is_empty(), "nothing changed: {:?}", told.said.borrow());
    }

    #[test]
    fn the_row_picked_is_the_one_shown_whatever_came_or_went_since() {
        let (mut window, told) = page(TALL);
        let mut names = told.names.get().expect("its names");
        let at = window.middle("[data-type]").unwrap();
        press(&mut window, at, 100.0);
        window.in_runtime(|| names.set(vec!["Comb", "Bell", "Low shelf", "High shelf", "Notch"]));
        window.settle(200.0);
        assert!(window.find("[data-menu-item=Comb]").is_none(), "the list on screen stays as it is");
        let row = window.middle("[data-menu-item=Notch]").expect("a choice");
        press(&mut window, row, 300.0);
        assert_eq!(*told.said.borrow(), ["Notch"]);
        press(&mut window, at, 1000.0);
        let row = window.middle("[data-menu-item=Notch]").expect("a choice");
        window.in_runtime(|| names.set(vec!["Comb", "Bell", "Low shelf", "High shelf", "Tilt"]));
        window.settle(1100.0);
        press(&mut window, row, 1200.0);
        assert!(window.find("[data-menu]").is_none());
        assert_eq!(*told.said.borrow(), ["Notch"], "gone since: nothing is picked");
    }

    #[test]
    fn the_second_of_two_rows_that_say_the_same_stays_the_second() {
        let shown = choices(["Speakers", "USB", "USB"], None);
        let more = choices(["USB", "Headphones", "Speakers", "USB"], None);
        assert_eq!(same_row(&shown, 1, &more), Some(0));
        assert_eq!(same_row(&shown, 2, &more), Some(3));
        assert_eq!(same_row(&shown, 2, &choices(["USB"], None)), None, "not the one that's left");
        let grouped = [vec![MenuRow::Heading("Speakers".into())], shown.clone()].concat();
        assert_eq!(same_row(&shown, 0, &grouped), Some(1), "a heading is no choice");
    }
}
