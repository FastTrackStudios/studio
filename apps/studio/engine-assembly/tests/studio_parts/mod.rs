//! Engines started as Studio starts them: its built-in effects and its
//! plug-in hosting given, its parts registered (`studio_assembly` names
//! them for the app; an assembly can't be a dependency here, so the test
//! names the same crates). The functions keep the engine's own names, so
//! the tests read as they did.

#![allow(dead_code)]

/// Studio's built-in effects: the assembly's own source, so the engine's
/// tests make effects as Studio does without depending on an assembly.
#[path = "../../../desktop-assembly/src/effects.rs"]
pub mod built_in_effects;
/// Its name in the desktop's own assembly, where `signal.rs` finds it beside it.
pub use built_in_effects as effects;
/// Another instrument for a sampler that plays: `effects.rs` finds it beside it.
#[path = "../../../desktop-assembly/src/sampler.rs"]
pub mod sampler;

#[path = "../../../desktop-assembly/src/rig.rs"]
pub mod rig;
/// Signal's core and its files: the assembly's own source too.
#[path = "../../../desktop-assembly/src/signal.rs"]
pub mod signal;

/// Studio's video: the assembly's own source too.
#[path = "../../../desktop-assembly/src/video.rs"]
pub mod video;

/// REAPER projects and old Studio's songs: the assembly's own source too.
#[path = "../../../desktop-assembly/src/import.rs"]
pub mod import;

use audio_device::DeviceError;
use effect_making::Hosting;
use studio_engine::{Config, Engine};

/// An engine as Studio makes it, hosting no plug-ins.
pub fn start(config: Config) -> Result<Engine, DeviceError> {
    start_hosting(config, None)
}

/// An engine as Studio makes it, hosting plug-ins through `hosting`.
pub fn start_hosting(config: Config, hosting: Option<Hosting>) -> Result<Engine, DeviceError> {
    let engine = studio_engine::start_with(config, hosting, self::built_in_effects::all())?;
    register(&engine);
    Ok(engine)
}

/// Studio's parts, registered on `engine` (not the chart: its tests
/// register it themselves, and check its refusal without it).
pub fn register(engine: &Engine) {
    engine.register_import(std::sync::Arc::new(self::import::ReaperImport));
    engine
        .register_video(std::sync::Arc::new(self::video::SystemVideo))
        .expect("the video reader and writer start");
}
