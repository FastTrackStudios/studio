//! The 3D stage: a venue drawn in Bevy and lit by the DMX frames it is
//! given. A viewer only: it evaluates no show and sends no DMX.
//!
//! Ported from old Studio's visualizer (`ignition-viz`, 6985ad98f) and the
//! Bevy half of its beam renderer (`ignition-beams`). The layering is the
//! old one: the modules below the renderer know nothing about Bevy's ECS.
//! `venue` loads a venue folder, `dmx` receives sACN/Art-Net (the only input:
//! what is drawn is what was sent), `channel_map` resolves a universe against a
//! fixture's personality. `spawn` is the one place that turns any of that
//! into entities, and `app` the one place that owns a `bevy::App`.
//!
//! `process_view` is the viewer as a pane in Studio's window, a process of
//! its own (an architect process view; desktops only); `offscreen` is the
//! stage drawn on a thread of its own for a host in the same process that
//! draws the pictures itself (the phone's Lights tab, where no second
//! process runs), at what `budget::Spend` says a phone may spend, lit by
//! `recording` until the wire says something; `controls` are the free
//! camera's, the window's and the pane's alike.
//!
//! Left behind (not a viewer's job): show playback and cue evaluation, the
//! programmer and picking, patch and overlay editing, DMX output, video
//! export and screen video, the browser build.

// A Bevy system *is* a long argument list of `Query`s, and a `Query` with
// a filter is what clippy calls a complex type.
#![allow(clippy::type_complexity, clippy::too_many_arguments)]

pub mod air;
pub mod app;
pub mod beams;
pub mod budget;
pub mod camera;
pub mod canvas;
pub mod channel_map;
pub mod controls;
pub mod dmx;
pub mod environment;
pub mod fixture_library;
pub mod fixture_profile;
pub mod gdtf_assets;
pub mod gdtf_geometry;
pub mod gdtf_mesh;
pub mod gobo;
pub mod look;
pub mod haze;
pub mod haze_texture;
pub(crate) mod num;
pub mod obj_mesh;
pub mod orbit;
#[cfg(not(any(target_os = "ios", target_arch = "wasm32")))]
pub mod process_view;
pub mod offscreen;
pub mod recording;
pub mod paths;
pub mod props;
pub mod spawn;
pub mod venue;
pub mod venue_layer;
// A browser has no venue folder to watch: its venue came from Drive.
#[cfg(not(target_arch = "wasm32"))]
pub mod venue_watch;
pub mod view;
#[cfg(target_arch = "wasm32")]
pub mod web;

pub use app::{Grade, Headless, Input, RenderQuality, VizConfig};
#[cfg(not(target_arch = "wasm32"))]
pub use app::run;
pub use camera::{
    ActiveCamera, CameraCommand, CameraPreset, CameraSetup, CameraState, CameraTarget, Cameras,
};
pub use dmx::{DmxUniverses, ResolvedAttributes};
pub use venue::Venue;
pub use view::ViewPreset;

#[cfg(test)]
mod tests;
