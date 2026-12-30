//! Local fixture. No network listener, project files or real credentials.
#[cfg(target_family = "wasm")]
#[path = "album/browser.rs"]
mod browser;
#[cfg(any(test, target_family = "wasm"))]
#[path = "album/fake.rs"]
mod fake;
#[cfg(target_family = "wasm")]
fn main() {
    dioxus::launch(browser::app);
}
#[cfg(not(target_family = "wasm"))]
fn main() {}
