//! `signal`: the rig on a desktop (`app.rs` says what it does).

mod app;
#[cfg(target_os = "ios")]
mod ios_scene;

fn main() -> std::process::ExitCode {
    app::main()
}
