//! `signal`: the rig on a desktop (`app.rs` says what it does), and its
//! agents' side: `signal mcp` (docs/signal/mcp.md).

mod app;
mod factory;
mod import_old;
#[cfg(target_os = "ios")]
mod ios_scene;

fn main() -> std::process::ExitCode {
    // `signal mcp …`, and the headless engine it starts for itself
    // (`--library`, `--start`), are Studio's agent side launched as Signal
    // ([`studio::launch::Product::Signal`]) until Signal has an action
    // table of its own. The window serves a control socket of its own
    // (`signal_live.*`, `app.rs`), which `signal mcp` attaches to.
    #[cfg(feature = "agent")]
    // `signal do <action> [field=value…] [--json '{…}']`: one action run on
    // the running Signal (the window answers `signal_live.*`).
    if std::env::args().nth(1).is_some_and(|first| first == "mcp" || first == "--headless" || first == "do") {
        return studio::launch::main_as(studio::launch::Product::Signal);
    }
    app::main()
}
