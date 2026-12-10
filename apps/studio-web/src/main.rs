//! Studio in a browser: the Launcher's pages read from Drive (or the
//! made-up library), Chart and Lyrics following where the set is playing.
//! `dx serve -p studio-web` while working on it, `just bundle-web` to bundle it;
//! `docs/web.md` says what it reads and how it's served.

#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code, reason = "natively only the tests run: the page is the browser's"))]

mod app;
mod browser;
mod engine;
mod fixture;
mod library;
mod lights;
mod opening;
mod players;
mod session_view;
mod sheet;
mod show;
mod signal;
mod split;

fn main() {
    // In a browser: the page. Spans go to the console (dioxus's logger).
    // A panic says why on the console before the page stops.
    #[cfg(target_arch = "wasm32")]
    {
        std::panic::set_hook(Box::new(|info| web_sys::console::error_1(&format!("studio-web panicked: {info}").into())));
        dioxus::launch(app::App);
    }
    // Natively there's no page: only its tests run.
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _telemetry = telemetry::setup::init(env!("CARGO_PKG_NAME"));
        eprintln!("studio-web is a page: `dx serve -p studio-web` (docs/web.md)");
    }
}
