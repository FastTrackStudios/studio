//! Editing time by rows: the grid that follows the zoom ([`grid`]), razor
//! edit areas ([`razor`]) and the view gestures the arrangement and the
//! Editor share ([`gestures`]).
//!
//! The editing state the views share (the cursors and the time selection,
//! what is selected, the clipboard) was old `daw-timeline`'s, re-exported
//! here; it's moved in as modules of its own ([`cursor`], [`select`],
//! [`clipboard`]) under the same paths. (Who is selecting what, in the
//! song's units, is the `timeline` contract's Presence; these are the
//! views' working copies.)
//!
//! Moved from old Studio (`6985ad98f`): `kit/timeline` and
//! `core/proto/daw-timeline`. The `TIMELINE_*` action group (`actions`,
//! old architect's action macro) did not move: old architect isn't on
//! rewrite.

pub mod camera;
pub mod clipboard;
pub mod cursor;
pub mod drag;
pub mod gestures;
pub mod glyph;
pub mod grid;
pub mod hit;
pub mod input;
pub mod mouse;
pub mod razor;
pub mod rows;
pub mod scroll;
pub mod select;
pub mod snap;
pub mod time;
pub mod zoom;
