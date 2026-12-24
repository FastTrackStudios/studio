//! The system's clipboard read as text, for a field open on the page: words
//! copied from a sheet, a mail, a browser.

/// `then` given what the clipboard holds, if that is text.
#[cfg(target_arch = "wasm32")]
pub(crate) fn read(then: impl FnOnce(String) + 'static) {
    use dioxus::prelude::*;
    spawn(async move {
        // Nothing when the person says no to the browser's question.
        if let Ok(text) = document::eval("return await navigator.clipboard.readText()").join::<String>().await {
            then(text);
        }
    });
}

/// `then` given what the clipboard holds, if that is text.
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
pub(crate) fn read(then: impl FnOnce(String) + 'static) {
    match arboard::Clipboard::new().and_then(|mut clipboard| clipboard.get_text()) {
        Ok(text) => then(text),
        Err(why) => tracing::debug!(clipboard.why = %why, "keyflow: no text to paste"),
    }
}

/// A phone's app has no key to paste with.
#[cfg(not(any(target_arch = "wasm32", target_os = "linux", target_os = "macos", target_os = "windows")))]
pub(crate) fn read(_then: impl FnOnce(String) + 'static) {}
