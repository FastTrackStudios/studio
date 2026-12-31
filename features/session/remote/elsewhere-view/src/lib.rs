//! A song on another of a person's computers, on whatever they hold: a
//! browser, a phone, a laptop. The engine is there; the song's copy, its
//! views and the ears are here (`docs/devices-and-modes.md`, "The engine on
//! another computer").
//!
//! - [`There`] and [`line`]: that computer and how the line is, in words.
//! - [`Computers`]: the list of them, what each has, and pairing by a code.
//! - [`People`]: who else is in the song, each to follow.
//! - [`Song`]: the song as every view's [`view_shell::Source`], its playhead
//!   and meters what is heard here, not what's playing there.
//! - [`Shapes`]: what its recordings look like, asked for as they're drawn.
//!
//! What reaches that computer, and what sounds here, is the app's: a
//! [`Way`].
#![forbid(unsafe_code)]

mod computers;
#[cfg(all(test, not(target_family = "wasm")))]
mod drawn;
mod library;
pub use library::Library;
mod people;
mod shapes;
mod song;
mod there;
mod unsent;

pub use computers::{Account, Computers, Do, Known, Pairing, SongLine, sentence, tempo};
pub use people::{Go, People};
pub use session_people::Here;
pub use shapes::Shapes;
pub use song::{Song, Way};
pub use there::{Line, There, line};
pub use unsent::Unsent;

/// The set a song elsewhere is in on a phone's or a browser's pages: a word
/// that says nothing about it, for an address bar has it.
pub const SET: &str = "another-computer";
