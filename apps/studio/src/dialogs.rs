//! A window's last mounted dialog gets first refusal on Escape. Text
//! fields can consume the key before it bubbles to their dialog in Blitz.
use dioxus::{dioxus_vdom::use_hook_with_cleanup, prelude::*};
use std::{cell::RefCell, rc::Rc};

type Dialog = (Rc<()>, EventHandler<()>);

#[derive(Clone, Default)]
pub(crate) struct Dialogs(Rc<RefCell<Vec<Dialog>>>);

impl Dialogs {
    /// Escape goes down in the window: the dialog it's for.
    pub(crate) fn pressed(&self) -> Option<Rc<()>> {
        self.0.borrow().last().map(|(id, _)| id.clone())
    }

    /// It comes up, `pressed` the dialog it went down on. A bubbling keydown
    /// may already have unmounted the top dialog. Never let its release
    /// close the one below.
    pub(crate) fn released(&self, pressed: Option<Rc<()>>) {
        let top = self.0.borrow().last().cloned();
        if let Some((id, close)) = top
            && same_dialog(pressed, &id)
        {
            close.call(());
        }
    }
}

/// The window's body, which takes a key pressed while nothing has the focus.
#[derive(Clone, Default)]
pub(crate) struct KeysHome(Rc<RefCell<Option<Rc<MountedData>>>>);

impl KeysHome {
    pub(crate) fn is(&self, body: Rc<MountedData>) {
        *self.0.borrow_mut() = Some(body);
    }

    /// A dialog or a button that had the focus and is gone leaves it with no
    /// one, and every key (play, undo) would go nowhere until the next click.
    /// A panel in the corner has it first, for Escape; the rest of its keys
    /// go on to the window.
    #[cfg(feature = "window")]
    fn take_lost(&self, corners: &window_parts::Corners) {
        let body = corners.last().or_else(|| self.0.borrow().clone());
        let Some(body) = body.as_ref().and_then(|body| body.downcast::<dioxus_native::NodeHandle>()) else {
            return;
        };
        // The document names its root when nothing has the focus.
        let lost = body
            .try_doc()
            .is_some_and(|doc| doc.get_focussed_node_id() == doc.try_root_element().map(|root| root.id));
        if lost {
            body.doc_mut().set_focus_to(body.node_id());
        }
    }
}

#[cfg(feature = "window")]
pub(crate) fn use_dialogs() {
    use dioxus_native::winit::{
        event::{ElementState, WindowEvent},
        keyboard::{Key, NamedKey},
    };
    let dialogs = use_context_provider(Dialogs::default);
    let home = use_context_provider(KeysHome::default);
    let corners = use_context_provider(window_parts::Corners::default);
    let mut pressed = None;
    dioxus_native::use_window_event(move |event, _| {
        let WindowEvent::KeyboardInput { event, .. } = event else { return };
        // Heard here before the document gives the key to anyone.
        if event.state == ElementState::Pressed {
            home.take_lost(&corners);
        }
        if event.logical_key != Key::Named(NamedKey::Escape) || event.repeat {
            return;
        }
        match event.state {
            ElementState::Pressed => pressed = dialogs.pressed(),
            ElementState::Released => dialogs.released(pressed.take()),
        }
    });
}

#[component]
pub(crate) fn Escape(close: EventHandler<()>) -> Element {
    components::use_on_top(close);
    let dialogs = try_use_context::<Dialogs>();
    let id = Rc::new(());
    let instance = id.clone();
    use_hook_with_cleanup(
        move || {
            if let Some(stack) = &dialogs {
                stack.0.borrow_mut().push((instance, close));
            }
            dialogs
        },
        move |dialogs| {
            if let Some(stack) = dialogs {
                stack.0.borrow_mut().retain(|(scope, _)| !Rc::ptr_eq(scope, &id));
            }
        },
    );
    rsx! {}
}

