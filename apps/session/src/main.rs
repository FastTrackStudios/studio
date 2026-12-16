//! `session`: the coordinator (`docs/apps.md`). Setlists, songs, charts,
//! the timeline and its playback, and the show link hosted: where its set
//! plays, for Ignition (`--follow-session`) and Signal to follow.
//!
//! One crate for every platform. Natively (desktop, `dx serve --platform
//! desktop`): Studio's library launched as Session
//! ([`studio::launch::Product::Session`]). In a browser (`dx serve --platform
//! web`, `just web-app-session`): studio-web's shell launched as Session, with
//! the set's Overview, Teams, Chart and Lyrics opening into Session · Mixer ·
//! FX · Editor, and the web audio engine (`engine/`) beside the page. Both
//! until Session has crates of its own.

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    studio::launch::main_as(studio::launch::Product::Session)
}

#[cfg(target_arch = "wasm32")]
fn main() {
    studio_web::launch(studio_web::Product {
        app: launcher_model::navigation::App::Session,
        base: "",
        package: env!("CARGO_PKG_NAME"),
    });
}
