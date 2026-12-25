//! Does the job of `carrier` over a document on Drive: everyone who has the
//! document open is on the carrier, and what they send each other travels as
//! the document's presence, which the node hands on to all of them and never
//! stores. The document itself stays empty: it is a place to meet, named by
//! what is edited there ([`room`]).
//!
//! ```text
//!  DriveCarrier ⇄ its owner ⇄ drive-client ══/sync══▶ the node ══▶ everyone in the document
//! ```
//!
//! A [`DriveCarrier`] is plain state (what arrived, what is to go), so it is
//! `Send + Sync` like every carrier; whatever owns the Drive connection (a
//! page's `web-drive-access`, a native event loop) hands it what is heard
//! ([`DriveCarrier::heard`], [`DriveCarrier::left`]), says when the connection
//! is there or cut, and sends what is queued ([`DriveCarrier::take_outgoing`]).
//!
//! The node keeps each one's last word for whoever comes next, so a newcomer
//! hears who is there. What is sent while the connection is cut is dropped,
//! never queued: the session asks again for what it lacks (`sync`'s version
//! exchange).
//!
//! Only an assembly depends on it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use carrier::{Carrier, CarrierError, Event, PeerId, To};

mod wire;

#[cfg(test)]
mod tests;

use wire::{Assembling, Piece};

/// The most one message holds.
const MAX_MESSAGE: usize = 16 * 1024 * 1024;

/// The document on Drive where whoever edits `path` (in `org`'s tree) meets.
#[must_use]
pub fn room(org: &str, path: &str) -> String {
    format!("{org}/studio:room:{path}")
}

#[derive(Default)]
struct Shared {
    online: bool,
    /// Who is behind each of the node's connections, and what of a message of
    /// theirs in pieces has come. Several share one when they are on another
    /// node, linked to ours; and one device may have two for a moment: its
    /// old one, not yet missed, and its new.
    connections: BTreeMap<u64, BTreeMap<PeerId, Assembling>>,
    events: Vec<Event>,
    outgoing: Vec<String>,
    messages: u64,
}

impl Shared {
    fn peers(&self) -> BTreeSet<PeerId> {
        self.connections.values().flat_map(BTreeMap::keys).copied().collect()
    }

    /// `connection` is no longer there: a device behind it has left when it
    /// has no other.
    fn gone(&mut self, connection: u64) {
        let behind = self.connections.remove(&connection).unwrap_or_default();
        let still = self.peers();
        let left = behind.into_keys().filter(|peer| !still.contains(peer));
        self.events.extend(left.map(|peer| Event::Left { peer }));
    }
}

/// A device in a document on Drive (see the crate's docs).
#[derive(Clone)]
pub struct DriveCarrier {
    me: PeerId,
    shared: Arc<Mutex<Shared>>,
}

impl DriveCarrier {
    /// `me` in a room, its connection not there yet.
    #[must_use]
    pub fn new(me: PeerId) -> DriveCarrier {
        DriveCarrier {
            me,
            shared: Arc::default(),
        }
    }

    fn shared(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The node has let us in (again): we say we are here.
    pub fn online(&self) {
        let mut shared = self.shared();
        if !std::mem::replace(&mut shared.online, true) {
            shared.outgoing.push(Piece::here(self.me).encode());
        }
    }

    /// The connection was cut: everyone is out of reach until it is back.
    pub fn cut(&self) {
        let mut shared = self.shared();
        shared.online = false;
        shared.outgoing.clear();
        let gone = shared.peers();
        shared.connections.clear();
        shared.events.extend(gone.into_iter().map(|peer| Event::Left { peer }));
    }

    /// Whether the connection is there.
    #[must_use]
    pub fn is_online(&self) -> bool {
        self.shared().online
    }

    /// `said` by the node's `connection` in our document. What isn't a
    /// carrier's (an older or newer app's presence) is passed over.
    pub fn heard(&self, connection: u64, said: &str) {
        let Some(piece) = Piece::decode(said) else { return };
        // Our own old connection, not yet missed by the node.
        if piece.from == self.me {
            return;
        }
        let mut shared = self.shared();
        let known = shared.peers().contains(&piece.from);
        let from = piece.from;
        let ours = piece.to.is_none_or(|to| to == self.me);
        let assembling = shared.connections.entry(connection).or_default().entry(from).or_default();
        let whole = if ours { assembling.take(piece, MAX_MESSAGE) } else { None };
        if !known {
            shared.events.push(Event::Joined { peer: from });
            // A link between nodes tells a newcomer of one device behind it,
            // so each says for itself that it is here.
            if shared.online {
                shared.outgoing.push(Piece::here(self.me).encode());
            }
        }
        if let Some(bytes) = whole {
            shared.events.push(Event::Received { from, bytes });
        }
    }

    /// The node's `connection` left the document.
    pub fn left(&self, connection: u64) {
        self.shared().gone(connection);
    }

    /// What to say in the document, oldest first.
    #[must_use]
    pub fn take_outgoing(&self) -> Vec<String> {
        std::mem::take(&mut self.shared().outgoing)
    }
}

impl Carrier for DriveCarrier {
    fn me(&self) -> PeerId {
        self.me
    }

    fn peers(&self) -> Vec<PeerId> {
        self.shared().peers().into_iter().collect()
    }

    fn max_message(&self) -> usize {
        MAX_MESSAGE
    }

    fn send(&self, to: To, bytes: Vec<u8>) -> Result<(), CarrierError> {
        if bytes.len() > MAX_MESSAGE {
            return Err(CarrierError::TooLarge {
                bytes: bytes.len(),
                max: MAX_MESSAGE,
            });
        }
        let mut shared = self.shared();
        let to = match to {
            To::Everyone => None,
            To::Peer(peer) if shared.peers().contains(&peer) => Some(peer),
            To::Peer(peer) => return Err(CarrierError::NoSuchPeer { peer }),
        };
        // Nobody to hear it.
        if !shared.online || shared.connections.is_empty() {
            return Ok(());
        }
        shared.messages += 1;
        let message = shared.messages;
        shared
            .outgoing
            .extend(wire::pieces(self.me, to, message, &bytes).map(|piece| piece.encode()));
        Ok(())
    }

    fn receive(&self) -> Vec<Event> {
        std::mem::take(&mut self.shared().events)
    }
}
