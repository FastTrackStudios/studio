//! The mixer's state on screen, apart from how it's drawn: every strip's
//! values as the screens show them (the track store, with a control's
//! value held while it's dragged), where a control's edits go, every
//! strip's meter levels, and which folders a panel without a timeline
//! draws shut.
//!
//! Its own crate so a view that shows a track's controls (the arrangement's
//! track panel) shares them with the mixer without depending on how the
//! mixer draws them. (Moved from `mixer-view`'s `controls`.)

mod drafts;
mod folders;
mod locked;
mod meters;
pub use locked::{LockNotice, UnlockVolume};
mod midi_ports;
mod reach;
mod sync;
mod track_store;

pub use drafts::{Drafts, Held};
pub use folders::use_folder_state;
pub use meters::{MeterFeed, Meters, use_meters};
pub use midi_ports::{MidiPortsHere, use_missing_ports};
pub use reach::{Execute, run, use_execute};
pub use sync::{commit, commit_group, written};
pub use track_store::{TrackStore, use_live_track, use_strips, use_track, use_track_store};
