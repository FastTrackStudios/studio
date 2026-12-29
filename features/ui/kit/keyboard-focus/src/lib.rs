//! Who has a window's keyboard: the one switch every one of its keys checks.
//!
//! Typing a name into a box must not also arrange the panels (the dock's
//! hold-W), start the transport (Space) or run whatever a letter is bound
//! to. Anything that takes text (a field with focus, a rename, a key being
//! captured) holds a [`Claim`] while it does, and every key's handler asks
//! [`typing`] first and stands aside while it is true. Claims are counted, so
//! any number compose, and dropping one releases it: a field that goes away
//! mid-edit cannot leave the keyboard taken.
//!
//! Each window has a [`Keyboard`] of its own, so a name being typed in one
//! leaves the keys of another alone. A window is one Dioxus runtime: [`claim`]
//! and [`typing`] are about the one whose component or handler is running.
//! Where none is (a painted widget's own events), keep the window's keyboard
//! from when the widget was made ([`Keyboard::here`]); a claim made there
//! without it holds every window's keys, rather than none.
//!
//! What lies [`Over`] a window (a menu, a dialog, an effect's window) is
//! asked for beside it, window by window: its keys that edit are what's on
//! top's, whoever has the focus.

mod over;

pub use over::{Covers, Open, Over};

use std::{cell::Cell, rc::Rc};

use dioxus::dioxus_vdom::{Runtime, ScopeId};

/// One window's keyboard, and how many claims hold it.
#[derive(Debug, Clone, Default)]
pub struct Keyboard(Rc<Cell<usize>>);

thread_local! {
    /// Claimed where no window was running: held in every one.
    static EVERYWHERE: Keyboard = Keyboard::default();
}

impl Keyboard {
    /// The keyboard of the window whose component or handler is running.
    #[must_use]
    pub fn here() -> Keyboard {
        let Some(window) = Runtime::try_current() else {
            return EVERYWHERE.with(Keyboard::clone);
        };
        window
            .has_context(ScopeId::ROOT)
            .unwrap_or_else(|| window.provide_context(ScopeId::ROOT, Keyboard::default()))
    }

    /// Takes the keyboard for text until the returned [`Claim`] is dropped.
    pub fn claim(&self) -> Claim {
        self.0.set(self.0.get() + 1);
        Claim(self.clone())
    }

    /// True while text is being typed in this window.
    #[must_use]
    pub fn typing(&self) -> bool {
        self.0.get() > 0 || EVERYWHERE.with(|every| every.0.get() > 0)
    }
}

/// True while text is being typed in this window: its keys stand aside.
#[must_use]
pub fn typing() -> bool {
    Keyboard::here().typing()
}

/// True while this window's keys may act ([`typing`]'s opposite).
#[must_use]
pub fn hotkeys_on() -> bool {
    !typing()
}

/// Holds a window's keyboard until dropped.
#[derive(Debug)]
#[must_use = "the keyboard is released when the claim is dropped"]
pub struct Claim(Keyboard);

/// Takes this window's keyboard for text until the returned [`Claim`] is
/// dropped.
pub fn claim() -> Claim {
    Keyboard::here().claim()
}

impl Drop for Claim {
    fn drop(&mut self) {
        let held = &self.0.0;
        held.set(held.get() - 1);
    }
}

#[cfg(test)]
mod tests {
    use super::{Keyboard, claim, typing};
    use dioxus::prelude::*;

    fn window() -> VirtualDom {
        VirtualDom::new(|| rsx! {})
    }

    #[test]
    fn a_windows_keyboard_is_held_until_every_claim_is_dropped() {
        window().in_runtime(|| {
            assert!(!typing());
            let (field, rename) = (claim(), claim());
            drop(field);
            assert!(typing(), "the rename still holds it");
            drop(rename);
            assert!(!typing());
        });
    }

    #[test]
    fn a_claim_in_one_window_leaves_another_windows_keys() {
        let (one, other) = (window(), window());
        let field = one.in_runtime(claim);
        assert!(one.in_runtime(typing));
        assert!(!other.in_runtime(typing));
        drop(field);
        assert!(!one.in_runtime(typing));
    }

    /// A painted widget hears its events outside the window's runtime.
    #[test]
    fn a_claim_made_outside_a_window_is_its_own_windows_or_every_ones() {
        let (one, other) = (window(), window());
        let its = one.in_runtime(Keyboard::here);
        let known = its.claim();
        assert!(one.in_runtime(typing) && !other.in_runtime(typing));
        drop(known);
        let unknown = claim();
        assert!(one.in_runtime(typing) && other.in_runtime(typing));
        drop(unknown);
        assert!(!one.in_runtime(typing) && !other.in_runtime(typing));
    }
}
