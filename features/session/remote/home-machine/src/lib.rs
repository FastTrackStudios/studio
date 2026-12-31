//! One person, two machines: the song is on one, home, whose engine plays
//! it; they sit at the other, whose window shows it and whose speakers
//! they hear. The sound goes one way (`sound-stream`) and the document both
//! (`iroh-carrier`); this is everything else they say.
//!
//! - [`code`]: the code one machine shows and the other is told, once, that
//!   makes them know each other, and how each proves it knows it.
//! - [`machines`]: the machines this one knows, and what each may do here.
//! - [`desk`]: which projects there are and opening one, moves of the
//!   transport, what the meters read and what the waveforms look like.
//!   [`desk::House`] is what home does about it.
//! - [`effects`]: what an effect that's looked at shows of itself.
//! - [`strips`]: what one channel measures, while its meter card is open.
//! - [`heard`]: moves and levels as they're heard: later than home made
//!   them, by as long as the sound took.
//!
//! No network here: `home-link` carries it.
#![forbid(unsafe_code)]

pub mod code;
pub mod desk;
pub mod effects;
pub mod heard;
pub mod machines;
pub mod strips;

#[cfg(test)]
mod tests;
