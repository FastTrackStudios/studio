//! A device's own end.

use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use carrier::{Carrier, CarrierError, Event, PeerId, Refusal, To};
use iroh::{
    Endpoint, EndpointAddr,
    endpoint::{Connection, ConnectionError},
};
use n0_future::task;

use crate::{
    Hub, SESSION, Traffic,
    hub::{DONE, NOT_LET_IN},
    wire::{self, EVERYONE, Kind, MAX_MESSAGE, Out, frame},
};

/// What has arrived.
#[derive(Default)]
pub(crate) struct Inbox(Mutex<Arrived>);

#[derive(Default)]
struct Arrived {
    events: Vec<Event>,
    peers: BTreeSet<PeerId>,
    closed: bool,
}

impl Inbox {
    fn arrived(&self) -> MutexGuard<'_, Arrived> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn push(&self, event: Event) {
        let mut arrived = self.arrived();
        match event {
            Event::Joined { peer } => _ = arrived.peers.insert(peer),
            Event::Left { peer } => _ = arrived.peers.remove(&peer),
            Event::Received { .. } => {}
        }
        arrived.events.push(event);
    }

    /// The line has ended: everyone is gone, as far as this device knows.
    fn close(&self) {
        let mut arrived = self.arrived();
        arrived.closed = true;
        let peers = std::mem::take(&mut arrived.peers);
        arrived.events.extend(peers.into_iter().map(|peer| Event::Left { peer }));
    }
}

enum Way {
    /// The host's own.
    Here(Hub),
    There {
        connection: Connection,
        out: Out,
        /// The line ends with the endpoint, so it's kept.
        _endpoint: Endpoint,
    },
}

/// One device on the star. Dropping it is leaving.
pub struct IrohCarrier {
    me: PeerId,
    way: Way,
    inbox: Arc<Inbox>,
    traffic: Traffic,
}

/// Join the session on the machine at `host`, which says which peer this
/// device is.
///
/// # Errors
///
/// [`CarrierError::Unreachable`] when it doesn't answer,
/// [`CarrierError::Refused`] when it doesn't know this device.
pub async fn join(endpoint: &Endpoint, host: impl Into<EndpointAddr>, traffic: Traffic) -> Result<IrohCarrier, CarrierError> {
    let unreachable = |why: String| CarrierError::Unreachable { why };
    let connection = endpoint.connect(host, SESSION).await.map_err(|why| unreachable(why.to_string()))?;
    traffic.sent();
    let hello = async {
        let (mut sending, mut receiving) = connection.open_bi().await.ok()?;
        sending.write_all(&frame(Kind::Hello, EVERYONE, &[])).await.ok()?;
        let answer = wire::next(&mut receiving, 0).await?;
        (answer.kind == Kind::Accept).then_some((sending, receiving, answer.peer))
    };
    let Some((sending, mut receiving, me)) = hello.await else {
        traffic.dealt_with();
        return Err(match connection.close_reason() {
            Some(ConnectionError::ApplicationClosed(close)) if close.error_code == NOT_LET_IN.into() => CarrierError::Refused {
                reason: Refusal::WrongToken,
            },
            why => unreachable(why.map_or_else(|| "it answered with something else".into(), |why| why.to_string())),
        });
    };
    traffic.dealt_with();
    let (out, frames, waiting) = Out::new();
    task::spawn(wire::write_all(sending, frames, waiting));
    let inbox = Arc::new(Inbox::default());
    let (filling, counting) = (Arc::clone(&inbox), traffic.clone());
    task::spawn(async move {
        while let Some(frame) = wire::next(&mut receiving, MAX_MESSAGE).await {
            let (peer, bytes) = (frame.peer, frame.payload);
            match frame.kind {
                Kind::Joined => filling.push(Event::Joined { peer }),
                Kind::Left => filling.push(Event::Left { peer }),
                Kind::Data => filling.push(Event::Received { from: peer, bytes }),
                Kind::Hello | Kind::Accept => break,
            }
            counting.dealt_with();
        }
        filling.close();
    });
    Ok(IrohCarrier {
        me,
        way: Way::There {
            connection,
            out,
            _endpoint: endpoint.clone(),
        },
        inbox,
        traffic,
    })
}

impl IrohCarrier {
    pub(crate) fn here(me: PeerId, hub: Hub, inbox: Arc<Inbox>, traffic: Traffic) -> IrohCarrier {
        IrohCarrier {
            me,
            way: Way::Here(hub),
            inbox,
            traffic,
        }
    }

    /// Whether the line to the host has ended: join again to come back.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.inbox.arrived().closed
    }
}

impl Drop for IrohCarrier {
    fn drop(&mut self) {
        match &self.way {
            Way::Here(hub) => hub.leave(self.me, None),
            Way::There { connection, .. } => {
                // The host reads the close as the last frame.
                if !self.is_closed() {
                    self.traffic.sent();
                }
                connection.close(DONE.into(), b"left");
            }
        }
    }
}

impl Carrier for IrohCarrier {
    fn me(&self) -> PeerId {
        self.me
    }

    fn peers(&self) -> Vec<PeerId> {
        match &self.way {
            Way::Here(hub) => hub.others(self.me),
            Way::There { .. } => self.inbox.arrived().peers.iter().copied().collect(),
        }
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
        let out = match &self.way {
            Way::Here(hub) => return hub.send(self.me, to, &bytes),
            Way::There { out, .. } => out,
        };
        let peer = {
            let arrived = self.inbox.arrived();
            match to {
                _ if arrived.closed => return Err(CarrierError::Closed),
                To::Everyone => EVERYONE,
                To::Peer(peer) if arrived.peers.contains(&peer) => peer,
                To::Peer(peer) => return Err(CarrierError::NoSuchPeer { peer }),
            }
        };
        self.traffic.sent();
        if out.send(frame(Kind::Data, peer, &bytes)) {
            return Ok(());
        }
        self.traffic.dealt_with();
        Err(CarrierError::Closed)
    }

    fn receive(&self) -> Vec<Event> {
        std::mem::take(&mut self.inbox.arrived().events)
    }
}
