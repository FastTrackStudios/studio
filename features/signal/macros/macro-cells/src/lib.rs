//! Macros as tiles: a grid of [`MacroCell`]s in one [`MacroCells`], the
//! whole of each its control. Signal's macro bar and a phone's macro page
//! draw the same ones.
//!
//! - **A cell reads one of four ways** ([`Reads`]): a level fills from the
//!   left, and 0 is off; a wet knob has its normal level in the middle, the
//!   stretch past it hatched; a relative one fills either way from its rest;
//!   a value says its own ("+3.0 dB").
//! - **Slid sideways it turns**, two and a half cells for the whole way. In a
//!   page that scrolls (`scrolls`) a finger that goes up or down is the
//!   page's. Pressed twice it goes back to rest; with Alt, its value is typed
//!   ([`typed`]).
//! - **What a pointer does is plain values** (`gesture`): [`MacroCells`]
//!   only hands it the events. It hears them over itself; a page that hears
//!   its whole window's (Signal's drag bus) goes on telling it from there
//!   ([`Follow`]).
//! - **Its colours are the page's**, from `--cell-ink`, `--cell-ink-2`,
//!   `--cell-ink-3`, `--cell-ground`, `--cell-ground-held`, `--cell-ring`,
//!   `--cell-tick`, `--cell-meter-open` and `--cell-meter-shut`, set on
//!   [`MacroCells`] or above it; Signal's where they aren't. The font is
//!   what's around it. How it looks is all in `cell`.

#![forbid(unsafe_code)]

mod cell;
mod cells;
mod gesture;
mod knob;

pub use self::cell::{MacroCell, Size};
pub use self::cells::{Follow, MacroCells};
pub use self::gesture::Turn;
pub use self::knob::{Knob, Reads, colour, colour_at, readout, typed};

#[cfg(test)]
mod tests;
#[cfg(test)]
mod window;
