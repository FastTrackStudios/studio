//! The keyboard, given back by what had it.

use crate::PageGround;
use dioxus::prelude::*;

/// The rig's page, or the window, takes the keys again.
fn back(page: Option<PageGround>) {
    if let Some(mut page) = page {
        // Set again to what it is, so the window gives it the focus.
        let ground = page.0.peek().clone();
        page.0.set(ground);
    }
}

/// Drawn beside what takes the keys (a field, the chart's page): once it's
/// gone the page has them again.
#[component]
pub fn KeysBack() -> Element {
    let page = try_use_context::<PageGround>();
    use_drop(move || back(page));
    rsx! {}
}

/// The page has the keys again each time `up` (a menu, which took them as
/// it was pressed) turns false.
pub fn use_keys_back_after(up: impl Fn() -> bool + 'static) {
    let page = try_use_context::<PageGround>();
    let up = use_memo(up);
    let mut was = use_signal(|| false);
    use_effect(move || {
        let is = up();
        if was.replace(is) && !is {
            back(page);
        }
    });
}
