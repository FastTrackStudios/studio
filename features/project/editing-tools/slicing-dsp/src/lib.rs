//! Slicing an edit lane, as ordinary item actions. Pure code: no I/O, no
//! service, no process-wide state.
//!
//! - [`render`]: the `editing` contract's render rule (`editing::render`):
//!   a placement's pieces become items on one track's edit lane.
//! - [`takes`]: the takes a source lane is made of, and where in its
//!   recording an item plays a moment.
//! - [`revert`]: a stretch of the edit lane made what the source lane is
//!   there again.
//!
//! Ported from old Studio's `engine-edit/src/hit_place.rs` and
//! `edit_revert.rs` and `daw-view/src/stretch.rs` (`6985ad98f`), where they
//! wrote the engine's `ItemOp`s with stretch markers. `item` has no stretch
//! markers: a stretched item is written as one item per marker span, each
//! at that span's rate ([`items`]).

pub mod items;
pub mod render;
pub mod revert;
pub mod seams;
pub mod takes;

#[cfg(test)]
mod tests;
