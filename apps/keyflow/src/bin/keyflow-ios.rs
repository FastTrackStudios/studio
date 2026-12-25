//! `keyflow-ios`: Keyflow on an iPhone and an iPad. The same program as
//! `keyflow` built with the `phone` feature: the charts in the app's
//! Documents, the piano in the app, the window joined to iOS's scene
//! (`phone`).

#[path = "../account.rs"]
mod account;
#[path = "../desktop.rs"]
mod desktop;
#[path = "../marks.rs"]
mod marks;
#[path = "../phone.rs"]
mod phone;
#[path = "../player.rs"]
mod player;
#[path = "../remote.rs"]
mod remote;
#[path = "../saver.rs"]
mod saver;
#[path = "../sets.rs"]
mod sets;
#[path = "../signing.rs"]
mod signing;

fn main() -> std::process::ExitCode {
    desktop::main()
}
