//! What a person chose, kept in their browser.

use keyflow_pages::supply::Remembers;

/// The browser's own storage; one that keeps nothing (a private window) forgets.
pub struct Browser;

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok()?
}

impl Remembers for Browser {
    fn get(&self, what: &str) -> Option<String> {
        storage()?.get_item(&format!("keyflow-{what}")).ok()?
    }

    fn set(&self, what: &str, value: &str) {
        if let Some(storage) = storage() {
            let _ = storage.set_item(&format!("keyflow-{what}"), value);
        }
    }
}
