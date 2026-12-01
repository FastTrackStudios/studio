//! Showcase: scripted people using Studio's windows, filmed.
//!
//! - [`script`]: a script is data (Styx): who is in the session, and timed
//!   steps, each something a person does, naming what they do it on.
//! - [`point`]: what can be pointed at, by name. Each view crate gives its
//!   own [`point::Word`]s beside its markup; a window gathers them in a
//!   [`point::Vocabulary`]. Nothing here names a view.
//! - The windows themselves are `headless-window`'s (any Dioxus root laid
//!   out and drawn by Blitz on the CPU, sent real pointer and key events).
//! - [`runner`]: a script on a room of windows, on a clock it steps.
//! - [`film`]: shrink, crop, compose, the pointer; PNG, GIF and APNG out.
//! - [`chrome`]: the frame around each window (who, theme, what they're
//!   doing, a badge for a step done behind the UI's back) and the looks.
//! - [`diff`]: whether two pictures look different.
//! - [`gallery`]: the named shots, as data.

pub mod chrome;
pub mod diff;
pub mod film;
pub mod gallery;
pub mod point;
pub mod runner;
pub mod script;
