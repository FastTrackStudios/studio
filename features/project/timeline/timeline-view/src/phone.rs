//! The narrow appearance shared by the installed app and the browser.

use std::sync::{Arc, OnceLock};

use dioxus::prelude::*;
use theme::current::{CurrentLook, use_look};
use theme::look::{Color, Look};
use theme::pages::Pages;
/// Layer the phone style over the current look for the lanes only.
#[component]
pub fn PhoneLook(children: Element) -> Element {
    let of = LookOf(use_look());
    rsx! { Narrow { of, {children} } }
}

/// A look, the same while it's the same one.
#[derive(Clone)]
struct LookOf(Arc<Look>);

impl PartialEq for LookOf {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// The arrangement in look `of`, a phone's pages over its own.
#[component]
fn Narrow(of: LookOf, children: Element) -> Element {
    let look = use_memo(use_reactive!(|of| Arc::new(phone(&of.0))));
    let mut current = use_context_provider(|| CurrentLook(Signal::new(look.peek().clone())));
    use_effect(move || {
        let look = look();
        if !Arc::ptr_eq(&look, &current.0.peek()) {
            current.0.set(look);
        }
    });
    rsx! {
        {children}
    }
}

/// `look` with a phone's pages over FTS's, and its play cursor white.
fn phone(look: &Look) -> Look {
    // layout:allow(static) the phone's pages, compiled once from the built-in pack: each visit to the page would compile them again
    static PAGES: OnceLock<Option<Pages>> = OnceLock::new();
    let pages = PAGES.get_or_init(|| {
        let compiled = Pages::compile(&[fts_theme::PHONE], Some("dark"));
        compiled
            .inspect_err(|why| tracing::error!(%why, "a phone's pages don't compile"))
            .ok()
    });
    let mut look = look.clone();
    if let Some(pages) = pages {
        look.pages = pages.clone();
    }
    look.arrange.playhead = Color::hex("#ffffff").unwrap_or(look.arrange.playhead);
    look
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_phones_pages_layer_over_the_looks() {
        let pages = theme::pages::Pages::compile(&[fts_theme::PHONE], Some("dark")).expect("the phone's pages compile");
        assert_eq!(pages.layering, None, "they lie over FTS's own");
        for page in [
            "lane.name",
            "lane.ahead",
            "band.region.now",
            "cursor.play.knob",
            "item.audio",
            "tcp.row",
        ] {
            assert!(pages.has(page), "{page}");
        }
    }
}
