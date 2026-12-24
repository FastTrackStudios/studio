//! The note editor of a sung take, without its screen: a blob a note on a
//! piano grid, over the song's time.
//!
//! - [`Camera`]: where it looks. A window's own; never stored or undone.
//! - [`Take`]: an audio item, its notes and its pitch curve, laid out in the
//!   song's seconds however the item is trimmed, stretched or reversed.
//! - [`gesture`]: what a drag comes to, as [`TuningAction`]s; the preview
//!   while it's held and the edit when it's let go are the same ones.
//! - [`Hand`]: the pointer, as a tool on the tool host.
//! - [`TuningKey`]: what a key does.
//!
//! [`TuningAction`]: vocal_tuning::TuningAction

mod camera;
pub mod gesture;
mod keys;
mod pointer;
mod take;
#[cfg(test)]
mod tests;
mod view;

pub use camera::{Camera, Extent, MAX_ZOOM, ROW};
pub use keys::{Does, ToGrid, TuningKey, press};
pub use pointer::{Act, HAND, HEAD, Hand, NOTES, Scene, SceneRef, geometry, profile, wheeled};
pub use take::{Blob, Key, Picked, Sung, Take, applied, blobs, range};
pub use view::{TuningTool, TuningView};
