//! The window every app of the family opens in (the owner, 2026-12-18):
//! one shell, one structure, configured per app and per space.
//!
//! ```text
//! ┌ title strip: the lights, the app's tabs (songs, spaces), status ─────┐
//! ├ control bar: the transport, the clock, the app's own controls ───────┤
//! ├ toolbar row: the space's toolbar (a slot) ───────────────────────────┤
//! │ left panel (a slot) │ centre: the space's work │ right panel (a slot) │
//! ├ status line (a slot) ────────────────────────────────────────────────┤
//! ```
//!
//! - [`frame::Frame`] draws it, inside app-shell's `AppShell`.
//! - [`slots`]: which toolbar and panels a space declares, the parts an app
//!   registers, and every swap, show and hide as a pure function.
//! - [`bar`], [`transport`], [`song`], [`tabs`], [`title`]: the parts the
//!   bars are built of (Logic's pills, the transport, the tempo, meter and
//!   key, a tab, the strip's drag).
//! - [`steps`]: the last step on the status line, with its undo and redo.
//! - [`look`]: the bars' sizes and colours.
//!
//! Session's layout is one configuration (its bars, its dock in the
//! centre), Keyflow's another (the note-value toolbar, the palette, the
//! Text and Inspector panel); Signal's comes later.

pub mod bar;
pub mod frame;
pub mod look;
pub mod slots;
pub mod song;
pub mod steps;
pub mod tabs;
pub mod title;
pub mod transport;

#[cfg(test)]
mod tests;
