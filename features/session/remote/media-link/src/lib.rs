//! Carries a song's recordings to another of a person's computers, over iroh
//! (`media-transfer` says which, and in what order).
//!
//! - [`home`]: gives what the open song plays, and nothing else, to a device
//!   that may edit it.
//! - [`away`]: fetches what isn't here into the song's folder.
//!
//! A file is known by what's in it. It's written beside its place as
//! `.<hash>.part`, and only takes its name once all of it is there and is what
//! it was said to be. A line that breaks, or this computer turned off, loses
//! nothing: the rest is asked for from there on.
//!
//! What a connection may do is settled by the key it proved. Nothing here
//! listens: connections are handed in. Only an assembly depends on it.
#![forbid(unsafe_code)]

pub mod away;
pub mod home;
mod wire;

/// The protocol a connection for recordings asks for.
pub const MEDIA: &[u8] = b"fts/session/media/1";

/// Closed because the door is.
const NOT_LET_IN: u32 = 1;
const DONE: u32 = 0;

/// Bytes read, sent and written at once.
const PIECE: usize = 64 * 1024;

#[cfg(test)]
mod tests;
