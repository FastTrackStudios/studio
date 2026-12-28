use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use carrier::{Carrier, CarrierError, Event, Invite, Network, PeerId, To};
use carrier_fake::FakeNetwork;
use iroh::{Endpoint, EndpointAddr, RelayMode, SecretKey, endpoint::presets};
use tokio::runtime::Runtime;

use crate::{Gate, SESSION, Traffic, Tunnel, Tunnels};

/// Home, whose session is a fake one, and devices that take part in it over
/// real connections on this machine.
struct Home {
    runtime: Runtime,
    session: FakeNetwork,
    gate: Gate,
    key: SecretKey,
    host: Option<Endpoint>,
    address: EndpointAddr,
    open: Arc<AtomicBool>,
    traffic: Traffic,
    tunnels: Tunnels,
}

async fn endpoint(key: SecretKey, at: &str, protocols: Vec<Vec<u8>>) -> Endpoint {
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        let builder = Endpoint::builder(presets::Minimal)
            .relay_mode(RelayMode::Disabled)
            .clear_ip_transports();
        let builder = builder.bind_addr(at).expect("an address").alpns(protocols.clone());
        match builder.secret_key(key.clone()).bind().await {
            Ok(endpoint) => return endpoint,
            // The one there before is still letting go of the address.
            Err(why) => assert!(Instant::now() < until, "{why:?}"),
        }
        tokio::task::yield_now().await;
    }
}

fn answer(runtime: &Runtime, host: &Endpoint, gate: &Gate) {
    let (host, gate) = (host.clone(), gate.clone());
    runtime.spawn(async move {
        while let Some(incoming) = host.accept().await {
            let gate = gate.clone();
            tokio::spawn(async move {
                if let Ok(connection) = incoming.await {
                    gate.answer(connection).await;
                }
            });
        }
    });
}

impl Default for Home {
    fn default() -> Home {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("a runtime");
        let key = SecretKey::generate();
        let host = runtime.block_on(endpoint(key.clone(), "127.0.0.1:0", vec![SESSION.to_vec()]));
        let (session, traffic, open) = (FakeNetwork::new(), Traffic::default(), Arc::new(AtomicBool::new(true)));
        let (inside, door) = (session.clone(), Arc::clone(&open));
        let gate = Gate::new(
            Arc::new(move |_| door.load(Ordering::Relaxed)),
            Arc::new(move |peer| Ok(Arc::new(inside.join(peer)))),
            traffic.clone(),
        );
        answer(&runtime, &host, &gate);
        let address = EndpointAddr::new(host.id()).with_ip_addr(host.bound_sockets()[0]);
        let device = runtime.block_on(endpoint(SecretKey::generate(), "127.0.0.1:0", vec![]));
        let tunnels = {
            let _in = runtime.enter();
            Tunnels::new(device, address.clone(), traffic.clone())
        };
        Home {
            runtime,
            session,
            gate,
            key,
            host: Some(host),
            address,
            open,
            traffic,
            tunnels,
        }
    }
}

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < until, "never: {what}");
        std::thread::yield_now();
    }
}

impl carrier_conformance::Rig for Home {
    type Carrier = Tunnel;

    fn join(&mut self, peer: PeerId) -> Tunnel {
        let tunnel = self.tunnels.tunnel(peer);
        wait("the line is up", || tunnel.is_up());
        tunnel
    }

    fn settle(&mut self) {
        wait("everything in flight arrived", || {
            let before = self.traffic.counts();
            before.0 == before.1 && self.session.waiting() == 0 && self.traffic.counts() == before
        });
    }
}

carrier_conformance::suite!(Home::default);

fn heard(carrier: &impl Carrier, what: &Event) {
    let all = Mutex::new(Vec::new());
    wait(&format!("{what:?}, but {all:?}"), || {
        let mut all = all.lock().expect("whole");
        all.extend(carrier.receive());
        all.contains(what)
    });
}

#[test]
fn a_device_home_doesnt_let_in_hears_nothing_and_isnt_heard_of() {
    let home = Home::default();
    home.open.store(false, Ordering::Relaxed);
    let here = home.session.join(PeerId(1));
    let tunnel = home.tunnels.tunnel(PeerId(2));
    tunnel.send(To::Everyone, vec![1]).expect("kept for when it's up");
    // Let in once the owner says so, and what it said first is heard.
    std::thread::sleep(Duration::from_millis(50));
    assert!(here.receive().is_empty() && tunnel.receive().is_empty() && !tunnel.is_up());
    home.open.store(true, Ordering::Relaxed);
    let bytes = vec![1];
    heard(&here, &Event::Received { from: PeerId(2), bytes });
}

#[test]
fn a_line_that_drops_is_there_again_by_itself() {
    let mut home = Home::default();
    let here = home.session.join(PeerId(1));
    let connected = home.tunnels.connect(&Invite("home".into()), PeerId(2)).expect("at once");
    heard(&connected, &Event::Joined { peer: PeerId(1) });
    heard(&here, &Event::Joined { peer: PeerId(2) });
    // Home's end goes, without a word to anyone, and comes back.
    let port = home.address.ip_addrs().next().expect("an address").to_string();
    home.runtime.block_on(home.host.take().expect("up").close());
    heard(&connected, &Event::Left { peer: PeerId(1) });
    assert_eq!(connected.send(To::Everyone, vec![1]), Err(CarrierError::Closed));
    assert_eq!(connected.peers(), []);
    let host = home.runtime.block_on(endpoint(home.key.clone(), &port, vec![SESSION.to_vec()]));
    answer(&home.runtime, &host, &home.gate);
    heard(&connected, &Event::Joined { peer: PeerId(1) });
    // Another number each time, so what's left of the last isn't it.
    let again = PeerId(2 ^ (1 << 48));
    heard(&here, &Event::Joined { peer: again });
    connected.send(To::Peer(PeerId(1)), vec![7]).expect("there");
    heard(
        &here,
        &Event::Received {
            from: again,
            bytes: vec![7],
        },
    );
    here.send(To::Peer(again), vec![8]).expect("there");
    heard(
        &connected,
        &Event::Received {
            from: PeerId(1),
            bytes: vec![8],
        },
    );
    drop(connected);
    heard(&here, &Event::Left { peer: again });
}
