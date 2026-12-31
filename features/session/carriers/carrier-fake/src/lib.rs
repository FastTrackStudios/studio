//! A carrier for tests: peers on one in-memory network. What's sent is in
//! the receiver's inbox at once, so nothing waits; told to, the network
//! loses a share of the bytes sent (never a peer coming or going), the way
//! gossip does, so a session's repair is tested against real loss.
//!
//! It keeps the contract's promises (`carrier-conformance`).

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use carrier::{Carrier, CarrierError, Event, PeerId, SMALLEST_MAX_MESSAGE, To};

/// One network. Clone it to hand it round; every clone is the same network.
#[derive(Clone, Default)]
pub struct FakeNetwork {
    inner: Arc<Mutex<Net>>,
}

#[derive(Default)]
struct Net {
    /// Every peer's events not yet received.
    inboxes: BTreeMap<PeerId, Vec<Event>>,
    /// Lose one message in this many (0: none), by a seeded generator.
    lose_one_in: u64,
    random: u64,
    /// How many messages were lost.
    lost: u64,
    /// Those whose line is cut: nothing reaches them, nor leaves them.
    cut: BTreeSet<PeerId>,
}

impl Net {
    /// Whether the next message is lost.
    fn loses(&mut self) -> bool {
        if self.lose_one_in == 0 {
            return false;
        }
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        self.random.is_multiple_of(self.lose_one_in)
    }
}

impl FakeNetwork {
    /// A network that delivers everything.
    pub fn new() -> FakeNetwork {
        FakeNetwork::default()
    }

    /// A network that loses one message in `one_in`, in an order fixed by `seed`.
    pub fn losing(one_in: u64, seed: u64) -> FakeNetwork {
        let network = FakeNetwork::default();
        {
            let mut net = network.net();
            net.lose_one_in = one_in;
            net.random = seed.max(1);
        }
        network
    }

    /// Nothing that holds the lock can panic, so a poisoned lock still holds a good network.
    fn net(&self) -> MutexGuard<'_, Net> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Put `peer` on the network: everyone there hears it came, and it
    /// hears who was there.
    pub fn join(&self, peer: PeerId) -> FakeCarrier {
        let mut net = self.net();
        let there: Vec<PeerId> = net.inboxes.keys().copied().collect();
        for inbox in net.inboxes.values_mut() {
            inbox.push(Event::Joined { peer });
        }
        net.inboxes
            .insert(peer, there.into_iter().map(|peer| Event::Joined { peer }).collect());
        FakeCarrier {
            me: peer,
            network: self.clone(),
        }
    }

    /// Cut `peer`'s line: nobody is told, and all that's sent over it is lost
    /// until it's [healed](FakeNetwork::heal).
    pub fn cut(&self, peer: PeerId) {
        self.net().cut.insert(peer);
    }

    /// `peer`'s line is as it was. What was lost meanwhile stays lost.
    pub fn heal(&self, peer: PeerId) {
        self.net().cut.remove(&peer);
    }

    /// How many events wait to be received, everyone's together.
    pub fn waiting(&self) -> usize {
        self.net().inboxes.values().map(Vec::len).sum()
    }

    /// How many messages the network has lost.
    pub fn lost(&self) -> u64 {
        self.net().lost
    }
}

/// The network as a [`carrier::Network`]: one session, which sharing and
/// connecting both join (the invite is `127.0.0.1:4100`, checked as a real
/// network checks one: nothing beyond this machine).
impl carrier::Network for FakeNetwork {
    fn share(&self, me: PeerId) -> Result<carrier::Shared, CarrierError> {
        Ok(carrier::Shared {
            invite: carrier::Invite::loopback(4100),
            carrier: std::sync::Arc::new(self.join(me)),
            keep: Box::new(()),
        })
    }

    fn connect(&self, invite: &carrier::Invite, me: PeerId) -> Result<carrier::CarrierRef, CarrierError> {
        invite.loopback_port()?;
        Ok(std::sync::Arc::new(self.join(me)))
    }
}

/// One peer on a [`FakeNetwork`]. Dropping it is leaving.
pub struct FakeCarrier {
    me: PeerId,
    network: FakeNetwork,
}

impl Drop for FakeCarrier {
    fn drop(&mut self) {
        let mut net = self.network.net();
        net.inboxes.remove(&self.me);
        for inbox in net.inboxes.values_mut() {
            inbox.push(Event::Left { peer: self.me });
        }
    }
}

impl Carrier for FakeCarrier {
    fn me(&self) -> PeerId {
        self.me
    }

    fn peers(&self) -> Vec<PeerId> {
        self.network.net().inboxes.keys().copied().filter(|peer| *peer != self.me).collect()
    }

    fn max_message(&self) -> usize {
        SMALLEST_MAX_MESSAGE
    }

    fn send(&self, to: To, bytes: Vec<u8>) -> Result<(), CarrierError> {
        if bytes.len() > SMALLEST_MAX_MESSAGE {
            return Err(CarrierError::TooLarge {
                bytes: bytes.len(),
                max: SMALLEST_MAX_MESSAGE,
            });
        }
        let mut net = self.network.net();
        let targets: Vec<PeerId> = match to {
            To::Peer(peer) if peer != self.me && net.inboxes.contains_key(&peer) => vec![peer],
            To::Peer(peer) => return Err(CarrierError::NoSuchPeer { peer }),
            To::Everyone => net.inboxes.keys().copied().filter(|peer| *peer != self.me).collect(),
        };
        for target in targets {
            if net.cut.contains(&self.me) || net.cut.contains(&target) || net.loses() {
                net.lost += 1;
                continue;
            }
            if let Some(inbox) = net.inboxes.get_mut(&target) {
                inbox.push(Event::Received {
                    from: self.me,
                    bytes: bytes.clone(),
                });
            }
        }
        Ok(())
    }

    fn receive(&self) -> Vec<Event> {
        self.network.net().inboxes.get_mut(&self.me).map(std::mem::take).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    mod conformance;
    mod session;

    use super::*;

    #[test]
    fn a_losing_network_loses_about_its_share() {
        let network = FakeNetwork::losing(5, 7);
        let (a, b) = (network.join(PeerId(1)), network.join(PeerId(2)));
        for n in 0..1_000_u32 {
            a.send(To::Peer(PeerId(2)), n.to_le_bytes().to_vec()).expect("b is there");
        }
        let arrived = b.receive().iter().filter(|event| matches!(event, Event::Received { .. })).count() as u64;
        assert_eq!(arrived + network.lost(), 1_000);
        assert!((150..250).contains(&network.lost()), "about a fifth: {}", network.lost());
    }
}
