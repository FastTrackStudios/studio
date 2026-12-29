//! The macros a track starts with. A song's tracks have effects and nobody
//! made macros for them: what a page of macros shows then is a **set**, one
//! for each kind of track (a kick, a voice, the drum bus), made from the
//! effects that are on it.
//!
//! - **The sets are files** (`library/`): `kick.styx` names a kick's macros,
//!   `_macros.styx` says what each of them moves, `_phases.styx` which phase
//!   of the mix an effect belongs to. Anyone can write one ([`Sets::add`]).
//!   An EQ's regions are the instrument's own (`eq-regions`): a kick's
//!   Weight, a voice's Air.
//! - **Nothing is written by looking.** [`Sets::page`] offers what the track
//!   doesn't have yet, beside the macros it has; [`Cell::turned`] is what
//!   turning one writes, the first time with the macro itself.
//! - **Nothing sounds different until one is turned.** Each starts where its
//!   effect is: the knob where the first value lies between its two ends, all
//!   values as they are.

#![forbid(unsafe_code)]

mod aim;
mod bands;
mod details;
mod find;
mod library;
mod page;
mod phases;
mod place;

pub use self::details::Detail;
pub use self::library::{BadFile, GENERAL, Set, Sets};
pub use self::page::{Added, Cell, LOW_CUT, Page, REGION, Shown};
pub use self::phases::{Folder, Folders};
pub use self::place::{Inside, Place};

#[cfg(test)]
mod tests;
