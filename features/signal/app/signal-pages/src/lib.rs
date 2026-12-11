//! Signal, the app's pages and routing (`docs/apps.md`): the rig as a
//! performer plays it, alone or as the show's Signal device.
//!
//! - [`SignalApp`]: the window. It opens on a set's Overview (the songs and
//!   each one's rig, [`song_rig`]); Open goes into Signal's view (Signal ·
//!   Switches · Macros · Browser, `signal-live-view`'s pages), Back comes
//!   out ([`navigation`]). A mode bar along the top says the mode, the
//!   link and the song Session plays, with Load and Unload.
//! - [`Mode`]: standalone, a remote device (following Session, served to
//!   controllers), or a controller of a device. In every mode a rig loads
//!   only when the user presses Load.
//! - [`SignalHost`]: what the pages need from the machine, implemented
//!   per platform by `signal-assembly`.

mod app;
mod host;
pub mod mode;
pub mod navigation;
pub mod song_rig;

pub use app::{MODE_BAR, SignalApp, SignalAppProps, starts_at};
pub use host::{HostRef, RigNow, SignalHost, Tick};
pub use mode::{Link, Mode};
