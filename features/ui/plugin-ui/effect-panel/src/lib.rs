//! An effect's panel: the block shown through its Pro or one of its faces
//! (face packages, `face-library`), with the switch between them.
//!
//! - [`view`]: which package a block shows, what switching does (the view
//!   and the face's algorithm, nothing else), what a face marks as set in
//!   Pro and how that is cleared. Pure.
//! - [`surface`]: one package drawn and played through frame's `Embed`:
//!   the block's values in through the face's laws, gestures out as the
//!   block's [`view::Change`]s, double-click resets, typed values, meters
//!   from the effect's analysis feeds; and whether it needs painting.
//! - [`names`]: what an equaliser's regions and its bands are called.
//! - [`ahead`]: panels made before they're drawn, off the window's thread.
//! - [`hand`]: what a window's presses, wheel and keys do to one: the
//!   standard controls first, the rest to the face.
//! - [`fingers`]: what fingers do to a picture, on a phone.
//! - `phone`: an effect on a phone, its picture over pages of knobs (`window`).

pub mod ahead;
mod bands;
mod bend;
pub mod files;
pub mod fingers;
pub mod hand;
mod hits;
pub mod levels;
mod microphones;
pub mod modulation;
#[cfg(any(feature = "window", test))]
mod motion;
pub mod names;
pub mod notes;
#[cfg(feature = "window")]
pub mod phone;
#[cfg(feature = "window")]
mod picker;
pub mod repeats;
mod rest;
pub mod surface;
mod sync;
pub mod tail;
mod turning;
pub mod view;
mod voices;
#[cfg(feature = "window")]
pub mod window;

pub use self::names::Names;
pub use self::surface::{HostBar, PanelSurface};
pub use self::view::{Change, Choice, Looks};

#[cfg(test)]
mod tests;
