//! Signal as a CLAP plug-in: what Session loads on a track (Session doesn't
//! compile Signal in; owner, 2026-12-19). Today it is Signal's sampler; the
//! rig's chain joins it later.
//!
//! - [`plugin`]: the plug-in shell. It plays the track's timeline ahead of
//!   the transport (each legato transition and short started early by its
//!   own lead, so the note lands on the grid, with no latency), and live
//!   input on the patch's live version beside it.
//! - [`timeline`]: `com.fasttrackstudio.timeline-notes.draft/1`, the plug-in's
//!   half. It reads the timeline on the main thread when the host says it
//!   changed, makes the sampler's document of it, and claims its playback.
//! - [`articulation`]: keyswitch notes and typed articulations, turned into
//!   what the patch selects articulations by.
//! - [`rig`]: Signal's rig after the sampler: its patches, switched by
//!   program changes on the timeline (on their frame) or played live.
//! - [`editor`]: its editor, Signal on the family's window: the rig's
//!   patches, the timeline, the playback version's schedule.
//! - [`replay`]: effect tails at a start: at a seek the rig is rebuilt as
//!   a play-through would have it, its delays and reverbs ringing (a
//!   setting, on by default).
//! - [`patch`]: which patch it plays.
//!
//! The contract is `docs/specs/clap-timeline-notes.md`.

pub mod articulation;
pub mod editor;
pub mod live;
pub mod patch;
pub mod plugin;
pub mod replay;
pub mod rig;
pub mod timeline;

#[cfg(test)]
mod tests;

nice_plug::nice_export_clap!(plugin::SignalClap);
