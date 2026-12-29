//! What the parts sit in: a dialog over the window, a panel in its corner,
//! and the head both have.

use std::{cell::RefCell, rc::Rc};

use dioxus::prelude::*;
use keyboard_focus::Over;

use crate::Close;

/// One open panel: which it is, and what takes the focus.
type Panel = (Rc<()>, Rc<MountedData>);

/// The corner panels open in a window, the last opened last: the app keeps
/// it in context, and gives the last one the keys nothing else has. (A
/// dialog that opened over a panel and closed leaves the focus with no one,
/// and Escape would no longer reach the panel.)
#[derive(Clone, Default)]
pub struct Corners(Rc<RefCell<Vec<Panel>>>);

impl Corners {
    #[must_use]
    pub fn last(&self) -> Option<Rc<MountedData>> {
        self.0.borrow().last().map(|(_, panel)| panel.clone())
    }
}

/// A window's title, what `children` put beside it, and its ×.
#[component]
pub fn Head(#[props(into)] title: String, onclose: EventHandler<()>, children: Element) -> Element {
    rsx! {
        div { class: "fts-w-head",
            div { class: "fts-w-title", "{title}" }
            {children}
            Close { onpress: move |()| onclose.call(()) }
        }
    }
}

/// Closed by Escape, which then does nothing else in the window.
fn closes(event: &KeyboardEvent, onclose: EventHandler<()>) {
    if event.key().to_string() == "Escape" {
        event.prevent_default();
        event.stop_propagation();
        onclose.call(());
    }
}

/// A dialog in the middle, the window shaded and out of reach behind it.
/// `beside` goes in the head, by the ×.
#[component]
pub fn Dialog(
    #[props(into)] title: String,
    #[props(default = 480)] width: u32,
    #[props(default = 900)] over: u32,
    onclose: EventHandler<()>,
    beside: Option<Element>,
    /// A key the dialog answers itself, before Escape.
    onkey: Option<EventHandler<KeyboardEvent>>,
    /// A press beside the dialog, for one that loses nothing by closing.
    onoutside: Option<EventHandler<()>>,
    #[props(extends = GlobalAttributes, extends = div)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    // Its keys are its own, wherever the focus is in the window.
    let window = try_use_context::<Over>();
    use_hook(move || window.map(|window| Rc::new(window.menu(move || onclose.call(())))));
    rsx! {
        div {
            class: "fts-w-shade",
            style: "z-index:{over};",
            tabindex: "0",
            onmounted: move |event| async move {
                let _ = event.data().set_focus(true).await;
            },
            onkeydown: move |event| {
                event.stop_propagation();
                if let Some(onkey) = onkey {
                    onkey.call(event.clone());
                }
                closes(&event, onclose);
            },
            onclick: move |_| if let Some(onoutside) = onoutside { onoutside.call(()) },
            div {
                class: "fts-w-box",
                role: "dialog",
                aria_label: "{title}",
                style: "width:{width}px; max-height:88%;",
                onclick: move |event| if onoutside.is_some() { event.stop_propagation() },
                ..attributes,
                Head { title: title.clone(), onclose, {beside} }
                {children}
            }
        }
    }
}

/// A panel in the window's lower right corner, the window still in use
/// beside it.
#[component]
pub fn Corner(
    #[props(into)] title: String,
    #[props(default = 440)] width: u32,
    #[props(default = 600)] over: u32,
    onclose: EventHandler<()>,
    beside: Option<Element>,
    #[props(extends = GlobalAttributes, extends = div)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    // In front till the window beside it is pressed: until then a key that
    // edits isn't meant for that.
    let window = try_use_context::<Over>();
    let front = use_hook(move || window.map(|window| Rc::new(window.window())));
    let corners = try_use_context::<Corners>().unwrap_or_default();
    let me = use_hook(Rc::<()>::default);
    use_drop({
        let (corners, me) = (corners.clone(), me.clone());
        move || corners.0.borrow_mut().retain(|(panel, _)| !Rc::ptr_eq(panel, &me))
    });
    rsx! {
        div {
            class: "fts-w-box fts-w-corner",
            onmousedown: move |_| if let Some(front) = &front { front.press() },
            role: "dialog",
            aria_label: "{title}",
            style: "z-index:{over}; width:{width}px; max-height:78%;",
            tabindex: "0",
            onmounted: move |event| {
                corners.0.borrow_mut().push((me.clone(), event.data()));
                async move {
                    let _ = event.data().set_focus(true).await;
                }
            },
            onkeydown: move |event| closes(&event, onclose),
            ..attributes,
            Head { title: title.clone(), onclose, {beside} }
            {children}
        }
    }
}
