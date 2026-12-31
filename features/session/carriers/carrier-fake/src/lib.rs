//! A carrier for tests: peers on one in-memory network. What's sent is in
//! the receiver's inbox at once, so nothing waits; told to, the network
//! loses a share of the bytes sent (never a peer coming or going), the way
//! gossip does, so a session's repair is tested against real loss. A
//! [faulty](FakeNetwork::faulty) one repeats and delays them too, by a clock
//! the test moves ([`FakeNetwork::step`]), and any can be split in parts.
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

/// What a network does wrong, each by chance from its seed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Faults {
    /// One message in this many is lost (0: none).
    pub lose_one_in: u64,
    /// One in this many comes twice (0: none).
    pub twice_one_in: u64,
    /// How long one takes, at least and at most: with room between them, a
    /// later one may overtake it.
    pub delay_ms: (u64, u64),
}

/// A message on its way.
struct Flying {
    from: PeerId,
    to: PeerId,
    bytes: Vec<u8>,
}

#[derive(Default)]
struct Net {
    /// Every peer's events not yet received.
    inboxes: BTreeMap<PeerId, Vec<Event>>,
    faults: Faults,
    /// The seeded generator's.
    random: u64,
    now_ms: u64,
    /// By when they arrive, then as they were sent.
    flying: BTreeMap<(u64, u64), Flying>,
    sent: u64,
    /// How many messages were lost.
    lost: u64,
    /// Those whose line is cut: nothing reaches them, nor leaves them.
    cut: BTreeSet<PeerId>,
    /// Pairs that don't reach each other, each both ways round.
    apart: BTreeSet<(PeerId, PeerId)>,
}

impl Net {
    fn next(&mut self) -> u64 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        self.random
    }

    /// Whether the next is one in `one_in`.
    fn is_one_in(&mut self, one_in: u64) -> bool {
        one_in != 0 && self.next().is_multiple_of(one_in)
    }

    fn is_way(&self, from: PeerId, to: PeerId) -> bool {
        !self.cut.contains(&from) && !self.cut.contains(&to) && !self.apart.contains(&(from, to))
    }

    fn send(&mut self, message: Flying) {
        if !self.is_way(message.from, message.to) || self.is_one_in(self.faults.lose_one_in) {
            self.lost += 1;
            return;
        }
        if self.is_one_in(self.faults.twice_one_in) {
            self.fly(Flying {
                bytes: message.bytes.clone(),
                ..message
            });
        }
        self.fly(message);
    }

    fn fly(&mut self, message: Flying) {
        let (least, most) = self.faults.delay_ms;
        if most == 0 {
            return self.arrives(message);
        }
        let takes = least + self.next() % (most.saturating_sub(least) + 1);
        self.sent += 1;
        self.flying.insert((self.now_ms + takes, self.sent), message);
    }

    /// At whoever is still there.
    fn arrives(&mut self, message: Flying) {
        let Flying { from, to, bytes } = message;
        if let Some(inbox) = self.inboxes.get_mut(&to) {
            inbox.push(Event::Received { from, bytes });
        }
    }
}

impl FakeNetwork {
    /// A network that delivers everything.
    pub fn new() -> FakeNetwork {
        FakeNetwork::default()
    }

    /// A network that loses one message in `one_in`, in an order fixed by `seed`.
    pub fn losing(one_in: u64, seed: u64) -> FakeNetwork {
        let faults = Faults {
            lose_one_in: one_in,
            ..Faults::default()
        };
        FakeNetwork::faulty(faults, seed)
    }

    /// One with these `faults`, each time as `seed` has it.
    pub fn faulty(faults: Faults, seed: u64) -> FakeNetwork {
        let network = FakeNetwork::default();
        {
            let mut net = network.net();
            net.faults = faults;
            net.random = seed.max(1);
        }
        network
    }

    /// `ms` go by: what was due by then has arrived.
    pub fn step(&self, ms: u64) {
        let mut net = self.net();
        net.now_ms += ms;
        let later = net.now_ms.saturating_add(1);
        let on_its_way = net.flying.split_off(&(later, 0));
        for message in std::mem::replace(&mut net.flying, on_its_way).into_values() {
            net.arrives(message);
        }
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

    /// Nothing goes between `these` and `those`, though each still reaches its
    /// own. What's on its way still arrives.
    pub fn partition(&self, these: &[PeerId], those: &[PeerId]) {
        let mut net = self.net();
        for this in these {
            for that in those {
                net.apart.extend([(*this, *that), (*that, *this)]);
            }
        }
    }

    /// Every line is as it was.
    pub fn heal_all(&self) {
        let mut net = self.net();
        net.cut.clear();
        net.apart.clear();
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
            net.send(Flying {
                from: self.me,
                to: target,
                bytes: bytes.clone(),
            });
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

    fn heard(peer: &FakeCarrier) -> Vec<Vec<u8>> {
        let bytes = |event| match event {
            Event::Received { bytes, .. } => Some(bytes),
            _ => None,
        };
        peer.receive().into_iter().filter_map(bytes).collect()
    }

    #[test]
    fn a_message_arrives_when_its_due_and_a_later_one_may_overtake_it() {
        let faults = Faults {
            delay_ms: (10, 100),
            ..Faults::default()
        };
        let network = FakeNetwork::faulty(faults, 7);
        let (a, b) = (network.join(PeerId(1)), network.join(PeerId(2)));
        for n in 0..50 {
            a.send(To::Everyone, vec![n]).expect("b is there");
        }
        network.step(9);
        assert!(heard(&b).is_empty());
        network.step(91);
        let came = heard(&b);
        assert_eq!(came.len(), 50);
        assert!(!came.is_sorted());
    }

    #[test]
    fn those_apart_reach_their_own_until_its_healed() {
        let network = FakeNetwork::faulty(
            Faults {
                twice_one_in: 1,
                ..Faults::default()
            },
            1,
        );
        let [a, b, c] = [1, 2, 3].map(|peer| network.join(PeerId(peer)));
        network.partition(&[a.me()], &[b.me()]);
        a.send(To::Everyone, vec![1]).expect("they're there");
        assert_eq!((heard(&b).len(), heard(&c).len(), network.lost()), (0, 2, 1));
        network.heal_all();
        network.cut(c.me());
        a.send(To::Everyone, vec![2]).expect("they're there");
        assert_eq!((heard(&b).len(), heard(&c).len()), (2, 0));
        network.heal(c.me());
        a.send(To::Everyone, vec![3]).expect("they're there");
        assert_eq!(heard(&c).len(), 2);
    }
}
