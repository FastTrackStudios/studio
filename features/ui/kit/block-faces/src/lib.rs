//! Which frame face a block wears, and what its controls are on the block.
//!
//! The faces (`plugin-faces`, `rig-faces/faces.json`) are drawn once; a
//! block is edited through one wherever it is shown:
//!
//! - [`choice`]: the face a block of a kind, set up as it is (its
//!   algorithm, its name, its capture), wears, from the manifest; each
//!   face's versions for other rooms, and the one that fills a box.
//! - [`binding`]: which of the face's controls is which of the block's
//!   parameters, and how a value converts each way.
//! - `surface` (feature `face-surface`): a block's face from its markup,
//!   drawn on the CPU and played by a pointer, its edits the block's (a
//!   browser's FX row).
//! - `editor` (feature `plugin-editor`): a block's face as a plug-in's
//!   editor (nice-plug's `EmbeddedEditor`), its edits the block's values.
//!
//! Signal's FX row (`signal-live-view`) draws the face live in its window;
//! an effect's plug-in build shows the same face as its editor.

pub mod binding;
pub mod choice;
#[cfg(feature = "plugin-editor")]
pub mod editor;
#[cfg(feature = "face-surface")]
pub mod surface;
