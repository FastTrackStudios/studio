//! Ignition in a browser (docs/apps.md, "Web"): the set's Overview with
//! each song's lighting, opening into Ignition · Looks · FX · Rig with the
//! stage's picture on top (`stage/`, lit by the song's show, by Ignition's
//! engine in that page, or over the lights link with `?lights=wss://…`). No
//! track audio, no DMX out of its own. studio-web's shell launched as
//! Ignition, built with only the Lights pages. `just web-app-ignition`
//! bundles it, the stage's page beside it.

fn main() {
    studio_web::launch(studio_web::Product {
        app: launcher_model::navigation::App::Ignition,
        base: "/ignition",
        package: env!("CARGO_PKG_NAME"),
    });
}
