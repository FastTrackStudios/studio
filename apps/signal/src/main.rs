//! `signal`: the rig on a desktop (`app.rs` says what it does), and its
//! agents' side: `signal mcp` (docs/signal/mcp.md). Built for the web
//! (`dx serve --platform web`, `just web-app-signal`) it is Signal in a
//! browser: studio-web's shell launched as Signal with only Signal's pages,
//! the rig in the page's AudioWorklet (`apps/signal/web-assembly`'s module,
//! served at `signal/`). One crate, both platforms (docs/apps.md, "Web").

#[cfg(not(target_arch = "wasm32"))]
mod app;
#[cfg(not(target_arch = "wasm32"))]
mod factory;
#[cfg(not(target_arch = "wasm32"))]
mod import_old;
#[cfg(target_os = "ios")]
mod ios_scene;

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    // `signal mcp …`, and the headless engine it starts for itself
    // (`--library`, `--start`), are Studio's agent side launched as Signal
    // ([`studio::launch::Product::Signal`]) until Signal has an action
    // table of its own. The window serves a control socket of its own
    // (`signal_live.*`, `app.rs`), which `signal mcp` attaches to.
    #[cfg(feature = "agent")]
    // `signal do <action> [field=value…] [--json '{…}']`: one action run on
    // the running Signal (the window answers `signal_live.*`).
    if std::env::args()
        .nth(1)
        .is_some_and(|first| first == "mcp" || first == "--headless" || first == "do")
    {
        return studio::launch::main_as(studio::launch::Product::Signal);
    }
    app::main()
}

/// In a browser: the set's Overview with each song's rig, or straight into
/// the rig (Signal · Switches · Macros · Browser), Load starting the rig in
/// the page's AudioWorklet. studio-web's shell sets up telemetry itself.
#[cfg(target_arch = "wasm32")]
fn main() {
    studio_web::launch(studio_web::Product {
        app: launcher_model::navigation::App::Signal,
        base: "",
        package: env!("CARGO_PKG_NAME"),
    });
}
