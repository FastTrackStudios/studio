//! The engine's parts: one module each, each its share of [`Engine`]'s
//! methods, its arm of [`Engine::run`], and its own types (the crate's
//! README says what goes where).

pub(crate) mod project;
pub(crate) mod transport;
pub(crate) mod hosting;
pub(crate) mod recording;
pub(crate) mod video;
pub(crate) mod reference;
pub(crate) mod render;
pub(crate) mod media;
pub(crate) mod media_finding;
pub(crate) mod gain_staging;
pub(crate) mod health;
pub(crate) mod midi;
pub(crate) mod devices;
pub(crate) mod lighting;
pub(crate) mod registered;
pub(crate) mod setlists;
pub(crate) mod session;
pub(crate) mod import_export;
pub(crate) mod mix;
pub(crate) mod footswitch;
pub(crate) mod writing;
pub(crate) mod songs;
pub(crate) mod outside;
pub(crate) mod preview;
