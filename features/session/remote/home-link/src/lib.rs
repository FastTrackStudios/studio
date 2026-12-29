//! Carries what `home-machine` says, over iroh.
//!
//! - [`pair`]: two machines that both know a code come to know each other.
//! - [`home`]: answers a desk: the projects, moves, levels, waveforms.
//! - [`desk`]: a desk's line to home. It lasts as long as whoever holds it,
//!   and is tried again whenever it drops.
//! - [`hello`]: whether a machine is there now.
//!
//! What a connection may do is settled by the key it proved and the protocol
//! it asked for. Nothing here listens: connections are handed in.
//!
//! Only an assembly depends on it.
#![forbid(unsafe_code)]

pub mod desk;
mod frame;
pub mod hello;
#[cfg(not(target_family = "wasm"))]
pub mod home;
pub mod pair;

/// The protocol a desk's connection asks for.
pub const DESK: &[u8] = b"fts/session/desk/1";
/// And a machine's that has a code, at the endpoint the code names.
pub const PAIRING: &[u8] = b"fts/session/pairing/1";
/// One that only asks whether this machine is there.
pub const HELLO: &[u8] = b"fts/session/hello/1";

/// Closed because the door is.
const NOT_LET_IN: u32 = 1;
const DONE: u32 = 0;

/// How long the other end has to say the next thing it owes.
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(10);

#[cfg(all(test, not(target_family = "wasm")))]
mod tests;
