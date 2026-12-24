//! The 3D stage as a page of its own (`/studio/stage/`, `/ignition/stage/`): what studio-web's
//! Ignition tabs hold in a frame, fetched only when one opens.
//!
//! Its own wasm, not a chunk of studio-web's: Bevy turns on wgpu's
//! `fragile-send-sync-non-atomic-wasm` in a browser, and Frame's GPU
//! renderer (anyrender_vello, in the page's arrangement and mixer) doesn't
//! build beside it (anyrender's `WasmNotSendSync` ignores that feature), so
//! the two can't share one binary for wasm-split to cut (docs/web.md).
//!
//! The stage's files: the org's Drive (`?org=`, `Studio/Lighting/`), with
//! the page's sign-in, when the venue is there; else the made-up library's
//! copy beside this page (`data/`). Its lights: what the holding page posts
//! (its lighting engine's universes, where the song is), a Lights holder's
//! frames (`?lights=wss://…`), or the song's show.

#![cfg_attr(
    not(target_arch = "wasm32"),
    allow(dead_code, reason = "natively only the tests run: the page is the browser's")
)]

#[cfg(target_arch = "wasm32")]
mod page;

fn main() {
    #[cfg(target_arch = "wasm32")]
    {
        std::panic::set_hook(Box::new(|info| {
            web_sys::console::error_1(&format!("stage-page panicked: {info}").into())
        }));
        dioxus::launch(page::Root);
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _telemetry = telemetry::setup::init(env!("CARGO_PKG_NAME"));
        eprintln!("stage-page is a page: `just web-stage` bundles it beside studio-web (docs/web.md)");
    }
}
