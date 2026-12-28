//! Does the job of `carrier` between machines, over iroh: QUIC straight
//! from one to the other where it can be, else through a relay that can't
//! read it.
//!
//! A star: the machine the song is on holds the [`Hub`], every other device
//! has one connection to it, and the hub passes on what's for the others,
//! as the socket carrier's relay does on one machine.
//!
//! - **Who's who is the connection's word, not the device's.** iroh proves
//!   the key a device came with; the hub's [`Door`] says which peer that
//!   key is, so nobody can call themselves someone else.
//! - A device whose line dropped comes back as the same peer, and takes the
//!   place of what's left of its old connection; what it missed, the
//!   session repairs (`sync`'s version exchange).
//! - [`SESSION`] is this protocol's name: a connection that asked for
//!   another (a listener's, for sound) never gets here.
//!
//! `send` and `receive` never wait: each connection is written by a task of
//! its own. A device that takes nothing for so long that [`MOST_WAITING`]
//! bytes wait for it is let go; it comes back when it can.
//!
//! Only an assembly depends on it.
#![forbid(unsafe_code)]

mod hub;
mod peer;
mod traffic;
mod wire;

pub use self::hub::{Door, Hub};
pub use self::peer::{IrohCarrier, join};
pub use self::traffic::Traffic;
pub use self::wire::MAX_MESSAGE;

/// The protocol a paired device's connection asks for.
pub const SESSION: &[u8] = b"fts/session/document/1";

/// Bytes that may wait for one device: four of the largest messages.
pub const MOST_WAITING: usize = 4 * MAX_MESSAGE;

#[cfg(all(test, not(target_family = "wasm")))]
mod tests;
