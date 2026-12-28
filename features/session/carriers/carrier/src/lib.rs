//! A carrier moves bytes between the devices in a session, and knows
//! nothing else: not what a frame is, not what a document is. To a session
//! it's two channels, bytes out and bytes in, and a list of who's there.
//!
//! - [`Carrier`]: the service every transport of bytes offers. daw-lite's
//!   are a WebSocket to the engine (browser tabs), iroh-gossip (desktops
//!   and the engine) and a `Vec` (tests); old Studio's were a Unix socket,
//!   a WebSocket with the engine's token, and a direct iroh dial.
//! - [`Event`]: what a carrier hands up: a peer came, a peer went, bytes
//!   arrived.
//! - [`Connection`]: whether this device shares its session, has joined
//!   someone's, or is alone, with its actions ([`ConnectionAction`]) and
//!   rule ([`Connection::apply`]): old `SESSION_TOGETHER_SHARE`, `_JOIN`
//!   and `_LEAVE` (share, connect, disconnect).
//! - [`ConnectionStatus`]: what the collaboration control shows of it: the
//!   connection, how many others are on it, and why the last share or
//!   connect failed (old `SESSION_TOGETHER`'s `status` and `error`).
//!
//! **What every carrier promises** (`carrier-conformance`): bytes sent to
//! one peer reach that peer and nobody else; bytes sent to everyone reach
//! every other peer and not the sender; bytes arrive whole, from empty to
//! the carrier's largest; everyone hears a peer come and go; and sending to
//! a peer who isn't there, or more than the largest message, is refused.
//! Order and delivery are *not* promised: gossip loses and reorders, and
//! the session repairs (`sync`'s version exchange).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{boxed::Box, string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

mod status;

pub use self::status::ConnectionStatus;

/// The most one message holds on old Studio's relay (`FRAME`, 8 MiB): a
/// carrier may take more, never less, so a session splits nothing smaller.
pub const SMALLEST_MAX_MESSAGE: usize = 8 * 1024 * 1024;

/// A device on the carrier, as the carrier knows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct PeerId(pub u64);

/// Where bytes go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum To {
    /// One peer.
    Peer(PeerId),
    /// Every peer but this one.
    Everyone,
}

/// What a carrier hands up, in the order it happened here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    /// A peer is there: one that came, or (for a newcomer) one that already was.
    Joined { peer: PeerId },
    /// A peer went: left, or lost.
    Left { peer: PeerId },
    /// Bytes from a peer.
    Received { from: PeerId, bytes: Vec<u8> },
}

/// Why a carrier refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum CarrierError {
    #[error("peer {} isn't there", peer.0)]
    NoSuchPeer { peer: PeerId },
    #[error("{bytes} bytes is more than the {max} this carrier sends in one message")]
    TooLarge { bytes: usize, max: usize },
    #[error("the carrier has closed")]
    Closed,
    #[error("already in a session: leave it first")]
    AlreadyConnected,
    #[error("not in a session")]
    NotConnected,
    #[error("that invite is empty")]
    NoInvite,
    /// Only this machine is reached: an invite is `127.0.0.1:<port>`, or a
    /// socket on this machine (`unix:<absolute path>`).
    #[error("only a session on this machine (127.0.0.1:<port>, or unix:<socket>) can be joined from here")]
    NotLoopback,
    /// The session at the invite turned this device away, and why.
    #[error("the session refused this device: {reason}")]
    Refused { reason: Refusal },
    /// The session at the invite didn't answer, or this device couldn't
    /// share (no free port).
    #[error("couldn't reach that session: {why}")]
    Unreachable { why: String },
}

/// Why a session on this machine turned a device away (a socket carrier's
/// door): nothing is said to a device without the session's pass but this.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    /// It came without the session's pass.
    #[error("it brought no pass")]
    NoToken,
    /// Its pass isn't this session's.
    #[error("its pass isn't this session's")]
    WrongToken,
    /// It runs as another user than the session's (or the socket, or its
    /// folder, belongs to another user).
    #[error("it isn't the session's user")]
    WrongOwner,
    /// The socket's folder or the pass's file can be read by others.
    #[error("the session's folder isn't private to its user")]
    NotPrivate,
}

