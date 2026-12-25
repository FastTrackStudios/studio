//! `keyflow`: the chart app (docs/apps.md, "Keyflow"): in a window on a
//! computer (`desktop.rs` says how it's run), and in a browser
//! (`web.rs`: `dx serve --platform web`, `just web-app-keyflow`). One
//! crate, both platforms.

#[cfg(all(test, not(target_arch = "wasm32")))]
mod account_tests;
#[cfg(not(target_arch = "wasm32"))]
mod desktop;
#[cfg(not(target_arch = "wasm32"))]
mod marks;
#[cfg(all(feature = "phone", not(target_arch = "wasm32")))]
mod phone;
#[cfg(not(target_arch = "wasm32"))]
mod player;
#[cfg(not(target_arch = "wasm32"))]
mod remote;
#[cfg(not(target_arch = "wasm32"))]
mod saver;
#[cfg(not(target_arch = "wasm32"))]
mod sets;
#[cfg(not(target_arch = "wasm32"))]
mod signing;
#[cfg(target_arch = "wasm32")]
mod web;

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    desktop::main()
}

#[cfg(target_arch = "wasm32")]
fn main() {
    web::main();
}
