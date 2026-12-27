//! The loopback carrier keeps the contract's promises, over real sockets
//! on 127.0.0.1. Settling waits on the traffic counts, never a fixed time.

use std::time::Duration;

use crate::{LoopbackCarrier, Relay, Traffic, join_counted};
use carrier::PeerId;

struct Loopback {
    relay: Relay,
    traffic: Traffic,
}

impl Default for Loopback {
    fn default() -> Loopback {
        let traffic = Traffic::default();
        Loopback {
            relay: Relay::start_counted(traffic.clone()).expect("a relay on 127.0.0.1"),
            traffic,
        }
    }
}

impl carrier_conformance::Rig for Loopback {
    type Carrier = LoopbackCarrier;

    fn join(&mut self, peer: PeerId) -> LoopbackCarrier {
        join_counted(self.relay.addr(), peer, self.traffic.clone()).expect("the relay takes a peer")
    }

    fn settle(&mut self) {
        assert!(self.traffic.settle(Duration::from_secs(10)), "everything in flight arrived");
    }
}

carrier_conformance::suite!(Loopback::default);

#[test]
fn the_relay_listens_on_loopback_only() {
    let relay = Relay::start().expect("a relay");
    assert!(relay.addr().ip().is_loopback());
    assert_ne!(relay.addr().port(), 0, "a port the system chose");
    assert!(
        crate::join("192.0.2.1:9".parse().expect("an address"), PeerId(1)).is_err(),
        "never beyond loopback"
    );
}

#[test]
fn dropping_the_relay_closes_the_door_but_keeps_connected_peers() {
    use carrier::{Carrier, Event, To};

    let traffic = Traffic::default();
    let relay = Relay::start_counted(traffic.clone()).unwrap();
    let addr = relay.addr();
    let first = join_counted(addr, PeerId(1), traffic.clone()).unwrap();
    let second = join_counted(addr, PeerId(2), traffic.clone()).unwrap();
    assert!(traffic.settle(Duration::from_secs(10)));
    drop(relay);
    assert!(std::net::TcpStream::connect(addr).is_err());

    first.send(To::Peer(PeerId(2)), vec![42]).unwrap();
    assert!(traffic.settle(Duration::from_secs(10)));
    assert!(second.receive().contains(&Event::Received {
        from: PeerId(1),
        bytes: vec![42]
    }));
}