/// Where a session on this machine is, from its invite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Local {
    /// A relay on 127.0.0.1, at this port.
    Loopback(u16),
    /// A Unix socket, at this absolute path.
    Socket(String),
}

/// A transport of bytes between the devices in one session.
#[architect::service]
pub trait Carrier {
    /// This device.
    #[traced(skip)]
    fn me(&self) -> PeerId;

    /// Every other peer there now.
    #[traced(skip)]
    fn peers(&self) -> Vec<PeerId>;

    /// The most bytes one message may hold: at least [`SMALLEST_MAX_MESSAGE`].
    #[traced(skip)]
    fn max_message(&self) -> usize;

    /// Send `bytes` to one peer or to everyone else. `Ok` means it's on its
    /// way, not that it arrived.
    fn send(&self, to: To, bytes: Vec<u8>) -> Result<(), CarrierError>;

    /// Everything that happened since the last call, oldest first.
    #[traced(skip)]
    fn receive(&self) -> Vec<Event>;
}

/// What a peer may do, as whatever carries its messages vouches for it: never
/// its own word.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Standing {
    /// One of the document's own people.
    #[default]
    Member,
    /// Let in to edit, by a link: the document's file isn't theirs to write.
    Edits,
    /// Let in to look on.
    Looks,
}

impl PeerId {
    /// How many authors' numbers, from its own on, are one device's: each copy
    /// it makes of a document is by the next.
    pub const AUTHORS: u64 = 1024;

    /// Whether `author`, of a document's changes, is this device.
    #[must_use]
    pub fn is_author(self, author: u64) -> bool {
        author.wrapping_sub(self.0) < Self::AUTHORS
    }
}

/// Tells what a peer may do.
pub type Standings = alloc::sync::Arc<dyn Fn(PeerId) -> Standing + Send + Sync>;

/// Where a device's carriers come from: sharing its session (a place others
/// join, and this device's carrier into it) or joining someone's by invite.
/// The assembly names one (a relay on 127.0.0.1); a session host asks it
/// on `share` and `connect`.
pub trait Network: Send + Sync {
    /// Share a session: others join at the invite while what's kept lives.
    ///
    /// # Errors
    ///
    /// [`CarrierError::Unreachable`] when there's no place to share from.
    fn share(&self, me: PeerId) -> Result<Shared, CarrierError>;

    /// `me`'s carrier into the session at `invite`.
    ///
    /// # Errors
    ///
    /// [`CarrierError::NotLoopback`] for an invite beyond this machine,
    /// [`CarrierError::Unreachable`] when nothing answers there.
    fn connect(&self, invite: &Invite, me: PeerId) -> Result<CarrierRef, CarrierError>;

    /// Whether an invite is one this network could reach, before anything is
    /// left for it.
    ///
    /// # Errors
    ///
    /// [`CarrierError::NoInvite`], [`CarrierError::NotLoopback`].
    fn reaches(&self, invite: &Invite) -> Result<(), CarrierError> {
        invite.local().map(drop)
    }
}

/// A session being shared: how others reach it, this device's carrier
/// into it, and what keeps it going (dropping it stops the sharing).
pub struct Shared {
    pub invite: Invite,
    pub carrier: CarrierRef,
    pub keep: Box<dyn core::any::Any + Send + Sync>,
}

/// How to reach someone's session: old Studio's ticket
/// (`fts-session:<endpoint>/<set>/<pass>`) or a room's link. It may hold a
/// pass, which is presented, never shown: its `Debug` hides it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct Invite(pub String);

