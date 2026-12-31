//! The parts Session's windows, dialogs and panels are made of: one
//! button, one row of joined choices, one tick, one field, one head, one
//! dialog. `README.md` says which to use where, and why these values.
//!
//! The window's root mounts [`Parts`] once (the sheet every part's class is
//! in). Colours, sizes and the font come from there: a window gives none of
//! its own, and never names a font (`sans-serif` is another face on Linux
//! than the window's own).
//!
//! A press with the pointer leaves the keys where they were: a part answers
//! Enter and Space, and shows its ring, only once the keyboard went to it.

mod dialog;
mod field;
mod list;
mod press;
#[cfg(test)]
mod tests;

pub use dialog::{Corner, Corners, Dialog, Head};
pub use field::Field;
pub use list::{ListHead, ListRow, counted, matches};
pub use press::{Button, Choices, Close, Item, Tick, Tone};

use dioxus::prelude::*;

/// The colours, for what a window draws itself (a plot, a list of its own).
pub mod look {
    /// Behind everything: a window's ground, a well, a field.
    pub const GROUND: &str = "#111214";
    /// A side list, a strip.
    pub const PANEL: &str = "#16171a";
    /// A card, a dialog.
    pub const CARD: &str = "#1b1c20";
    /// A button at rest, a chosen row.
    pub const RAISED: &str = "#26282d";
    /// The same with the pointer on it.
    pub const HOVER: &str = "#31343a";
    /// Every line and edge.
    pub const LINE: &str = "#2a2c31";
    pub const TEXT: &str = "#e8e9ec";
    /// Second to the text: a label, a unit, a hint.
    pub const SECOND: &str = "#969eab";
    /// What's on, and a window's one main button.
    pub const LIT: &str = "#3b82f6";
    pub const GOOD: &str = "#22c55e";
    pub const WARN: &str = "#f59e0b";
    pub const BAD: &str = "#ef4444";
}

/// The parts' sheet: mounted once, in a window's root.
#[component]
pub fn Parts() -> Element {
    rsx! { style { {include_str!("window_parts.css")} } }
}
