//! What opens over the window keeps the keys that edit from what's under it.

use std::rc::Rc;

use dioxus::prelude::*;
pub use keyboard_focus::{Covers, Over};

/// While what calls this is drawn, it's a menu or a dialog over the window:
/// the window's keys edit nothing under it, whoever has the focus, and
/// Escape calls `on_close`. A [`Menu`](crate::Menu) does it itself.
pub fn use_on_top(on_close: EventHandler<()>) {
    let over = try_use_context::<Over>();
    use_hook(move || over.map(|over| Rc::new(over.menu(move || on_close.call(())))));
}

/// Round a floating window: in front till something beside it is pressed, and
/// until then a key that edits isn't meant for what's under it.
#[component]
pub fn InFront(children: Element) -> Element {
    let over = try_use_context::<Over>();
    let front = use_hook(move || over.map(|over| Rc::new(over.window())));
    rsx! {
        div {
            style: "display:contents;",
            onmousedown: move |_| if let Some(front) = &front { front.press() },
            {children}
        }
    }
}

/// [`use_on_top`] for what's drawn inside something that's always there:
/// put in what opens, beside its rows. Draws nothing.
#[component]
pub fn OnTop(on_close: EventHandler<()>) -> Element {
    use_on_top(on_close);
    rsx! {}
}
