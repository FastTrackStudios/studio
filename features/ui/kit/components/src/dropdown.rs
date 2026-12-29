//! A dropdown: what's chosen and a chevron; pressed, the list to choose
//! from, as a [`Menu`]. A double-click puts back what it starts with.
//!
//! It stands in for the page's `<select>`: the apps' own windows don't draw
//! that one, so its field stays empty and opens nothing. A browser draws
//! both, so one screen serves both.
//!
//! The list is drawn by the [`DropdownRoom`] round it, over all that room
//! has in it: a card or a scrolled page would cut it off.

use std::rc::Rc;

use dioxus::prelude::*;
use web_time::{Duration, Instant};

use crate::menu::{Menu, MenuRow};
use crate::slider::Hand;

/// A second press this soon after the one that dropped the list is a
/// double-click: it lands on the menu's shade, not on the dropdown.
const DOUBLE: Duration = Duration::from_millis(350);

/// How narrow a list may be, px: a dropdown can be narrower than its words.
const NARROWEST: f64 = 150.0;

/// The list that's down.
#[derive(Clone)]
struct Down {
    /// The dropdown it's of.
    of: ScopeId,
    since: Instant,
    rows: Vec<MenuRow>,
    /// Where, in the room: the dropdown's left and its foot.
    at: (f64, f64),
    width: f64,
    room: (f64, f64),
    onpick: EventHandler<usize>,
    onreset: Option<EventHandler<()>>,
}

#[derive(Clone, Copy)]
struct Room {
    down: Signal<Option<Down>>,
    root: Signal<Option<Rc<MountedData>>>,
}

/// Each of `names` as a row, the one `at` ticked.
#[must_use]
pub fn choices<T: ToString>(names: impl IntoIterator<Item = T>, at: Option<usize>) -> Vec<MenuRow> {
    let rows = names.into_iter().enumerate();
    rows.map(|(n, name)| MenuRow::item(name.to_string(), at == Some(n))).collect()
}

/// Round every [`Dropdown`] of a page: where their lists are drawn, whole.
/// A [`Slider`](crate::Slider) held is followed all over it.
/// It is placed itself (`position:relative`, or absolute), and not what
/// scrolls: that goes inside it.
#[component]
pub fn DropdownRoom(#[props(extends = GlobalAttributes, extends = div)] attributes: Vec<Attribute>, children: Element) -> Element {
    let Room { mut down, mut root } = use_context_provider(|| Room {
        down: Signal::new(None),
        root: Signal::new(None),
    });
    let hand = use_context_provider(|| Hand(Signal::new(None)));
    let list = down();
    rsx! {
        div {
            onmounted: move |event| root.set(Some(event.data())),
            onpointermove: move |event| hand.moved(&event),
            onpointerup: move |event| hand.gone(&event),
            onpointercancel: move |event| hand.gone(&event),
            ..attributes,
            {children}
            if let Some(list) = list {
                Menu {
                    rows: list.rows,
                    left: list.at.0,
                    top: list.at.1,
                    width: list.width,
                    room: Some(list.room),
                    on_pick: move |n| {
                        down.set(None);
                        list.onpick.call(n);
                    },
                    // Told after a pick as well: the list is gone by then.
                    on_close: move |()| {
                        let shut = down.write().take();
                        if let Some(reset) = shut.filter(|list| list.since.elapsed() < DOUBLE).and_then(|list| list.onreset) {
                            reset.call(());
                        }
                    },
                }
            }
        }
    }
}

