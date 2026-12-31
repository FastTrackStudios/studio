//! The audio editor's lanes as painted widgets: a waveform a mic on one
//! time axis with its slices' edges and fades, every hit a line through
//! all of them, a ruler in bars and in seconds over it.
//!
//! Two layers, so a frame costs what changed: [`Lanes`] paints a [`Sheet`]
//! (what the project holds, in project seconds) where a [`Camera`] looks,
//! and only again when either moves; [`Over`] paints what moves by itself
//! (the playhead, the line under the pointer, a rubber band).
//!
//! Waveforms are read a chunk of columns at a time, at a power of two
//! seconds a column, and kept ([`Traces`]): a scroll, a zoom within a level
//! and a slice moved or slipped read nothing again.
//!
//! [`Camera`]: audio_editor::Camera

mod paint;
mod sheet;
mod spectrum;
#[cfg(test)]
mod tests;
mod trace;
mod widget;

pub use paint::{Beat, HIT_ROW, Painted, RULER, beats, fx_badge, head_height, line_height, line_y, paint, paint_over};
pub use sheet::{Class, Hit, Inks, Lane, Live, Marked, Marking, Marquee, Move, Piece, Ridden, Sheet, Standing};
pub use spectrum::{Heard, Run, Spectra, Spectral};
pub use trace::{Read, Trace, Traces};
pub use widget::{Aim, Arrived, EditorReport, Held, Lanes, Layered, Meter, Over, Painter};