impl Invite {
    /// An invite to a session on this machine: `127.0.0.1:<port>`.
    pub fn loopback(port: u16) -> Invite {
        Invite(alloc::format!("127.0.0.1:{port}"))
    }

    /// An invite to a session on a Unix socket: `unix:<absolute path>`. It
    /// holds no pass: the pass is handed over beside it (`socket-carrier`).
    pub fn socket(path: &str) -> Invite {
        Invite(alloc::format!("unix:{path}"))
    }

    /// Where on this machine the session is.
    ///
    /// # Errors
    ///
    /// [`CarrierError::NoInvite`] when it's empty, [`CarrierError::NotLoopback`]
    /// when it's neither `127.0.0.1:<port>` nor `unix:<absolute path>`.
    pub fn local(&self) -> Result<Local, CarrierError> {
        match self.0.trim().strip_prefix("unix:") {
            Some(path) if path.starts_with('/') => Ok(Local::Socket(path.into())),
            Some(_) => Err(CarrierError::NotLoopback),
            None => self.loopback_port().map(Local::Loopback),
        }
    }

    /// The port of a session on this machine, the only kind reached from
    /// here: nothing beyond 127.0.0.1.
    ///
    /// # Errors
    ///
    /// [`CarrierError::NoInvite`] when it's empty, [`CarrierError::NotLoopback`]
    /// when it isn't `127.0.0.1:<port>`.
    pub fn loopback_port(&self) -> Result<u16, CarrierError> {
        let text = self.0.trim();
        if text.is_empty() {
            return Err(CarrierError::NoInvite);
        }
        text.strip_prefix("127.0.0.1:")
            .and_then(|port| port.parse::<u16>().ok())
            .filter(|port| *port != 0)
            .ok_or(CarrierError::NotLoopback)
    }
}

impl core::fmt::Debug for Invite {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Invite(… {} characters)", self.0.chars().count())
    }
}

/// Whether this device's session is shared, joined, or its own.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Connection {
    /// On its own.
    #[default]
    Alone,
    /// Sharing its session with whoever has its invite.
    Sharing,
    /// In someone else's session.
    Joined { invite: Invite },
}

impl Connection {
    /// The connection after `action`, or why it's refused.
    pub fn apply(&self, action: &ConnectionAction) -> Result<Connection, CarrierError> {
        match (self, action) {
            (Connection::Alone, ConnectionAction::Share) => Ok(Connection::Sharing),
            (Connection::Alone, ConnectionAction::Connect { invite }) => {
                if invite.0.trim().is_empty() {
                    return Err(CarrierError::NoInvite);
                }
                Ok(Connection::Joined { invite: invite.clone() })
            }
            (Connection::Sharing | Connection::Joined { .. }, ConnectionAction::Share | ConnectionAction::Connect { .. }) => {
                Err(CarrierError::AlreadyConnected)
            }
            (Connection::Sharing | Connection::Joined { .. }, ConnectionAction::Disconnect) => Ok(Connection::Alone),
            (Connection::Alone, ConnectionAction::Disconnect) => Err(CarrierError::NotConnected),
        }
    }
}

/// Everything anyone can do to this device's connection. As JSON
/// `{"action": "connect", "invite": "fts-session:…"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ConnectionAction {
    /// Share this session: anyone with its invite may join (old
    /// `SESSION_TOGETHER_SHARE`).
    Share,
    /// Connect to someone's session by its invite (old
    /// `SESSION_TOGETHER_JOIN`, `ROOM_JOIN`'s link). Joining as a person
    /// is `session`'s `join`, once connected.
    Connect { invite: Invite },
    /// Leave the shared session, or stop sharing it. What was edited
    /// together stays in the document.
    Disconnect,
}

