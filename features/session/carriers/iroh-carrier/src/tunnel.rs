//! A device's end: carriers into home's session that last as long as
//! whoever holds them, whatever the line does.

use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use carrier::{Carrier, CarrierError, CarrierRef, Event, Invite, Network, PeerId, Shared, To};
use iroh::{
    Endpoint, EndpointAddr,
    endpoint::{Connection, ConnectionError},
};
use n0_future::{task, time};
use tokio::sync::Notify;

use crate::{
    DONE, NOT_LET_IN, SESSION, Traffic,
    wire::{self, EVERYONE, Kind, MAX_MESSAGE, Out, frame},
};

/// How long between one try and the next: at first, and at most.
const AT_FIRST: Duration = Duration::from_millis(250);
const AT_MOST: Duration = Duration::from_secs(1);
/// When home said no.
const REFUSED: Duration = Duration::from_secs(5);
/// Messages kept for a line that isn't up for the first time yet: whoever
/// connects says hello at once.
const KEPT: usize = 16;

/// Where the way home goes: one session, whatever the invite says.
#[derive(Clone)]
pub struct Tunnels {
    endpoint: Endpoint,
    home: EndpointAddr,
    traffic: Traffic,
    #[cfg(not(target_family = "wasm"))]
    runtime: tokio::runtime::Handle,
}

impl Tunnels {
    /// To the session on the machine at `home`, over `endpoint`. Made where
    /// its tasks are to run.
    #[must_use]
    pub fn new(endpoint: Endpoint, home: impl Into<EndpointAddr>, traffic: Traffic) -> Tunnels {
        Tunnels {
            endpoint,
            home: home.into(),
            traffic,
            #[cfg(not(target_family = "wasm"))]
            runtime: tokio::runtime::Handle::current(),
        }
    }

    /// This device's carrier into home's session, as `me`. It's there at
    /// once, and the others once the line is.
    #[must_use]
    pub fn tunnel(&self, me: PeerId) -> Tunnel {
        let shared = Arc::new(State {
            now: Mutex::default(),
            left: Notify::new(),
            traffic: self.traffic.clone(),
        });
        let digging = dig(self.endpoint.clone(), self.home.clone(), me, Arc::clone(&shared));
        #[cfg(not(target_family = "wasm"))]
        let _: task::JoinHandle<()> = self.runtime.spawn(digging);
        #[cfg(target_family = "wasm")]
        let _: task::JoinHandle<()> = task::spawn(digging);
        Tunnel { me, state: shared }
    }
}

impl Network for Tunnels {
    fn share(&self, _me: PeerId) -> Result<Shared, CarrierError> {
        Err(CarrierError::Unreachable {
            why: "the session is the other machine's to share".into(),
        })
    }

    fn connect(&self, _invite: &Invite, me: PeerId) -> Result<CarrierRef, CarrierError> {
        Ok(Arc::new(self.tunnel(me)))
    }

    fn reaches(&self, _invite: &Invite) -> Result<(), CarrierError> {
        Ok(())
    }
}

struct State {
    now: Mutex<Now>,
    left: Notify,
    traffic: Traffic,
}

#[derive(Default)]
struct Now {
    events: Vec<Event>,
    peers: BTreeSet<PeerId>,
    line: Way,
    left: bool,
}

/// How things stand with the line.
enum Way {
    /// Not up for the first time yet: what was said meanwhile.
    First(Vec<Vec<u8>>),
    Up(Out),
    /// It dropped, and is tried again.
    Down,
}

impl Default for Way {
    fn default() -> Way {
        Way::First(Vec::new())
    }
}

impl State {
    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The line is up: what was kept for it goes.
    fn up(&self, out: Out) {
        let mut now = self.now();
        if let Way::First(kept) = &mut now.line {
            for bytes in std::mem::take(kept) {
                self.traffic.sent();
                out.send(bytes);
            }
        }
        now.line = Way::Up(out);
    }

    /// The line has ended: everyone is gone, as far as this device knows.
    fn down(&self) {
        let mut now = self.now();
        if matches!(now.line, Way::Up(_)) {
            now.line = Way::Down;
        }
        let peers = std::mem::take(&mut now.peers);
        now.events.extend(peers.into_iter().map(|peer| Event::Left { peer }));
    }

