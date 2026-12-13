//! Signal in a browser (docs/apps.md, "Web"): the set's Overview with each
//! song's rig, opening into Signal · Switches · Macros · Browser
//! (signal-live-view's pages), Load starting the rig in the page's
//! AudioWorklet (`apps/signal/web-assembly`'s module, served at `signal/`).
//! studio-web's shell launched as Signal, built with only Signal's pages.
//! `just web-app-signal` bundles it, the rig beside the page.

fn main() {
    studio_web::launch(studio_web::Product {
        app: launcher_model::navigation::App::Signal,
        base: "",
        package: env!("CARGO_PKG_NAME"),
    });
}