/// The JSON Schema of [`ConnectionAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(ConnectionAction)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use std::{format, string::ToString};

    use super::*;

    fn invite(text: &str) -> Invite {
        Invite(text.to_string())
    }

    #[test]
    fn sharing_and_leaving() {
        let shared = Connection::Alone.apply(&ConnectionAction::Share).unwrap();
        assert_eq!(shared, Connection::Sharing);
        assert_eq!(shared.apply(&ConnectionAction::Disconnect), Ok(Connection::Alone));
    }

    #[test]
    fn joining_by_an_invite_and_leaving() {
        let joined = Connection::Alone
            .apply(&ConnectionAction::Connect {
                invite: invite("fts-session:abc/def/pass"),
            })
            .unwrap();
        assert_eq!(
            joined,
            Connection::Joined {
                invite: invite("fts-session:abc/def/pass")
            }
        );
        assert_eq!(joined.apply(&ConnectionAction::Disconnect), Ok(Connection::Alone));
    }

    #[test]
    fn connecting_twice_leaving_alone_and_empty_invites_are_refused() {
        let join = ConnectionAction::Connect { invite: invite("x") };
        assert_eq!(Connection::Sharing.apply(&join), Err(CarrierError::AlreadyConnected));
        assert_eq!(
            Connection::Sharing.apply(&ConnectionAction::Share),
            Err(CarrierError::AlreadyConnected)
        );
        assert_eq!(
            Connection::Joined { invite: invite("x") }.apply(&ConnectionAction::Share),
            Err(CarrierError::AlreadyConnected)
        );
        assert_eq!(
            Connection::Alone.apply(&ConnectionAction::Disconnect),
            Err(CarrierError::NotConnected)
        );
        assert_eq!(
            Connection::Alone.apply(&ConnectionAction::Connect { invite: invite(" ") }),
            Err(CarrierError::NoInvite)
        );
    }

    #[test]
    fn only_this_machine_is_reached() {
        assert_eq!(Invite::loopback(4100).loopback_port(), Ok(4100));
        assert_eq!(invite(" 127.0.0.1:80 ").loopback_port(), Ok(80));
        for elsewhere in [
            "192.168.1.4:4100",
            "example.com:4100",
            "127.0.0.2:4100",
            "[::1]:4100",
            "127.0.0.1",
            "127.0.0.1:0",
            "127.0.0.1:70000",
        ] {
            assert_eq!(invite(elsewhere).loopback_port(), Err(CarrierError::NotLoopback), "{elsewhere}");
        }
        assert_eq!(invite("  ").loopback_port(), Err(CarrierError::NoInvite));
        assert_eq!(
            Invite::socket("/run/user/1/s.sock").local(),
            Ok(Local::Socket("/run/user/1/s.sock".into()))
        );
        assert_eq!(Invite::loopback(4100).local(), Ok(Local::Loopback(4100)));
        for elsewhere in ["unix:relative.sock", "unix:", "192.168.1.4:4100"] {
            assert_eq!(invite(elsewhere).local(), Err(CarrierError::NotLoopback), "{elsewhere}");
        }
    }

    #[test]
    fn a_refusal_says_why_in_its_own_words() {
        let refused = CarrierError::Refused {
            reason: Refusal::WrongToken,
        };
        assert_eq!(
            serde_json::to_value(&refused).unwrap(),
            serde_json::json!({"error": "refused", "reason": "wrong_token"})
        );
        assert!(refused.to_string().contains("pass"));
    }

    #[test]
    fn an_invite_never_shows_its_pass() {
        let shown = format!("{:?}", invite("fts-session:abc/def/secret-pass"));
        assert!(!shown.contains("secret"), "{shown}");
    }

    #[test]
    fn as_json() {
        let action: ConnectionAction = serde_json::from_str(r#"{"action": "connect", "invite": "fts-session:a/b/c"}"#).unwrap();
        assert_eq!(
            action,
            ConnectionAction::Connect {
                invite: invite("fts-session:a/b/c")
            }
        );
        assert_eq!(
            serde_json::to_value(CarrierError::NoSuchPeer { peer: PeerId(4) }).unwrap(),
            serde_json::json!({"error": "no_such_peer", "peer": 4})
        );
    }
}
