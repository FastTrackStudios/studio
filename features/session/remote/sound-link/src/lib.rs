//! Carries `sound-stream` between two machines over iroh: QUIC, straight
//! from one to the other where the networks between them allow it, else
//! through a relay that passes on what it can't read.
//!
//! - [`device`]: this device's endpoint, one for everything it speaks, with
//!   a key that lasts ([`device::key`]).
//! - [`home`]: sends the mix to whoever is let in. One stream each, reliable
//!   and in order; each reads the mix at its own pace, so one that's slow or
//!   gone costs the others and the engine nothing.
//! - [`away`]: the listener's end; [`listening`]: for as long as it's wanted,
//!   whatever the line does.
//! - [`guests`]: those who come by a link: an endpoint of the link's own that
//!   answers them alone, and only once they've proved they have it.
//!
//! What a connection may do is settled by the name it asks for
//! ([`SOUND`]): one that came for sound has no way to say anything else.
//! Nothing here listens until [`home::Home::answer`] is handed a connection.
//!
//! Only an assembly depends on it.
#![forbid(unsafe_code)]

pub mod away;
pub mod device;
pub mod guests;
pub mod home;
pub mod listening;
mod steady;
mod wire;

/// The protocol a listener's connection asks for.
pub const SOUND: &[u8] = b"fts/session/sound/1";
/// The one asked for by whoever comes by a link, at that link's endpoint. The
/// same sound, once they've proved they have it ([`guests`]).
pub const LISTEN: &[u8] = b"fts/session/listen/1";

/// Why there's no sound between here and there.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LinkError {
    #[error("this device couldn't open its end: {why}")]
    NoEndpoint { why: String },
    #[error("this device's key couldn't be kept: {why}")]
    NoKey { why: String },
    #[error("that machine didn't answer: {why}")]
    Unreachable { why: String },
    #[error("that machine didn't let this device in")]
    NotLetIn,
    #[error("this link has ended")]
    Over,
    #[error("as many people are listening as can")]
    Full,
    #[error("the line dropped: {why}")]
    Dropped { why: String },
    #[error(transparent)]
    Garbled(#[from] sound_stream::StreamError),
}

/// How two machines are joined just now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    Direct,
    /// Through a relay, which can't read what it passes on.
    Relay,
}

/// The line between two machines, as it is now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Line {
    pub route: Route,
    pub round_trip: std::time::Duration,
}

/// The line `connection` uses now: the one it has settled on, or after a drop,
/// till it settles again, one it has.
#[must_use]
pub fn line(connection: &iroh::endpoint::Connection) -> Option<Line> {
    let paths = connection.paths();
    let path = paths.iter().find(|path| path.is_selected()).or_else(|| paths.iter().next());
    path.map(|path| Line {
        route: if path.is_relay() { Route::Relay } else { Route::Direct },
        round_trip: path.rtt(),
    })
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests;
