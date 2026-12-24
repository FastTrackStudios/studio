//! The page itself with no network: a service worker
//! (`apps/keyflow/web/service-worker.js`, served at `/service-worker.js`)
//! keeps the page, its code and its sound as last fetched. The songs are
//! kept apart from it (`kept-drive-access`).

use dioxus::prelude::*;

/// Registers it, and tells it what this page is made of (all of it was
/// fetched before the worker was there to see it).
const REGISTER: &str = r#"
    if (!("serviceWorker" in navigator)) return;
    try {
        await navigator.serviceWorker.register("/service-worker.js");
        const { active } = await navigator.serviceWorker.ready;
        const parts = performance.getEntriesByType("resource").map((entry) => entry.name);
        active.postMessage({ parts });
    } catch (why) {
        console.warn("Keyflow won't open without a network: " + why);
    }
"#;

/// The page kept, for the next time it opens.
pub fn keep_page() {
    document::eval(REGISTER);
}
