//! Where the app is on its domain: at [`EDITOR`]. `/` is the landing page
//! (`web/site`), and `/home`, where the family's other apps are, opens
//! Keyflow too.

/// The app's address.
pub const EDITOR: &str = "/editor";

/// The address the page is given for the one it was opened at; none where it
/// stays (a sign-in coming back). A query and a fragment are always kept.
pub fn named(path: &str) -> Option<&'static str> {
    matches!(path.trim_end_matches('/'), "" | "/index.html" | "/home" | "/editor")
        .then_some(EDITOR)
        .filter(|editor| *editor != path)
}

/// Shows [`EDITOR`] in the address bar for an app opened at another of its addresses.
#[cfg(target_arch = "wasm32")]
pub fn name_editor() {
    let Some(window) = web_sys::window() else { return };
    let location = window.location();
    let part = |read: Result<String, _>| read.unwrap_or_default();
    let Some(editor) = named(&part(location.pathname())) else { return };
    let address = format!("{editor}{}{}", part(location.search()), part(location.hash()));
    if let Ok(history) = window.history() {
        // Refused (a sandboxed page): the app opens all the same, at the address it has.
        let _ = history.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&address));
    }
}
