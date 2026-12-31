//! Does the job of `carrier` between machines, over iroh: QUIC straight
//! from one to the other where it can be, else through a relay that can't
//! read it.
//!
//! The song is on one machine, home, whose session its own processes share
//! already. A device elsewhere takes part as one more of them:
//!
//! - [`Tunnels`], on the device: a `carrier::Network` whose only session is
//!   home's. Each carrier it makes ([`Tunnel`]) lasts: when the line drops,
//!   everyone else has left as far as it knows, and it goes on trying until
//!   they're there again; what was missed, the session repairs (`sync`'s
//!   version exchange).
//! - [`Gate`], at home: gives each a carrier of its own into the session,
//!   and passes on what goes either way.
//!
//! Who may come in is settled by the key a connection proved ([`Door`]), and
//! what for by the protocol it asked for: one that didn't ask for
//! [`SESSION`] never gets here.
//!
//! `send` and `receive` never wait. A device that takes nothing for
//! [`TAKES_NOTHING`] while more than [`MOST_WAITING`] bytes wait for it is let
//! go; it comes back when it can. One that takes a long song slowly isn't.
//!
//! Only an assembly depends on it.
#![forbid(unsafe_code)]

#[cfg(not(target_family = "wasm"))]
mod gate;
mod traffic;
mod tunnel;
mod wire;

#[cfg(not(target_family = "wasm"))]
pub use self::gate::{Door, Gate, Inside};
pub use self::traffic::Traffic;
pub use self::tunnel::{Tunnel, Tunnels};
pub use self::wire::MAX_MESSAGE;

/// The protocol a paired device's connection asks for.
pub const SESSION: &[u8] = b"fts/session/document/1";

/// Bytes that may wait for one device: four of the largest messages.
pub const MOST_WAITING: usize = 4 * MAX_MESSAGE;
/// More than that may, as long as some of it is taken this often.
pub const TAKES_NOTHING: std::time::Duration = std::time::Duration::from_secs(10);
/// And never more than this: half a gigabyte.
pub const MOST_HELD: usize = 64 * MAX_MESSAGE;

/// Closed because the door is.
const NOT_LET_IN: u32 = 1;
const DONE: u32 = 0;

#[cfg(all(test, not(target_family = "wasm")))]
mod tests;
