//! A [`Menu`] over the whole window, for a button in something that cuts off
//! what's past its edge (a panel, its toolbar): the button asks for it, the
//! window's root draws it. Every row is there to be picked, and a press
//! beside it shuts it and reaches nothing below.

use std::rc::Rc;

use dioxus::prelude::*;

use crate::{Menu, MenuRow};

/// From a button's foot to its menu, px.
const GAP: f64 = 4.0;

/// The size of the window, px: its root gives it to what opens over it.
#[derive(Clone, Copy, PartialEq)]
pub struct WindowRoom(pub ReadSignal<(f64, f64)>);

/// A menu asked for.
#[derive(Clone, PartialEq)]
struct Asked {
    named: &'static str,
    rows: Vec<MenuRow>,
    /// Its top left, in the window.
    at: (f64, f64),
    width: f64,
    on_pick: Callback<usize>,
}

/// The window's one menu asked for by a button: its root provides it, and
/// draws it with [`WindowMenuHere`].
#[derive(Clone, Copy, PartialEq)]
pub struct WindowMenu(Signal<Option<Asked>>);

impl WindowMenu {
    /// None open. For the root to provide.
    #[must_use]
    pub fn new() -> Self {
        Self(Signal::new(None))
    }
}

impl Default for WindowMenu {
    fn default() -> Self {
        Self::new()
    }
}

/// The menu a button drops, called `named` to a script (`data-window-menu`).
#[derive(Clone, Copy, PartialEq)]
pub struct MenuButton {
    named: &'static str,
    button: Signal<Option<Rc<MountedData>>>,
    /// The window's, or its own in a window that has none to draw it.
    menu: WindowMenu,
    hosted: bool,
}

/// A button's menu, `named` for a script. It goes with the button.
pub fn use_menu_button(named: &'static str) -> MenuButton {
    let button = use_signal(|| None);
    let own = use_hook(WindowMenu::new);
    let given = use_hook(try_consume_context::<WindowMenu>);
    let mut menu = given.unwrap_or(own);
    use_drop(move || {
        if menu
            .0
            .try_peek()
            .is_ok_and(|open| open.as_ref().is_some_and(|open| open.named == named))
        {
            menu.0.set(None);
        }
    });
    MenuButton {
        named,
        button,
        menu,
        hosted: given.is_some(),
    }
}

impl MenuButton {
    /// The button is there: for its `onmounted`.
    pub fn mounted(mut self, event: &MountedEvent) {
        self.button.set(Some(event.data()));
    }

    /// Drops `rows` under the button, `width` wide; `on_pick` is told the
    /// row's index (in [`crate::flatten`]'s count).
    pub fn ask(self, rows: Vec<MenuRow>, width: f64, on_pick: Callback<usize>) {
        let mut menu = self.menu;
        spawn(async move {
            let Some(button) = self.button.peek().clone() else { return };
            let Ok(rect) = button.get_client_rect().await else { return };
            // In the button's own box where no root draws it.
            let left = if self.hosted { rect.origin.x } else { 0.0 };
            let top = if self.hosted { rect.origin.y } else { 0.0 } + rect.size.height + GAP;
            menu.0.set(Some(Asked {
                named: self.named,
                rows,
                at: (left, top),
                width,
                on_pick,
            }));
        });
    }

    /// Put beside the button, in a box of its size: draws the menu where the
    /// window's root doesn't, else nothing.
    pub fn here(self) -> Element {
        if self.hosted {
            return rsx! {};
        }
        drawn(self.menu, None)
    }
}

/// The menu a button asked for, over the whole window. For the window's root,
/// after everything a menu can open over.
#[component]
pub fn WindowMenuHere() -> Element {
    let menu = use_context::<WindowMenu>();
    let room = try_use_context::<WindowRoom>().map(|room| (room.0)());
    if menu.0.read().is_none() {
        return rsx! {};
    }
    rsx! {
        div { style: "position:fixed; inset:0; z-index:300;", {drawn(menu, room)} }
    }
}

fn drawn(menu: WindowMenu, room: Option<(f64, f64)>) -> Element {
    let mut open = menu.0;
    let Some(asked) = open() else { return rsx! {} };
    rsx! {
        div { "data-window-menu": asked.named, style: "display:contents;",
            Menu {
                rows: asked.rows,
                left: asked.at.0,
                top: asked.at.1,
                width: asked.width,
                room,
                on_pick: move |n: usize| asked.on_pick.call(n),
                on_close: move |()| open.set(None),
            }
        }
    }
}
