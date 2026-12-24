//! Does the job of `carrier` for a web page: the page reaches a machine's
//! relay (`lan-carrier`'s, behind its pass) through a [`Gateway`] on that
//! machine, over one WebSocket. The gateway joins the relay as the page's
//! peer, with the pass the page brings, and carries frames both ways
//! ([`wire`]); the relay checks the pass as for any peer.
//!
//! ```text
//!  page: WebCarrier ⇄ Socket ══wss══▶ Gateway ──join(peer, pass)──▶ the relay ──▶ its peers
//! ```
//!
//! A [`WebCarrier`] is plain state (what arrived, what is to go), so it is
//! `Send + Sync` like every carrier; whatever owns the socket hands it the
//! frames that arrive ([`WebCarrier::heard`]) and sends what is queued
//! ([`WebCarrier::take_outgoing`]): the page's `Socket` (a browser has one
//! thread), or [`connect`]'s thread natively.
//!
//! A page on `https` may only open `wss://` to another host (Safari also
//! for `localhost`), so the gateway listens on 127.0.0.1 and a TLS front
//! with a real certificate faces the network (`docs/web.md`, "Live mode").
//!
//! Only an assembly depends on it.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use carrier::{Carrier, CarrierError, Event, PeerId, To};

pub mod wire;

#[cfg(not(target_arch = "wasm32"))]
mod gateway;
#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(not(target_arch = "wasm32"))]
pub use self::gateway::{Gateway, Join};
#[cfg(not(target_arch = "wasm32"))]
pub use self::native::{NativeLink, connect, wait_for_pongs};

#[cfg(target_arch = "wasm32")]
mod browser;
#[cfg(target_arch = "wasm32")]
pub use self::browser::{Socket, open};

use wire::{Down, Up};

#[derive(Default)]
struct Shared {
    peers: BTreeSet<PeerId>,
    events: Vec<Event>,
    outgoing: Vec<Vec<u8>>,
    /// Pings in flight: token → when sent (the clock's ms).
    pings: BTreeMap<u64, f64>,
    next_ping: u64,
    /// The last ping's round trip, ms.
    round_trip: Option<f64>,
    pongs: u64,
    /// Why the connection ended, once it has.
    closed: Option<String>,
}

/// A page's carrier into a relay (see the crate's docs).
#[derive(Clone)]
pub struct WebCarrier {
    me: PeerId,
    max: usize,
    shared: Arc<Mutex<Shared>>,
}

impl WebCarrier {
    /// The carrier the gateway let in as `me`, messages up to `max` bytes.
    #[must_use]
    pub fn welcomed(me: PeerId, max: usize) -> WebCarrier {
        WebCarrier {
            me,
            max,
            shared: Arc::default(),
        }
    }

    fn shared(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A frame from the gateway, taken in (at `now_ms` on the owner's clock,
    /// for a pong's round trip).
    pub fn heard(&self, frame: &[u8], now_ms: f64) {
        let mut shared = self.shared();
        match Down::decode(frame) {
            Some(Down::Joined(peer)) => {
                if peer != self.me && shared.peers.insert(peer) {
                    shared.events.push(Event::Joined { peer });
                }
            }
            Some(Down::Left(peer)) => {
                if shared.peers.remove(&peer) {
                    shared.events.push(Event::Left { peer });
                }
            }
            Some(Down::Received { from, bytes }) => shared.events.push(Event::Received { from, bytes }),
            Some(Down::Refused(why)) => shared.closed = Some(why),
            Some(Down::Pong(token)) => {
                if let Some(sent) = shared.pings.remove(&token) {
                    shared.round_trip = Some(now_ms - sent);
                }
                shared.pongs += 1;
            }
            // A second welcome, or a frame a newer gateway speaks: nothing to do.
            Some(Down::Welcome { .. }) | None => {}
        }
    }

    /// The connection ended (`why`): every peer is gone.
    pub fn closed(&self, why: &str) {
        let mut shared = self.shared();
        let gone: Vec<PeerId> = std::mem::take(&mut shared.peers).into_iter().collect();
        shared.events.extend(gone.into_iter().map(|peer| Event::Left { peer }));
        shared.closed.get_or_insert_with(|| why.to_owned());
    }

    /// Why the connection ended, if it has.
    #[must_use]
    pub fn ended(&self) -> Option<String> {
        self.shared().closed.clone()
    }

    /// The frames to send, oldest first.
    #[must_use]
    pub fn take_outgoing(&self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.shared().outgoing)
    }

    /// Ask the gateway for a pong (sent with the next frames), at `now_ms`.
    /// The gateway answers after everything sent before it, and after
    /// handing on what had reached it by then.
    pub fn ping(&self, now_ms: f64) -> u64 {
        let mut shared = self.shared();
        shared.next_ping += 1;
        let token = shared.next_ping;
        shared.pings.insert(token, now_ms);
        shared.outgoing.push(Up::Ping(token).encode());
        token
    }

    /// The last ping's round trip to the gateway and back, ms: the control
    /// link's, not the audio's.
    #[must_use]
    pub fn round_trip_ms(&self) -> Option<f64> {
        self.shared().round_trip
    }

    /// Pongs heard so far.
    #[must_use]
    pub fn pongs(&self) -> u64 {
        self.shared().pongs
    }
}

impl Carrier for WebCarrier {
    fn me(&self) -> PeerId {
        self.me
    }

