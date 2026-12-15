//! `keyflow-ios`: Keyflow on a phone or an iPad. The same program as
//! `keyflow` built with the `phone` feature: the library in the app's
//! Documents (the made-up set on a first launch), the window joined to
//! iOS's scene (`ios_scene`).

#[path = "../app.rs"]
mod app;
#[cfg(target_os = "ios")]
#[path = "../ios_scene.rs"]
mod ios_scene;

fn main() -> std::process::ExitCode {
    app::main()
}