    fn push(&self, event: Event) {
        let mut now = self.now();
        match event {
            Event::Joined { peer } => _ = now.peers.insert(peer),
            Event::Left { peer } => _ = now.peers.remove(&peer),
            Event::Received { .. } => {}
        }
        now.events.push(event);
    }
}

/// Keep a line to `home` up until whoever holds the tunnel lets go of it.
async fn dig(endpoint: Endpoint, home: EndpointAddr, me: PeerId, state: Arc<State>) {
    let mut wait = AT_FIRST;
    while !state.now().left {
        let mut refused = false;
        let line = async {
            let connection = endpoint.connect(home.clone(), SESSION).await.map_err(|why| why.to_string())?;
            let ended = hold(&connection, me, &state).await;
            state.down();
            connection.close(DONE.into(), b"left");
            refused = matches!(
                connection.close_reason(),
                Some(ConnectionError::ApplicationClosed(close)) if close.error_code == NOT_LET_IN.into()
            );
            if refused { Err(String::from("not let in")) } else { Ok(ended) }
        };
        let tried = tokio::select! {
            tried = line => tried,
            () = state.left.notified() => return state.down(),
        };
        match tried {
            // It was up: the first try after that is at once.
            Ok(true) => wait = AT_FIRST,
            Ok(false) => {}
            Err(why) => tracing::debug!(error = %why, "no line to that machine's session yet"),
        }
        tokio::select! {
            () = time::sleep(if refused { REFUSED } else { wait }) => wait = (wait * 2).min(AT_MOST),
            () = state.left.notified() => return,
        }
    }
}

/// Carry what goes either way until the line ends: whether it was ever up.
async fn hold(connection: &Connection, me: PeerId, state: &State) -> bool {
    let hello = async {
        let (mut sending, mut receiving) = connection.open_bi().await.ok()?;
        sending.write_all(&frame(Kind::Hello, me, &[])).await.ok()?;
        let answer = wire::next(&mut receiving, 0).await?;
        (answer.kind == Kind::Accept).then_some((sending, receiving))
    };
    let Some((sending, mut receiving)) = hello.await else {
        return false;
    };
    let (out, frames, waiting) = Out::new();
    task::spawn(wire::write_all(sending, frames, waiting));
    state.up(out);
    while let Some(frame) = wire::next(&mut receiving, MAX_MESSAGE).await {
        let (peer, bytes) = (frame.peer, frame.payload);
        match frame.kind {
            Kind::Joined => state.push(Event::Joined { peer }),
            Kind::Left => state.push(Event::Left { peer }),
            Kind::Data => state.push(Event::Received { from: peer, bytes }),
            Kind::Hello | Kind::Accept => break,
        }
        state.traffic.dealt_with();
    }
    true
}

/// One peer of home's session, on this device. Dropping it is leaving.
pub struct Tunnel {
    me: PeerId,
    state: Arc<State>,
}

impl Tunnel {
    /// Whether the line is up now.
    #[must_use]
    pub fn is_up(&self) -> bool {
        matches!(self.state.now().line, Way::Up(_))
    }
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        let mut now = self.state.now();
        now.left = true;
        if matches!(now.line, Way::Up(_)) {
            // Home reads the line's end as the last frame.
            self.state.traffic.sent();
        }
        drop(now);
        self.state.left.notify_one();
    }
}

impl Carrier for Tunnel {
    fn me(&self) -> PeerId {
        self.me
    }

    fn peers(&self) -> Vec<PeerId> {
        self.state.now().peers.iter().copied().collect()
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
        let mut now = self.state.now();
        let peer = match to {
            To::Everyone => EVERYONE,
            To::Peer(peer) if now.peers.contains(&peer) => peer,
            To::Peer(peer) => return Err(CarrierError::NoSuchPeer { peer }),
        };
        let bytes = frame(Kind::Data, peer, &bytes);
        match &mut now.line {
            Way::Up(out) => {
                self.state.traffic.sent();
                if out.send(bytes) {
                    return Ok(());
                }
                self.state.traffic.dealt_with();
                Err(CarrierError::Closed)
            }
            Way::First(kept) if kept.len() < KEPT => {
                kept.push(bytes);
                Ok(())
            }
            Way::First(_) | Way::Down => Err(CarrierError::Closed),
        }
    }

    fn receive(&self) -> Vec<Event> {
        std::mem::take(&mut self.state.now().events)
    }
}