    fn peers(&self) -> Vec<PeerId> {
        self.shared().peers.iter().copied().collect()
    }

    fn max_message(&self) -> usize {
        self.max
    }

    fn send(&self, to: To, bytes: Vec<u8>) -> Result<(), CarrierError> {
        if bytes.len() > self.max {
            return Err(CarrierError::TooLarge {
                bytes: bytes.len(),
                max: self.max,
            });
        }
        let mut shared = self.shared();
        let frame = match to {
            To::Peer(peer) if !shared.peers.contains(&peer) => return Err(CarrierError::NoSuchPeer { peer }),
            To::Peer(peer) => Up::ToPeer { peer, bytes }.encode(),
            To::Everyone => Up::ToEveryone(bytes).encode(),
        };
        shared.outgoing.push(frame);
        Ok(())
    }

    fn receive(&self) -> Vec<Event> {
        std::mem::take(&mut self.shared().events)
    }
}

#[cfg(test)]
mod tests {
    mod conformance;

    use super::*;

    #[test]
    fn peers_come_and_go_as_the_gateway_says_and_a_close_is_everyone_leaving() {
        let carrier = WebCarrier::welcomed(PeerId(9), 1024);
        carrier.heard(&Down::Joined(PeerId(1)).encode(), 0.0);
        carrier.heard(&Down::Joined(PeerId(1)).encode(), 0.0);
        carrier.heard(&Down::Joined(PeerId(9)).encode(), 0.0);
        carrier.heard(
            &Down::Received {
                from: PeerId(1),
                bytes: vec![5],
            }
            .encode(),
            0.0,
        );
        assert_eq!(
            carrier.receive(),
            [
                Event::Joined { peer: PeerId(1) },
                Event::Received {
                    from: PeerId(1),
                    bytes: vec![5]
                }
            ],
            "once each, never itself"
        );
        assert_eq!(carrier.peers(), [PeerId(1)]);
        carrier.closed("the gateway went");
        assert_eq!(carrier.receive(), [Event::Left { peer: PeerId(1) }]);
        assert_eq!(carrier.ended().as_deref(), Some("the gateway went"));
    }

    #[test]
    fn sends_are_queued_as_frames_and_refused_as_the_contract_says() {
        let carrier = WebCarrier::welcomed(PeerId(9), 4);
        carrier.heard(&Down::Joined(PeerId(1)).encode(), 0.0);
        assert_eq!(
            carrier.send(To::Peer(PeerId(2)), vec![1]),
            Err(CarrierError::NoSuchPeer { peer: PeerId(2) })
        );
        assert_eq!(
            carrier.send(To::Everyone, vec![0; 5]),
            Err(CarrierError::TooLarge { bytes: 5, max: 4 })
        );
        carrier.send(To::Peer(PeerId(1)), vec![1]).expect("there");
        carrier.send(To::Everyone, vec![2]).expect("everyone");
        assert_eq!(
            carrier.take_outgoing(),
            [
                Up::ToPeer {
                    peer: PeerId(1),
                    bytes: vec![1]
                }
                .encode(),
                Up::ToEveryone(vec![2]).encode()
            ]
        );
        assert!(carrier.take_outgoing().is_empty());
    }

    #[test]
    fn a_pong_gives_the_round_trip() {
        let carrier = WebCarrier::welcomed(PeerId(9), 4);
        let token = carrier.ping(100.0);
        assert_eq!(carrier.take_outgoing(), [Up::Ping(token).encode()]);
        carrier.heard(&Down::Pong(token).encode(), 112.5);
        assert_eq!(carrier.round_trip_ms(), Some(12.5));
        assert_eq!(carrier.pongs(), 1);
    }

    #[test]
    fn a_refusal_is_kept_in_words() {
        let carrier = WebCarrier::welcomed(PeerId(9), 4);
        carrier.heard(&Down::Refused("its pass isn't this session's".into()).encode(), 0.0);
        assert_eq!(carrier.ended().as_deref(), Some("its pass isn't this session's"));
    }
}
