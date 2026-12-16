//! `ignition`: the lights alone (`docs/apps.md`), one crate on every
//! platform. On the desktop and the phone: each song's session and light
//! show loaded, no track audio, the timeline locked to Ableton's, the busk,
//! sACN out, the 3D stage and the lights link: Studio's library launched as
//! Ignition ([`studio::launch::Product::Ignition`]) until Ignition has
//! crates of its own. In a browser (`dx serve --platform web`, `just
//! web-app-ignition`): its live page on the set, the stage's picture on top
//! (`stage/`, lit by the song's show or over the lights link with
//! `?lights=wss://…`), no track audio and no DMX out of its own:
//! studio-web's shell launched as Ignition with only the Lights pages.

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    studio::launch::main_as(studio::launch::Product::Ignition)
}

#[cfg(target_arch = "wasm32")]
fn main() {
    studio_web::launch(studio_web::Product {
        app: launcher_model::navigation::App::Ignition,
        base: "",
        package: env!("CARGO_PKG_NAME"),
    });
}