/// The dropdown, inside a [`DropdownRoom`]. `onpick` is told the row's index,
/// in [`flatten`](crate::flatten)'s count.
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
    #[props(extends = GlobalAttributes, extends = button)] attributes: Vec<Attribute>,
) -> Element {
    let Room { mut down, root } = use_context::<Room>();
    let mut face = use_signal(|| None::<Rc<MountedData>>);
    let me = use_hook(|| dioxus::core::current_scope_id());
    use_drop(move || {
        // A list left behind would call what's gone.
        if down.try_peek().is_ok_and(|down| down.as_ref().is_some_and(|list| list.of == me)) {
            down.set(None);
        }
    });
    // Measured at the press: as it's mounted nothing is laid out yet, and
    // later the page is scrolled and the window resized.
    let drop_list = use_callback(move |rows: Vec<MenuRow>| {
        spawn(async move {
            let (Some(root), Some(face)) = (root.peek().clone(), face.peek().clone()) else {
                return;
            };
            let (Ok(root), Ok(face)) = (root.get_client_rect().await, face.get_client_rect().await) else {
                return;
            };
            down.set(Some(Down {
                of: me,
                since: Instant::now(),
                rows,
                at: (face.min_x() - root.min_x(), face.max_y() - root.min_y()),
                width: face.width().max(NARROWEST),
                room: (root.width(), root.height()),
                onpick,
                onreset,
            }));
        });
    });
    let open = down.read().as_ref().is_some_and(|list| list.of == me);
    let chevron = if open { "M4 10l4-4 4 4" } else { "M4 6l4 4 4-4" };
    let by_key = rows.clone();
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
            onclick: move |_| if !disabled { drop_list.call(rows.clone()) },
            onkeydown: move |event| {
                if disabled || !matches!(event.key().to_string().as_str(), "Enter" | " " | "Space" | "ArrowDown") {
                    return;
                }
                event.prevent_default();
                event.stop_propagation();
                if !event.is_auto_repeating() {
                    drop_list.call(by_key.clone());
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
    use std::cell::RefCell;

    use super::*;

    #[derive(Clone, Default)]
    struct Told(Rc<RefCell<Vec<String>>>);

    /// A scrolled card, shorter than its dropdown's list, near a window's
    /// foot.
    #[component]
    fn Page() -> Element {
        let told = use_context::<Told>();
        let mut at = use_signal(|| 0_usize);
        let names = ["Bell", "Low shelf", "High shelf", "Notch", "Low cut", "High cut", "Tilt"];
        let reset = told.clone();
        rsx! {
            DropdownRoom { style: "position:absolute; inset:0; background:#101010;",
                div { style: "position:absolute; left:40px; top:140px; width:220px; height:50px; overflow:auto;",
                    Dropdown {
                        "data-type": "",
                        shown: names[at()],
                        rows: choices(names, Some(at())),
                        style: "width:120px; height:26px; color:#ffffff; background:#202b38;",
                        onpick: move |n: usize| {
                            at.set(n);
                            told.0.borrow_mut().push(names[n].to_owned());
                        },
                        onreset: move |()| reset.0.borrow_mut().push("reset".into()),
                    }
                }
            }
        }
    }

    fn page() -> (headless_window::Headless, Told) {
        let told = Told::default();
        let vdom = VirtualDom::new(Page).with_root_context(told.clone());
        let mut window = headless_window::Headless::new(vdom, (400, 240), 0.0);
        window.settle(16.0);
        (window, told)
    }

    fn press(window: &mut headless_window::Headless, at: (f32, f32), now: f64) {
        window.down(at, now);
        window.up(at, now + 20.0);
        window.settle(now + 40.0);
    }

    #[test]
    fn its_choice_is_said_and_its_list_is_whole_and_picks() {
        let (mut window, told) = page();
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
        let row = window.middle("[data-menu-item=Notch]").expect("a choice");
        press(&mut window, row, 1000.0);
        assert!(window.find("[data-menu]").is_none(), "shut by the pick");
        assert!(window.find("[data-type][data-chosen=Notch]").is_some());
        assert_eq!(*told.0.borrow(), ["Notch"]);
    }

    #[test]
    fn a_double_click_puts_back_what_it_starts_with() {
        let (mut window, told) = page();
        let at = window.middle("[data-type]").unwrap();
        press(&mut window, at, 100.0);
        press(&mut window, at, 160.0);
        assert!(window.find("[data-menu]").is_none());
        assert_eq!(*told.0.borrow(), ["reset"]);
    }
}
