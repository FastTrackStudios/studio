//! The arrangement painted by itself: one Blitz custom widget that paints
//! the lanes (each row's ground, the grid, the items, the cursors) into the
//! window's GPU scene, drawn by the look's Frame pages, so every pack draws
//! it and nothing of it is a DOM node.
//!
//! Old Studio's arrangement (`views/arrangement/view/src/widget.rs` on
//! `main`) is the model, measured at 5120×1440: 1.06 ms a scroll, 0.71 ms a
//! zoom. The same three things make it cheap here:
//!
//! - **Recorded once, replayed.** Each page instance (an item at its pixel
//!   size, a row's ground at the view's width, a grid line) is recorded once
//!   into a command list ([`anyrender::Scene`]) and kept by reference; a
//!   frame places it with [`anyrender::PaintScene::append_shared`] under a
//!   translation. A scroll changes translations and nothing else. A Frame
//!   page costs tens of microseconds to record and nothing to place.
//! - **Culled.** Rows are found by a binary search on their tops, items in
//!   a row by their start; only what's on screen is placed.
//! - **Sized to the view.** A row's ground and an item longer than the view
//!   are recorded at the view's width (a margin either side), so nothing is
//!   ever laid out a song wide.
//!
//! [`Lanes`] is what's drawn (the view hands it each render; it's cheap to
//! build), [`Camera`] where the view is, [`Painter::paint`] the frame: a
//! plain function of the two, so it's tested and timed without a window.
//! [`Canvas`] mounts it in one.

mod accessible;
pub mod cursor;
mod film;
mod fits;
mod instanced;
mod meter;
mod meters;
mod model;
mod overlay;
mod paint;
mod picture;
mod record;
pub mod ruler;
mod selected;
mod wave;
mod widget;

pub use self::accessible::accessible;
pub use self::cursor::{Edits, Play};
pub use self::film::{Film, FilmDetail, Still};
pub use self::fits::Fitters;
pub use self::instanced::Instanced;
pub use self::meter::{CanvasReport, Meter};
pub use self::meters::{Knob, Levels};
pub use self::model::{
    AtHeight, Band, BandMark, Camera, Colours, Detail, Dot, Drop, Fill, Follow, Head, Hit, HitStrip, LANE_MIN_PX, Lanes, Layer,
    MOST_MOVING, MediaCurve, MeterSlot, PLAYING_PAGE, Plan, RUN_PX, Row, Run, SEAMLESS, Shown, marks_drawn,
};
pub use self::overlay::{Over, Overlay, Ride};
pub use self::paint::{Painted, Painter, Recorded, over_name};
pub use self::picture::{Chip, Face, Layer as PictureLayer, Picture, PictureDetail, Tiles, face_at, level_at};
pub use self::record::Recorders;
pub use self::ruler::{Cycle, PIN, Pin, RulerMarks, Sign};
pub use self::selected::Selected;
pub use self::wave::{Joined, Layered, Wave, WaveLayer, Waves};
pub use self::widget::{Aim, Canvas, FitInPlace};

#[cfg(test)]
mod tests;
