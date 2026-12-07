//! stage-viz's one test binary: the viewer's pieces start and do their one
//! thing. No GPU, no window and no network: the scene is spawned by the
//! viewer's own systems in a Bevy app with no renderer, and read back by
//! structure (fixture count, lit count), never by pixels..

mod colour;
mod controls;
mod frame;
mod orbit;
mod process_view;
mod profiles;
mod scene;