/// A panel that Escape closes while it floats and the keyboard is in it:
/// with the keyboard anywhere else, Escape is the window's own.
#[component]
pub(crate) fn Floats(children: Element) -> Element {
    crate::screen::use_dialog_keys();
    let floating = try_use_context::<dock::host::Floating>();
    rsx! {
        div {
            style: "flex:1 1 0; width:100%; height:100%; min-width:0; min-height:0; display:flex; flex-direction:column; outline:none;",
            tabindex: "0",
            onkeydown: move |event| {
                if let Some(dock::host::Floating(close)) = floating && event.key().to_string() == "Escape" {
                    event.prevent_default();
                    event.stop_propagation();
                    close.call(());
                }
            },
            {children}
        }
    }
}

// A new dialog can reuse the old scope number before keyup.
fn same_dialog(pressed: Option<Rc<()>>, current: &Rc<()>) -> bool {
    pressed.is_some_and(|old| Rc::ptr_eq(&old, current))
}

#[test]
fn escape_release_only_closes_the_dialog_that_had_the_press() {
    let parent = Rc::new(());
    let child = Rc::new(());
    assert!(same_dialog(Some(child.clone()), &child));
    assert!(!same_dialog(Some(child), &parent));
    assert!(!same_dialog(None, &parent));
}

#[cfg(all(test, feature = "window"))]
#[test]
fn a_key_reaches_the_window_after_what_had_the_focus_is_gone() {
    #[derive(Clone, Default)]
    struct Heard(Rc<RefCell<Vec<String>>>);
    #[component]
    fn Body() -> Element {
        let mut open = use_signal(|| true);
        let (home, heard): (KeysHome, Heard) = (use_context(), use_context());
        rsx! {
            div {
                tabindex: "0",
                onmounted: move |event| home.is(event.data()),
                onkeydown: move |event: KeyboardEvent| heard.0.borrow_mut().push(event.key().to_string()),
                if open() {
                    div {
                        tabindex: "0",
                        onmounted: move |event| async move {
                            let _ = event.set_focus(true).await;
                        },
                        onkeydown: move |event: KeyboardEvent| {
                            event.stop_propagation();
                            open.set(false);
                        },
                        "A dialog"
                    }
                }
            }
        }
    }
    let (home, heard) = (KeysHome::default(), Heard::default());
    let dom = VirtualDom::new(Body)
        .with_root_context(home.clone())
        .with_root_context(heard.clone());
    let mut window = headless_window::Headless::new(dom, (400, 300), 0.0);
    window.settle(16.0);
    let corners = window_parts::Corners::default();
    // The dialog has the focus and keeps it: its key closes it.
    home.take_lost(&corners);
    window.key("a", 32.0);
    assert!(heard.0.borrow().is_empty(), "the dialog's key is its own");
    window.settle(48.0);
    // It's gone, and the next key is the window's.
    home.take_lost(&corners);
    window.key("b", 64.0);
    assert_eq!(*heard.0.borrow(), ["b"]);
}

#[cfg(all(test, feature = "window"))]
#[test]
fn escape_reaches_a_corner_panel_again_once_the_dialog_over_it_is_gone() {
    use window_parts::{Corner, Corners, Dialog};
    #[derive(Clone, Default)]
    struct Shut(Rc<RefCell<Vec<&'static str>>>);
    #[component]
    fn Body() -> Element {
        let mut asking = use_signal(|| true);
        let shut: Shut = use_context();
        let panel = shut.clone();
        rsx! {
            Corner { title: "Snapshots", onclose: move |()| panel.0.borrow_mut().push("panel"), "A panel" }
            if asking() {
                Dialog {
                    title: "Delete?",
                    onclose: move |()| {
                        shut.0.borrow_mut().push("dialog");
                        asking.set(false);
                    },
                    "A dialog"
                }
            }
        }
    }
    let (home, corners, shut) = (KeysHome::default(), Corners::default(), Shut::default());
    let dom = VirtualDom::new(Body)
        .with_root_context(corners.clone())
        .with_root_context(shut.clone());
    let mut window = headless_window::Headless::new(dom, (900, 600), 0.0);
    window.settle(16.0);
    for at in [32.0, 96.0] {
        home.take_lost(&corners);
        window.key("Escape", at);
        window.settle(at + 32.0);
    }
    assert_eq!(*shut.0.borrow(), ["dialog", "panel"]);
}
