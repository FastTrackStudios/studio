//! Leaving the page with changes that aren't kept: the browser's own
//! warning ("Leave site? Changes you made may not be saved").

use std::cell::Cell;
use std::rc::Rc;

/// Asks the browser to warn before the page is closed or left while
/// `unsaved` is true. Once, for the page's life. Nowhere but a browser: nothing.
pub fn warn_while(unsaved: &Rc<Cell<bool>>) {
    #[cfg(target_arch = "wasm32")]
    {
        use wasm_bindgen::JsCast as _;
        let unsaved = unsaved.clone();
        let warn =
            wasm_bindgen::closure::Closure::<dyn FnMut(web_sys::BeforeUnloadEvent)>::new(move |event: web_sys::BeforeUnloadEvent| {
                if unsaved.get() {
                    // Asks the browser to ask: the message itself is the browser's.
                    event.prevent_default();
                    event.set_return_value("");
                }
            });
        if let Some(window) = web_sys::window() {
            window.set_onbeforeunload(Some(warn.as_ref().unchecked_ref()));
        }
        // Listened to for the page's life.
        warn.forget();
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = unsaved;
}
