//! The editor with no window: what it draws and what each gesture sends,
//! as pure functions of plain values. Everything the view does is here, so
//! everything it does is tested here.

pub mod bar;
pub mod beside;
pub mod camera;
pub mod cursor;
pub mod dense;
pub mod entry;
pub mod gesture;
pub mod grid;
pub mod heard;
pub mod index;
pub mod inline;
pub mod lane_draw;
pub mod lanes;
pub mod layout;
pub mod measure;
pub mod mouse;
pub mod others;
pub mod pointer;
pub mod roll;
pub mod rows;
pub mod staff;
pub mod step;
pub mod stroke;

/// Ticks a quarter note, as a float for drawing.
pub const TPQ: f64 = midi_item::TICKS_PER_QUARTER as f64;

#[cfg(test)]
mod tests;
