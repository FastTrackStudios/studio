//! What a person chose, kept in their browser.

use keyflow_pages::supply::Remembers;

/// The browser's own storage; one that keeps nothing (a private window)
/// forgets. Nowhere but a browser: nothing is kept.
pub struct Browser;

#[cfg(target_arch = "wasm32")]
fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok()?
}

impl Remembers for Browser {
    fn get(&self, what: &str) -> Option<String> {
        #[cfg(target_arch = "wasm32")]
        return storage()?.get_item(&format!("keyflow-{what}")).ok()?;
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = what;
            None
        }
    }

    fn set(&self, what: &str, value: &str) {
        #[cfg(target_arch = "wasm32")]
        if let Some(storage) = storage() {
            let _ = storage.set_item(&format!("keyflow-{what}"), value);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let _ = (what, value);
    }
}
