//! `ignition`: the lights alone (`docs/apps.md`), one crate on every
//! platform. On the desktop and the phone: each song's session and light
//! show loaded, no track audio, the timeline locked to Ableton's, the busk,
//! sACN out, the 3D stage and the lights link: Studio's library launched as
//! Ignition ([`studio::launch::Product::Ignition`]) until Ignition has
//! crates of its own. In a browser (`dx serve --platform web`, `just
//! web-app-ignition`): its live page on the set, the stage's picture on top
//! (`stage/`, lit by the song's show or over the lights link with
//! `?lights=wss://…`), each song's reference heard and nothing else, no DMX
//! out of its own:
//! studio-web's shell launched as Ignition with only the Lights pages.

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    #[cfg(target_os = "macos")]
    give_memory_back();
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

/// macOS keeps the large blocks a program lets go, and counts them as its
/// memory: about 1 GB once a set of 18 songs is made ready. It reads whether
/// to only as a program starts, so this one starts again, in place, asking
/// it not to.
#[cfg(target_os = "macos")]
fn give_memory_back() {
    use std::os::unix::process::CommandExt as _;
    const ASKED: &str = "MallocLargeCache";
    if std::env::var_os(ASKED).is_some() {
        return;
    }
    let Ok(program) = std::env::current_exe() else { return };
    let mut args = std::env::args_os();
    let mut again = std::process::Command::new(program);
    if let Some(name) = args.next() {
        again.arg0(name);
    }
    // Comes back only if it couldn't: this run goes on as it is.
    let _why = again.args(args).env(ASKED, "0").exec();
}
