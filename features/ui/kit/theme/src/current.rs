//! The look a window shows, switched while it runs.
//!
//! The window keeps its look in a signal and provides it as
//! [`CurrentLook`]; every view reads it with [`use_look`], so a switch
//! re-renders each view that reads it, once. A view with no provider above
//! it draws the default look ([`Look::fts`]).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use dioxus::prelude::*;

use crate::look::{Color, Look};

/// The window's look: what [`use_look`] reads.
#[derive(Clone, Copy)]
pub struct CurrentLook(pub Signal<Arc<Look>>);

/// Which components read the look, in order: one entry per reading
/// component per render. A host that wants to count renders provides an
/// `Rc<LookReads>`.
#[derive(Debug, Default)]
pub struct LookReads(RefCell<Vec<(ScopeId, &'static std::panic::Location<'static>)>>);

impl LookReads {
    /// How many reads so far.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.borrow().len()
    }

    /// Whether nothing has read the look.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.borrow().is_empty()
    }

    /// How often each component (by its scope, and where it reads the
    /// look) has read it since the `from`th read.
    #[must_use]
    pub fn since(&self, from: usize) -> BTreeMap<(ScopeId, String), u32> {
        let mut out = BTreeMap::new();
        for (scope, at) in self.0.borrow().iter().skip(from) {
            *out.entry((*scope, at.to_string())).or_insert(0) += 1;
        }
        out
    }
}

/// The look this component draws with. Reading it subscribes the
/// component, so it renders again when the window's look changes.
#[must_use]
#[track_caller]
pub fn use_look() -> Arc<Look> {
    let at = std::panic::Location::caller();
    let reads = try_use_context::<Rc<LookReads>>();
    let current = try_use_context::<CurrentLook>();
    if let Some(reads) = reads {
        reads.0.borrow_mut().push((dioxus::dioxus_vdom::current_scope_id(), at));
    }
    current.map_or_else(Look::fts, |current| current.0.read().clone())
}

/// The app's own colour for every sheet in the window, as the look has it:
/// `--accent`, what's written on it (`--accent-ink`) and its other shades.
/// Mounted once, in the window's root; a page with a palette of its own sets
/// them again. The grey under what's pointed at is `--hover-fill`.
#[component]
pub fn Accent() -> Element {
    let sheet = accent_sheet(&use_look());
    rsx! { style { "{sheet}" } }
}

fn accent_sheet(look: &Look) -> String {
    let chrome = &look.chrome;
    let accent = chrome.accent;
    let (ink, soft) = (
        accent.ink_on([chrome.surface_deep, chrome.text_bright]).css(),
        Color { a: 36, ..accent }.css(),
    );
    let accent = accent.css();
    format!(
        ":root {{ --accent:{accent}; --accent-hover:{accent}; --accent-press:{accent}; --accent-soft:{soft}; \
         --accent-ink:{ink}; --focus:{accent}; }}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A dark accent is written on in the look's bright, a light one in its dark.
    #[test]
    fn what_is_written_on_the_accent_can_be_read_whatever_it_is() {
        for accent in [
            Color::rgb(0x12, 0x2a, 0x66),
            Color::rgb(0xf4, 0xe0, 0x90),
            Look::fts().chrome.accent,
        ] {
            let mut look = (*Look::fts()).clone();
            look.chrome.accent = accent;
            let ink = accent.ink_on([look.chrome.surface_deep, look.chrome.text_bright]);
            assert!(accent.contrast(ink) >= 4.5, "{accent:?} under {ink:?}");
            let sheet = accent_sheet(&look);
            assert!(sheet.contains(&format!("--accent:{};", accent.css())), "{sheet}");
            assert!(sheet.contains(&format!("--accent-ink:{};", ink.css())), "{sheet}");
        }
    }

    /// The kit's sheet has a grey of its own under what's pointed at, by a
    /// name of its own: it once was `--accent`, and buttons went dark on dark.
    #[test]
    fn the_kits_sheet_leaves_the_accent_alone() {
        assert!(!crate::THEME_CSS.contains("--accent:") && crate::THEME_CSS.contains("--hover-fill:"));
    }
}
