//! A show cooked into DMX, and the player of what's cooked.
//!
//! The cue engine (`light-show`, `light-playback`) and the colour solve
//! (`dmx-encode`) allocate as they evaluate: hash maps of attribute
//! values, the selections, tricks and steps of every recipe, an iterative
//! solve per fixture. Rather than run them on the real-time thread, the
//! show is **cooked** on the control side, the way `midi-item-player`
//! turns items into a schedule there: every DMX frame of the timeline is
//! played through the cue engine exactly as old Studio's lighting runtime
//! played it, encoded, and kept as a full state every few frames plus the
//! channels each frame changes ([`Schedule`]). The real-time side
//! ([`Player`]) only reads that: it follows the transport's timeline and
//! writes each frame's changes on the frame it starts on, allocating
//! nothing.
//!
//! - [`stage`]: what a show plays against (patch, groups, rig, palettes,
//!   profile, role bindings), from a venue folder or from the project.
//! - [`list`]: a cue list following the transport, cooked.
//! - [`items`]: lighting items' clips, cooked.
//! - [`schedule`], [`player`]: the cooked frames and their playback.

pub mod cooked;
pub mod cooker;
pub mod hand;
pub mod items;
pub mod list;
pub mod live;
pub mod live_items;
pub mod player;
pub mod schedule;
pub mod stage;
pub mod tick;

pub use list::{ListCook, ListPlayer, cook_list};
pub use cooked::{CHUNK, Cooked};
pub use cooker::{Cooker, Publish, Source};
pub use player::{HandTake, Player};
pub use schedule::{Builder, Change, MAX_UNIVERSES, Schedule};
pub use stage::{Stage, StageError};
