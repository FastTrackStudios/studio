//! An instrument made of layered sounds: a drum kit, or a keyboard.
//!
//! An [`Instrument`] has [`Part`]s: the drums of a kit, or one part under
//! all the keys. A part answers its [`Hit`]s (the head, the rim, a
//! keyboard's whole range) and plays its [`Layer`]s together. Each layer has
//! a [`Source`] (which recording it plays) and, apart from it,
//! [`LayerSettings`] of its own: swapping the recording keeps the settings.
//!
//! Every edit is an [`Action`], decided by one pure [`Instrument::apply`];
//! [`History`] makes them undoable, one step a gesture. [`Saved`] is the
//! form it's kept in. A [`Sound`] is one there is to choose from.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod action;
mod error;
mod history;
mod instrument;
mod saved;
mod shelf;
#[cfg(test)]
mod tests;

pub use action::{Action, LayerChange, PartChange};
pub use error::{LayersError, Setting};
pub use history::{Gesture, History, STEPS};
pub use instrument::{
    Cut, Hit, HitSound, Instrument, Layer, LayerId, LayerSettings, Length, MAX_LAYERS, MAX_PARTS, MicRoute, OUTPUTS, OnHits, Part, PartId,
    Source,
};
pub use saved::{FORMAT, Saved};
pub use shelf::{Articulation, Sound};
