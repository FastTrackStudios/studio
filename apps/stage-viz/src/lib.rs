//! The 3D stage: a venue drawn in Bevy and lit by the DMX frames it is
//! given. A viewer only: it evaluates no show and sends no DMX.
//!
//! Ported from old Studio's visualizer (`ignition-viz`, 6985ad98f) and the
//! Bevy half of its beam renderer (`ignition-beams`). The layering is the
//! old one: the modules below the renderer know nothing about Bevy's ECS.
//! `venue` loads a venue folder, `dmx` receives sACN/Art-Net, `frames`
//! reads a frames file, `channel_map` resolves a universe against a
//! fixture's personality. `spawn` is the one place that turns any of that
//! into entities, and `app` the one place that owns a `bevy::App`.
//!
//! Left behind (not a viewer's job): show playback and cue evaluation, the
//! programmer and picking, patch and overlay editing, DMX output, video
//! export and screen video, the Studio pane embedding, the browser build.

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
pub mod dmx;
pub mod environment;
pub mod fixture_library;
pub mod fixture_profile;
pub mod frames;
pub mod gdtf_assets;
pub mod gdtf_geometry;
pub mod gdtf_mesh;
pub mod gobo;
pub mod haze;
pub mod haze_texture;
pub(crate) mod num;
pub mod obj_mesh;
pub mod paths;
pub mod props;
pub mod spawn;
pub mod venue;
pub mod venue_layer;
pub mod view;

pub use app::{Grade, Headless, Input, RenderQuality, VizConfig, run};
pub use camera::{
    ActiveCamera, CameraCommand, CameraPreset, CameraSetup, CameraState, CameraTarget, Cameras,
};
pub use dmx::{DmxUniverses, ResolvedAttributes};
pub use frames::FramesFile;
pub use venue::Venue;
pub use view::ViewPreset;
