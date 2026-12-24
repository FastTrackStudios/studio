//! Pages through a gateway keep the carrier contract's promises: each page
//! a native client over a real WebSocket on 127.0.0.1, the gateway joining
//! each to a fake network (the relay's stand-in). Settling is a ping that
//! the gateway answers after it has handed on what it had, twice round
//! every page, waited on, never a fixed time.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use crate::{Gateway, Join, NativeLink, WebCarrier, connect, wait_for_pongs};
use carrier::{Carrier, CarrierError, CarrierRef, Event, PeerId, To};
use carrier_fake::FakeNetwork;

const PASS: &str = "brass-fern-lamp";

fn gateway(network: &FakeNetwork) -> Gateway {
    let network = network.clone();
    let join: Join = Arc::new(move |peer: PeerId, pass: &str| -> Result<CarrierRef, String> {
        if pass != PASS {
            return Err("its pass isn't this session's".into());
        }
        Ok(Arc::new(network.join(peer)))
    });
    Gateway::start("127.0.0.1:0".parse().expect("an address"), join).expect("a gateway")
}

/// A page: its carrier, and the thread carrying it (dropping the page is leaving).
struct Page {
    carrier: WebCarrier,
    alive: Arc<AtomicBool>,
    _link: NativeLink,
}

impl Drop for Page {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::Relaxed);
    }
}

impl Carrier for Page {
    fn me(&self) -> PeerId {
        self.carrier.me()
    }
    fn peers(&self) -> Vec<PeerId> {
        self.carrier.peers()
    }
    fn max_message(&self) -> usize {
        self.carrier.max_message()
    }
    fn send(&self, to: To, bytes: Vec<u8>) -> Result<(), CarrierError> {
        self.carrier.send(to, bytes)
    }
    fn receive(&self) -> Vec<Event> {
        self.carrier.receive()
    }
}

struct Pages {
    gateway: Gateway,
    _network: FakeNetwork,
    pages: Vec<(WebCarrier, Arc<AtomicBool>)>,
}

impl Default for Pages {
    fn default() -> Pages {
        let network = FakeNetwork::new();
        Pages {
            gateway: gateway(&network),
            _network: network,
            pages: Vec::new(),
        }
    }
}

impl carrier_conformance::Rig for Pages {
    type Carrier = Page;

    fn join(&mut self, peer: PeerId) -> Page {
        let (carrier, link) = connect(self.gateway.addr(), peer, PASS).expect("the gateway lets the pass in");
        let alive = Arc::new(AtomicBool::new(true));
        self.pages.push((carrier.clone(), alive.clone()));
        Page {
            carrier,
            alive,
            _link: link,
        }
    }

    fn settle(&mut self) {
        // Round one: every send has reached the network. Round two: every
        // gateway thread has handed on what the network delivered.
        for _ in 0..2 {
            for (carrier, alive) in &self.pages {
                if !alive.load(Ordering::Relaxed) {
                    continue;
                }
                let heard = carrier.pongs();
                carrier.ping(0.0);
                assert!(wait_for_pongs(carrier, heard + 1, Duration::from_secs(10)), "the gateway answered");
            }
        }
    }
}

carrier_conformance::suite!(Pages::default);

#[test]
fn a_wrong_pass_is_turned_away_in_words() {
    let network = FakeNetwork::new();
    let gateway = gateway(&network);
    let refused = connect(gateway.addr(), PeerId(5), "wrong").err().expect("refused");
    assert_eq!(refused, "its pass isn't this session's");
    assert!(network.join(PeerId(1)).peers().is_empty(), "nobody joined the relay");
}

#[test]
fn a_ping_measures_the_control_link() {
    let network = FakeNetwork::new();
    let gateway = gateway(&network);
    let (carrier, _link) = connect(gateway.addr(), PeerId(5), PASS).expect("in");
    carrier.ping(0.0);
    assert!(wait_for_pongs(&carrier, 1, Duration::from_secs(10)));
    assert!(carrier.round_trip_ms().is_some());
}
