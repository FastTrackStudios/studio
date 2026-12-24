//! The session's views in a browser with no engine: view-shell's window
//! over a view-fixtures desk (what `view-bench` opens natively), so the
//! arrangement and the mixer can be seen, shot and edited in a page.
//!
//! ```text
//! dx build --platform web -p web-canvas --example views --release
//! …/index.html?view=arrangement|mixer&fixture=song|stress|…
//! ```
//!
//! Every edit is applied to the desk with the contracts' own rules, as in
//! `view-bench`.

#[cfg(target_arch = "wasm32")]
fn main() {
    // A panic's message in the console, where `unreachable` alone would be.
    std::panic::set_hook(Box::new(|info| web_sys::console::error_1(&info.to_string().into())));
    dioxus::launch(page::App);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    eprintln!("a page: build it for the web (see the example's notes)");
}

#[cfg(target_arch = "wasm32")]
mod page {
    use std::cell::RefCell;
    use std::future::Future;
    use std::pin::Pin;
    use std::rc::Rc;

    use dioxus::prelude::*;
    use view_shell::{Host, Shell, View};
    use wasm_bindgen::JsCast as _;

    /// The page's query: `view=` and `fixture=`.
    fn asked(name: &str) -> Option<String> {
        let search = web_sys::window()?.location().search().ok()?;
        search
            .trim_start_matches('?')
            .split('&')
            .find_map(|pair| pair.strip_prefix(name)?.strip_prefix('=').map(str::to_owned))
    }

    #[component]
    pub fn App() -> Element {
        let host = use_hook(|| {
            let view = asked("view").and_then(|name| View::parse(&name)).unwrap_or(View::Arrangement);
            let fixture = asked("fixture")
                .and_then(|name| view_fixtures::named(&name))
                .unwrap_or_else(view_fixtures::song);
            let desk = view_fixtures::Desk::new(fixture);
            Host {
                windowed: true,
                presents: true,
                ..Host::new(Rc::new(RefCell::new(desk)), view, now_ms, next_frame)
            }
        });
        use_context_provider(|| host);
        rsx! {
            div { id: "views", style: "position:fixed; inset:0; overflow:hidden;", Shell {} }
        }
    }

    fn now_ms() -> f64 {
        web_sys::window()
            .and_then(|window| window.performance())
            .map_or(0.0, |performance| performance.now())
    }

    /// Resolves at the browser's next animation frame.
    fn next_frame() -> Pin<Box<dyn Future<Output = ()>>> {
        Box::pin(async {
            let frame = js_sys::Promise::new(&mut |resolve, _| {
                if let Some(window) = web_sys::window() {
                    let _ = window.request_animation_frame(resolve.unchecked_ref());
                }
            });
            let _ = wasm_bindgen_futures::JsFuture::from(frame).await;
        })
    }
}
