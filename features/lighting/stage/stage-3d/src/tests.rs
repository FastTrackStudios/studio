//! stage-3d's tests, modules of the library: the viewer's pieces start and do their one
//! thing. No GPU, no window and no network: the scene is spawned by the
//! viewer's own systems in a Bevy app with no renderer, and read back by
//! structure (fixture count, lit count), never by pixels..

mod colour;
mod controls;
mod frame;
mod orbit;
mod phone;
mod profiles;
mod scene;
