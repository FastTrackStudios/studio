//! Signal, the app's pages and routing (`docs/apps.md`): the rig as a
//! performer plays it, alone or as the show's Signal device.
//!
//! - [`SignalApp`]: the window. It opens on a set's Overview (the songs and
//!   each one's rig, [`song_rig`]); Open goes into Signal's view (Signal ·
//!   Switches · Macros · Browser, `signal-live-view`'s pages), Back comes
//!   out ([`navigation`]). A mode bar along the top says the mode, the
//!   link and the song Session plays, with Load and Unload. Past a phone's
//!   width Signal's view is the rig's whole screen, old Signal's iPad
//!   layout (top bar of audio settings and meters, sidebar, foot bar of
//!   docks), with the mode, link and song in its top bar and the Overview
//!   one press away at the foot bar's left.
//! - [`Mode`]: standalone, a remote device (following Session, served to
//!   controllers), or a controller of a device. In every mode a rig loads
//!   only when the user presses Load.
//! - [`SignalHost`]: what the pages need from the machine, implemented
//!   per platform by `signal-assembly`.

mod app;
pub mod chart_pane;
mod home;
mod host;
pub mod mode;
pub mod navigation;
pub mod new_rig;
pub mod open_rigs;
mod setlist_side;
pub mod song_rig;
pub mod song_strip;
mod splash;
mod window;

pub use app::{MODE_BAR, ShownPlaying, SignalApp, SignalAppProps, starts_at};
pub use host::{AutoNow, Began, HostRef, RigCard, RigNow, SetsKept, SignalHost, SongSection, Tick, Transport};
pub use mode::{Link, Mode};

#[cfg(test)]
mod tests;
