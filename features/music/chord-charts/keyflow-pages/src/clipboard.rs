//! The system's clipboard written, and read as text, for a field open on the page: words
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

/// `text` put on the clipboard; `then` told whether it is there.
#[cfg(target_arch = "wasm32")]
pub(crate) fn copy(text: &str, then: impl FnOnce(bool) + 'static) {
    use dioxus::prelude::*;
    let text = text.to_owned();
    spawn(async move {
        let write = document::eval(
            "const text = await dioxus.recv(); try { await navigator.clipboard.writeText(text); return true; } catch { return false; }",
        );
        let sent = write.send(text).is_ok();
        then(sent && write.join::<bool>().await.unwrap_or(false));
    });
}

/// `text` put on the clipboard; `then` told whether it is there.
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
pub(crate) fn copy(text: &str, then: impl FnOnce(bool) + 'static) {
    let copied = arboard::Clipboard::new().and_then(|mut clipboard| clipboard.set_text(text));
    if let Err(why) = &copied {
        tracing::debug!(clipboard.why = %why, "keyflow: the clipboard took nothing");
    }
    then(copied.is_ok());
}

/// A phone's app has no way to it yet.
#[cfg(not(any(target_arch = "wasm32", target_os = "linux", target_os = "macos", target_os = "windows")))]
pub(crate) fn copy(_text: &str, then: impl FnOnce(bool) + 'static) {
    then(false);
}
