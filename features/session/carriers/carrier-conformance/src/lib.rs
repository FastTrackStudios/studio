//! The carrier contract's promises, as tests any [`Carrier`] can run.
//!
//! A carrier is checked through a [`Rig`]: one network, a way to put a peer
//! on it, and a way to let what was sent arrive. Leaving is dropping the
//! carrier. The fake delivers at once; a real carrier would wait in
//! `settle` for what's in flight, without sleeping a fixed time. Nothing
//! here touches a real network.
//!
//! An implementation runs them all with one line in a test file:
//!
//! ```ignore
//! carrier_conformance::suite!(MyRig::default);
//! ```

use carrier::{Carrier, CarrierError, Event, PeerId, To};

/// One network of one kind of carrier, under test.
pub trait Rig {
    type Carrier: Carrier;

    /// Put peer `peer` on the network.
    fn join(&mut self, peer: PeerId) -> Self::Carrier;

    /// Return once what has been sent so far has arrived.
    fn settle(&mut self);
}

fn received(events: Vec<Event>) -> Vec<(PeerId, Vec<u8>)> {
    events
        .into_iter()
        .filter_map(|event| match event {
            Event::Received { from, bytes } => Some((from, bytes)),
            Event::Joined { .. } | Event::Left { .. } => None,
        })
        .collect()
}

/// Bytes sent to one peer reach that peer and nobody else.
pub fn sent_to_one_peer_reaches_only_them<R: Rig>(mut rig: R) {
    let (a, b, c) = (rig.join(PeerId(1)), rig.join(PeerId(2)), rig.join(PeerId(3)));
    rig.settle();
    for carrier in [&a, &b, &c] {
        carrier.receive();
    }
    a.send(To::Peer(PeerId(2)), vec![1, 2, 3]).expect("b is there");
    rig.settle();
    assert_eq!(received(b.receive()), [(PeerId(1), vec![1, 2, 3])]);
    assert!(received(c.receive()).is_empty(), "c wasn't sent it");
    assert!(received(a.receive()).is_empty(), "nor the sender");
}

/// Bytes sent to everyone reach every other peer, and not the sender.
pub fn sent_to_everyone_reaches_everyone_else<R: Rig>(mut rig: R) {
    let carriers: Vec<R::Carrier> = (1..=4).map(|n| rig.join(PeerId(n))).collect();
    rig.settle();
    carriers.iter().for_each(|carrier| drop(carrier.receive()));
    carriers[0].send(To::Everyone, vec![9]).expect("to everyone");
    rig.settle();
    assert!(received(carriers[0].receive()).is_empty(), "not the sender");
    for carrier in &carriers[1..] {
        assert_eq!(received(carrier.receive()), [(PeerId(1), vec![9])], "peer {:?}", carrier.me());
    }
}

/// Bytes arrive whole, from nothing to the largest a message may be, and
/// `receive` hands each over once.
pub fn bytes_arrive_whole_and_once<R: Rig>(mut rig: R) {
    let (a, b) = (rig.join(PeerId(1)), rig.join(PeerId(2)));
    let max = a.max_message();
    assert!(
        max >= carrier::SMALLEST_MAX_MESSAGE,
        "a carrier takes at least {} bytes",
        carrier::SMALLEST_MAX_MESSAGE
    );
    let largest: Vec<u8> = (0..max).map(|n| (n % 251) as u8).collect();
    rig.settle();
    b.receive();
    a.send(To::Peer(PeerId(2)), Vec::new()).expect("nothing is a message");
    a.send(To::Peer(PeerId(2)), largest.clone()).expect("the largest is a message");
    rig.settle();
    let got = received(b.receive());
    assert_eq!(got.len(), 2);
    assert!(got.contains(&(PeerId(1), Vec::new())));
    assert!(got.contains(&(PeerId(1), largest)), "the largest arrived whole");
    assert!(b.receive().is_empty(), "handed over once");
}

