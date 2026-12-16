//! A show worked out live: each DMX frame evaluated when it's due, from
//! the show as it is now and the time, allocating nothing.
//!
//! - [`stage`]: what a show plays against (patch, groups, rig, palettes,
//!   profile, role bindings), from a venue folder or from the project.
//! - [`live`]: a cue list following the transport, with hand takes over
//!   it ([`live::Lights`]); [`live_items`]: a track's lighting items
//!   ([`live_items::ItemLights`]). Each is built on the control side (what
//!   time doesn't change, worked out once) and evaluated per frame.
//! - [`tick`]: where frames are evaluated (the lighting tick: a thread of
//!   its own, inline for an offline render, or by hand) and how each
//!   reaches the wire on its exact sample (the processor's `Stamp`).
//! - [`list`], [`items`]: the old runtime's per-frame sequences, frame by
//!   frame from the start (no longer on any playing path): the oracles the
//!   live evaluators are tested against, frame for frame.
//! - [`matricks`]: a lighting item's MAtricks (an effect's tricks, trick
//!   preset and timing, a clip's phase and fan) as the cue engine plays
//!   them, for both.
//! - [`per_frame`]: effects played per frame by a runtime the stage
//!   carries (the effect library's Luau `frame` and `phaser` files).

pub mod items;
pub mod list;
pub mod live;
pub mod live_items;
pub mod matricks;
pub mod per_frame;
pub mod stage;
pub mod tick;

pub use list::{ListCook, ListPlayer};
pub use stage::{Stage, StageError};

#[cfg(test)]
mod tests;
