//! The LAN carrier keeps the contract's promises over real TCP on
//! 127.0.0.1. Settling waits on the traffic counts, never a fixed time.

use std::time::Duration;

use crate::{LanCarrier, Pass, Reach, Relay, Traffic, join_with};
use carrier::PeerId;

struct Lan {
    relay: Relay,
    pass: Pass,
    traffic: Traffic,
}

impl Default for Lan {
    fn default() -> Lan {
        let traffic = Traffic::default();
        let pass = Pass::mint().expect("a pass");
        let relay = Relay::start_with(
            "127.0.0.1:0".parse().expect("an address"),
            pass.clone(),
            Reach::Lan,
            traffic.clone(),
        )
        .expect("a relay");
        Lan { relay, pass, traffic }
    }
}

impl carrier_conformance::Rig for Lan {
    type Carrier = LanCarrier;

    fn join(&mut self, peer: PeerId) -> LanCarrier {
        join_with(self.relay.addr(), peer, &self.pass, self.traffic.clone()).expect("the relay lets the pass in")
    }

    fn settle(&mut self) {
        assert!(self.traffic.settle(Duration::from_secs(10)), "everything in flight arrived");
    }
}

carrier_conformance::suite!(Lan::default);