/// A song longer than one message goes in several at once (`session-link`'s
/// parts): each arrives, however many of the largest that is.
pub fn many_of_the_largest_at_once_all_arrive<R: Rig>(mut rig: R) {
    const MESSAGES: u8 = 7;
    let (a, b) = (rig.join(PeerId(1)), rig.join(PeerId(2)));
    let max = a.max_message();
    rig.settle();
    b.receive();
    for n in 0..MESSAGES {
        a.send(To::Peer(PeerId(2)), vec![n; max]).expect("one more is taken");
    }
    rig.settle();
    let mut got: Vec<(u8, usize)> = received(b.receive()).iter().map(|(_, bytes)| (bytes[0], bytes.len())).collect();
    got.sort_unstable();
    assert_eq!(got, (0..MESSAGES).map(|n| (n, max)).collect::<Vec<_>>());
}

/// Everyone hears a peer come and go, and a newcomer hears who was there.
pub fn everyone_hears_peers_come_and_go<R: Rig>(mut rig: R) {
    let a = rig.join(PeerId(1));
    let b = rig.join(PeerId(2));
    rig.settle();
    assert!(a.receive().contains(&Event::Joined { peer: PeerId(2) }));
    assert!(
        b.receive().contains(&Event::Joined { peer: PeerId(1) }),
        "the newcomer hears who was there"
    );
    let c = rig.join(PeerId(3));
    rig.settle();
    let mut peers = a.peers();
    peers.sort();
    assert_eq!(peers, [PeerId(2), PeerId(3)]);
    assert_eq!(c.me(), PeerId(3));
    drop(b);
    rig.settle();
    assert!(a.receive().contains(&Event::Left { peer: PeerId(2) }));
    assert!(c.receive().contains(&Event::Left { peer: PeerId(2) }));
    assert_eq!(a.peers(), [PeerId(3)]);
}

/// Sending to a peer who isn't there, or more than a message holds, is
/// refused.
pub fn sending_to_nobody_or_too_much_is_refused<R: Rig>(mut rig: R) {
    let a = rig.join(PeerId(1));
    rig.settle();
    assert_eq!(
        a.send(To::Peer(PeerId(7)), vec![1]),
        Err(CarrierError::NoSuchPeer { peer: PeerId(7) })
    );
    assert_eq!(
        a.send(To::Peer(PeerId(1)), vec![1]),
        Err(CarrierError::NoSuchPeer { peer: PeerId(1) }),
        "not to itself"
    );
    let max = a.max_message();
    assert_eq!(
        a.send(To::Everyone, vec![0; max + 1]),
        Err(CarrierError::TooLarge { bytes: max + 1, max })
    );
}

/// Every promise above as a `#[test]` of its own, in a module called
/// `conformance`. Give it a way to make a rig: `Fn() -> impl Rig`. One call
/// per test file.
#[macro_export]
macro_rules! suite {
    ($new:expr) => {
        /// The carrier contract's promises (`carrier-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn sent_to_one_peer_reaches_only_them() {
                $crate::sent_to_one_peer_reaches_only_them(($new)());
            }

            #[test]
            fn sent_to_everyone_reaches_everyone_else() {
                $crate::sent_to_everyone_reaches_everyone_else(($new)());
            }

            #[test]
            fn bytes_arrive_whole_and_once() {
                $crate::bytes_arrive_whole_and_once(($new)());
            }

            #[test]
            fn many_of_the_largest_at_once_all_arrive() {
                $crate::many_of_the_largest_at_once_all_arrive(($new)());
            }

            #[test]
            fn everyone_hears_peers_come_and_go() {
                $crate::everyone_hears_peers_come_and_go(($new)());
            }

            #[test]
            fn sending_to_nobody_or_too_much_is_refused() {
                $crate::sending_to_nobody_or_too_much_is_refused(($new)());
            }
        }
    };
}
