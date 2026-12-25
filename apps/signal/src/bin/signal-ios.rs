//! `signal-ios`: Signal on a phone. The same program as `signal` built with
//! the `phone` feature: the library in the app's Documents (the made-up one
//! on a first launch), the window joined to iOS's scene (`ios_scene`).

#[path = "../app.rs"]
mod app;
#[path = "../factory.rs"]
mod factory;
#[path = "../import_old.rs"]
mod import_old;
#[cfg(target_os = "ios")]
#[path = "../ios_scene.rs"]
mod ios_scene;

fn main() -> std::process::ExitCode {
    app::main()
}
