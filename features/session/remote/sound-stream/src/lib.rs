//! The finished mix on its way to another machine, as pure values: nothing
//! here opens a connection, starts a thread or reads a clock.
//!
//! - [`code`]: stereo sound to bytes and back, bit for bit ([`Depth`]).
//! - [`Packet`]: a run of frames on home's device clock, with where the song
//!   is ([`Place`]). The clock numbers them: a packet that doesn't start
//!   where the last one ended says so by itself.
//! - [`message`]: the few things the two ends say to each other. A listener
//!   can say nothing but [`message::Listener`]: there is no message that
//!   edits, plays, or asks what song it is.
//! - [`Playout`]: the listener's buffer, which finds the shortest delay the
//!   line allows and never changes a sample.
#![forbid(unsafe_code)]

mod bits;
pub mod code;
pub mod message;
mod packet;
mod playout;

pub use self::code::Depth;
pub use self::packet::{Packet, Place};
pub use self::playout::{Buffer, Played, Playout};

/// Bytes that don't say what they should.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum StreamError {
    #[error("the bytes end too early")]
    Short,
    #[error("the bytes don't make sense")]
    Garbled,
    #[error("the other end speaks version {theirs} of this, not {ours}")]
    Version { theirs: u8, ours: u8 },
}

#[cfg(test)]
mod tests;
