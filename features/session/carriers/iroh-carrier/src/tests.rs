use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use carrier::{Carrier, CarrierError, Event, PeerId, Refusal, To};
use iroh::{Endpoint, EndpointAddr, EndpointId, RelayMode, endpoint::presets};
use tokio::runtime::Runtime;

use crate::{Hub, IrohCarrier, SESSION, Traffic, join};

/// A host on this machine and whoever joins it, over real connections. The
/// first to join is the host itself.
struct Star {
    runtime: Runtime,
    hub: Option<Hub>,
    host: Endpoint,
    known: Arc<Mutex<BTreeMap<EndpointId, PeerId>>>,
    traffic: Traffic,
    hosted: bool,
    /// Every device's endpoint: one that's dropped can't even say goodbye.
    devices: Vec<Endpoint>,
}

async fn endpoint(protocols: Vec<Vec<u8>>) -> Endpoint {
    let builder = Endpoint::builder(presets::Minimal)
        .relay_mode(RelayMode::Disabled)
        .clear_ip_transports();
    builder
        .bind_addr("127.0.0.1:0")
        .expect("an address")
        .alpns(protocols)
        .bind()
        .await
        .expect("an endpoint")
}

impl Default for Star {
    fn default() -> Star {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("a runtime");
        let host = runtime.block_on(endpoint(vec![SESSION.to_vec()]));
        let known: Arc<Mutex<BTreeMap<EndpointId, PeerId>>> = Arc::default();
        let traffic = Traffic::default();
        let at_the_door = Arc::clone(&known);
        let hub = Hub::new(
            Arc::new(move |key| at_the_door.lock().expect("whole").get(&key).copied()),
            traffic.clone(),
        );
        let (answering, there) = (hub.clone(), host.clone());
        runtime.spawn(async move {
            while let Some(incoming) = there.accept().await {
                let hub = answering.clone();
                tokio::spawn(async move {
                    if let Ok(connection) = incoming.await {
                        hub.answer(connection).await;
                    }
                });
            }
        });
        Star {
            runtime,
            hub: Some(hub),
            host,
            known,
            traffic,
            hosted: false,
            devices: Vec::new(),
        }
    }
}

impl Star {
    fn address(&self) -> EndpointAddr {
        EndpointAddr::new(self.host.id()).with_ip_addr(self.host.bound_sockets()[0])
    }

    /// A device that isn't the host, known as `peer`.
    fn device(&self, peer: PeerId) -> Endpoint {
        let device = self.runtime.block_on(endpoint(vec![]));
        self.known.lock().expect("whole").insert(device.id(), peer);
        device
    }

    fn from(&self, device: &Endpoint) -> Result<IrohCarrier, CarrierError> {
        self.runtime.block_on(join(device, self.address(), self.traffic.clone()))
    }

    fn settled(&self) {
        assert!(self.traffic.settle(Duration::from_secs(20)), "everything in flight arrived");
    }
}

impl carrier_conformance::Rig for Star {
    type Carrier = IrohCarrier;

    fn join(&mut self, peer: PeerId) -> IrohCarrier {
        if !std::mem::replace(&mut self.hosted, true) {
            return self.hub.as_ref().expect("not stopped").carrier(peer);
        }
        let device = self.device(peer);
        self.devices.push(device.clone());
        self.from(&device).expect("the host knows it")
    }

    fn settle(&mut self) {
        self.settled();
    }
}

carrier_conformance::suite!(Star::default);

fn hosted() -> (Star, IrohCarrier) {
    let star = Star::default();
    let here = star.hub.as_ref().expect("not stopped").carrier(PeerId(1));
    (star, here)
}

#[test]
fn a_device_the_host_doesnt_know_hears_nothing_and_isnt_heard_of() {
    let (star, here) = hosted();
    let stranger = star.runtime.block_on(endpoint(vec![]));
    let refused = star.from(&stranger).map(|_| ()).expect_err("unknown");
    assert_eq!(
        refused,
        CarrierError::Refused {
            reason: Refusal::WrongToken
        }
    );
    star.settled();
    assert!(here.peers().is_empty() && here.receive().is_empty());
}

#[test]
fn a_device_that_comes_back_takes_its_own_place() {
    let (star, here) = hosted();
    let device = star.device(PeerId(2));
    let first = star.from(&device).expect("known");
    // The line dropped without a word: the host still thinks it's there.
    let again = star.from(&device).expect("known");
    assert_eq!(again.me(), PeerId(2), "the host says who it is");
    here.send(To::Peer(PeerId(2)), vec![7]).expect("there");
    let heard = std::iter::repeat_with(|| again.receive())
        .flatten()
        .find(|event| matches!(event, Event::Received { .. }));
    assert_eq!(
        heard,
        Some(Event::Received {
            from: PeerId(1),
            bytes: vec![7]
        })
    );
    let (came, went) = (Event::Joined { peer: PeerId(2) }, Event::Left { peer: PeerId(2) });
    assert_eq!(here.receive(), [came.clone(), went, came]);
    while !first.is_closed() {
        std::thread::yield_now();
    }
    drop(first);
    assert_eq!(here.peers(), [PeerId(2)], "the old line's end isn't the new one's");
}

#[test]
fn a_host_that_stops_is_gone_for_everyone() {
    let (mut star, here) = hosted();
    let there = star.from(&star.device(PeerId(2))).expect("known");
    star.settled();
    assert_eq!(there.receive(), [Event::Joined { peer: PeerId(1) }]);
    drop((here, star.hub.take()));
    star.runtime.block_on(star.host.close());
    while !there.is_closed() {
        std::thread::yield_now();
    }
    assert_eq!(there.receive(), [Event::Left { peer: PeerId(1) }]);
    assert_eq!(there.send(To::Everyone, vec![1]), Err(CarrierError::Closed));
}
