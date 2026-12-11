//! Session in a browser (docs/apps.md, "Web"): the set's Overview, Teams,
//! Chart and Lyrics, opening into Session · Mixer · FX · Editor (the
//! desktop's arrangement and mixer). studio-web's shell launched as
//! Session, built without Ignition's or Signal's pages. `just web-app-session`
//! bundles it, the web audio engine (`engine/`) beside the page.

fn main() {
    studio_web::launch(studio_web::Product {
        app: launcher_model::navigation::App::Session,
        base: "/session",
        package: env!("CARGO_PKG_NAME"),
    });
}
