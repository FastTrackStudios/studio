//! An editing tool, and the geometry it works over: the one interface every
//! tool is written against, built in, shipped in a theme's profile,
//! scripted or an extension's (#1138).
//!
//! - [`Geometry`]: what a view publishes of what it draws, as [`Anchor`]s
//!   in its own coordinates, nested by `parent` (an item in a lane, a note
//!   in an item), with the [`Axis`] maps it has (time across, pitch down),
//!   replaced whole on scroll, zoom, resize and every edit. The same anchors
//!   serve overlays and annotations (#981). Nothing here knows tracks,
//!   lanes, staves or time: a view names its own things.
//! - [`Tool`]: what a tool draws over the view now ([`Mark`]s, pages of the
//!   look a theme may replace) and what it says to each [`Input`]
//!   ([`Out`]): a cursor, a preview of what letting go would do, the
//!   actions to commit as one undo step, or nothing.
//! - [`Profile`]: which tool a press takes up, by what it lands on and the
//!   keys held; data a theme may ship.
//!
//! The arrangement's own gestures (`timeline-view-model`'s `drag`) are the
//! first tools on it; the Keyflow editor's input modes the next.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod geometry;
mod profile;
mod tool;

pub use self::geometry::{Along, Anchor, Axis, Geometry, Name, Point, Rect, Value};
pub use self::profile::{Pick, Profile, Trigger};
pub use self::tool::{Button, Held, Hit, Input, Mark, Out, Tool};
