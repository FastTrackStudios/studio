//! The engine's parts: one module each, each its share of [`Engine`]'s
//! methods, its arm of [`Engine::run`], and its own types (the crate's
//! README says what goes where).

pub(crate) mod audition;
pub(crate) mod bounce;
pub(crate) mod by_hand;
pub(crate) mod calls;
pub(crate) mod chart_piano;
pub(crate) mod devices;
pub(crate) mod footswitch;
pub(crate) mod free_pages;
pub(crate) mod gain_staging;
pub(crate) mod health;
pub(crate) mod hosting;
pub(crate) mod import_export;
pub(crate) mod in_place;
pub(crate) mod leaving;
pub(crate) mod lighting;
pub(crate) mod media;
pub(crate) mod media_finding;
pub(crate) mod midi;
pub(crate) mod mix;
pub(crate) mod outside;
pub(crate) mod packaging;
pub(crate) mod patches;
pub(crate) mod player_clicks;
pub(crate) mod playing;
pub(crate) mod prepare;
pub(crate) mod preview;
pub(crate) mod project;
pub(crate) mod recording;
pub(crate) mod reference;
pub(crate) mod registered;
pub(crate) mod render;
pub(crate) mod review;
pub(crate) mod rides;
pub(crate) mod score;
pub(crate) mod session;
pub(crate) mod setlists;
pub(crate) mod show_log;
pub(crate) mod show_mode;
pub(crate) mod show_recording;
pub(crate) mod songs;
pub(crate) mod standby;
pub(crate) mod transport;
pub(crate) mod video;
pub(crate) mod writing;
