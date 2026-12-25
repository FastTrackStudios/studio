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

/// The fragment that asks for a new chart: the landing page's Open the editor.
pub const NEW: &str = "#new";

/// The fragment that names a share link: `#share=<org>/<token>`. A fragment,
/// so the link is in no server's log and told to no other page.
pub const SHARE: &str = "#share=";

/// The address that opens `link`; `home`: the app's own.
#[must_use]
pub fn share_address(home: &str, link: &drive_access::ShareLink) -> String {
    format!("{home}{SHARE}{}/{}", link.org.0, link.token)
}

/// The app's whole address.
#[must_use]
pub fn home() -> String {
    #[cfg(target_arch = "wasm32")]
    let origin = web_sys::window()
        .and_then(|window| window.location().origin().ok())
        .unwrap_or_default();
    #[cfg(not(target_arch = "wasm32"))]
    let origin = "https://keyflow.fasttrackstudio.app";
    format!("{origin}{EDITOR}")
}

/// The fragment the page was opened at.
#[must_use]
pub fn fragment() -> String {
    #[cfg(target_arch = "wasm32")]
    return web_sys::window()
        .and_then(|window| window.location().hash().ok())
        .unwrap_or_default();
    #[cfg(not(target_arch = "wasm32"))]
    String::new()
}

/// Whether the page was opened to start a new chart. Asked once: the word is
/// taken off the address, so a reload is a reload.
#[cfg(target_arch = "wasm32")]
pub fn takes_new() -> bool {
    let Some(window) = web_sys::window() else { return false };
    let location = window.location();
    if location.hash().unwrap_or_default() != NEW {
        return false;
    }
    let address = format!(
        "{}{}",
        location.pathname().unwrap_or_default(),
        location.search().unwrap_or_default()
    );
    if let Ok(history) = window.history() {
        let _ = history.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&address));
    }
    true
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
