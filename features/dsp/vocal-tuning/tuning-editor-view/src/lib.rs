//! The note editor on screen: the takes of a voice as Melodyne lays them
//! out, a blob a note.
//!
//! - **What it opens** is the selected audio item's track: every item that
//!   plays on it, so a comped voice is tuned as one line.
//! - **Every gesture** is decided by [`tuning_editor`] and drawn while it's
//!   held from the actions it would make; letting go sends them to the
//!   window as one [`Edit::Items`].
//! - **What it draws** is painted on the canvas alone: a drag, a scroll and
//!   the playhead render nothing.
//! - **No key is the editor's**: the keymap binds them in the `tuning`
//!   context to `tuning_editor.*`, which the window hands to the editor's
//!   [`TuningRemote`].

mod bar;
mod grid;
mod paint;
mod remote;
#[cfg(test)]
mod tests;
mod view;

use item::{ItemAction, ItemId};
use tuning_editor::TuningView;

pub use paint::{Inks, KEYS, Score, paint, paint_keys};
pub use remote::TuningRemote;
pub use view::{Heard, TuningEditor};

/// The keymap's context for its keys.
pub const CONTEXT: &str = "tuning";

/// What the editor asks of its window.
#[derive(Debug, Clone, PartialEq)]
pub enum Edit {
    View(TuningView),
    /// One undo step.
    Items(Vec<ItemAction>),
    /// Hear these items and write their notes down: the engine's, off the
    /// window's thread.
    Hear(Vec<ItemId>),
    /// The pitch and loudness sung in an item's recording, to be put in the
    /// editor's [`Heard`] when it comes.
    Sung(ItemId),
    Seek(f64),
    Play,
    Stop,
    Refused(String),
}
