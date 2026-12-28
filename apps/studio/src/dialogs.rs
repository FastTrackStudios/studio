//! A window's last mounted dialog gets first refusal on Escape. Text
//! fields can consume the key before it bubbles to their dialog in Blitz.
use dioxus::{dioxus_vdom::use_hook_with_cleanup, prelude::*};
use std::{cell::RefCell, rc::Rc};

#[derive(Clone, Default)]
struct Dialogs(Rc<RefCell<Vec<(Rc<()>, EventHandler<()>)>>>);

#[cfg(feature = "window")]
pub(crate) fn use_dialogs() {
    use dioxus_native::winit::{
        event::{ElementState, WindowEvent},
        keyboard::{Key, NamedKey},
    };
    let dialogs = use_context_provider(Dialogs::default);
    let mut pressed = None;
    dioxus_native::use_window_event(move |event, _| {
        let WindowEvent::KeyboardInput { event, .. } = event else { return };
        if event.logical_key != Key::Named(NamedKey::Escape) || event.repeat {
            return;
        }
        let top = dialogs.0.borrow().last().cloned();
        match event.state {
            ElementState::Pressed => pressed = top.map(|(id, _)| id),
            ElementState::Released => {
                // A bubbling keydown may already have unmounted the top
                // dialog. Never let its release close the one below.
                if let Some((id, close)) = top
                    && same_dialog(pressed.take(), &id)
                {
                    close.call(());
                }
            }
        }
    });
}

#[component]
pub(crate) fn Escape(close: EventHandler<()>) -> Element {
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
