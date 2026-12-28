//! The middle of the star, on the machine the song is on.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use carrier::{CarrierError, Event, PeerId, To};
use iroh::{EndpointId, endpoint::Connection};
use n0_future::{task, time};

use crate::{
    IrohCarrier, Traffic,
    peer::Inbox,
    wire::{self, EVERYONE, Kind, MAX_MESSAGE, Out, frame},
};

/// Which peer the device with this key is; none for a device that isn't
/// let in.
pub type Door = Arc<dyn Fn(EndpointId) -> Option<PeerId> + Send + Sync>;

/// Someone on the star.
enum Spoke {
    /// The host itself.
    Here(Arc<Inbox>),
    /// A device, on this connection.
    There { connection: Connection, out: Out },
}

/// The middle of the star. Clone it to share it; when the last is gone, so
/// is everyone's connection.
#[derive(Clone)]
pub struct Hub(Arc<Middle>);

struct Middle {
    door: Door,
    spokes: Mutex<BTreeMap<PeerId, Spoke>>,
    traffic: Traffic,
}

impl Hub {
    #[must_use]
    pub fn new(door: Door, traffic: Traffic) -> Hub {
        Hub(Arc::new(Middle {
            door,
            spokes: Mutex::default(),
            traffic,
        }))
    }

    /// The host's own carrier, as peer `me`.
    #[must_use]
    pub fn carrier(&self, me: PeerId) -> IrohCarrier {
        let inbox = Arc::new(Inbox::default());
        self.welcome(me, Spoke::Here(Arc::clone(&inbox)));
        IrohCarrier::here(me, self.clone(), inbox, self.0.traffic.clone())
    }

    /// See to `connection`, which asked for [`crate::SESSION`], until it
    /// ends: false when the device isn't let in.
    pub async fn answer(&self, connection: Connection) -> bool {
        let Some(me) = (self.0.door)(connection.remote_id()) else {
            connection.close(NOT_LET_IN.into(), b"not let in");
            return false;
        };
        // Whoever is let in says so at once: nobody holds a place open.
        let hello = time::timeout(PATIENCE, async {
            let (sending, mut receiving) = connection.accept_bi().await.ok()?;
            let hello = wire::next(&mut receiving, 0).await?;
            (hello.kind == Kind::Hello).then_some((sending, receiving))
        });
        let Ok(Some((sending, mut receiving))) = hello.await else {
            connection.close(DONE.into(), b"");
            return true;
        };
        let traffic = &self.0.traffic;
        let (out, frames, waiting) = Out::new();
        task::spawn(wire::write_all(sending, frames, waiting));
        // It's told which peer it is, then who else is there.
        traffic.sent();
        out.send(frame(Kind::Accept, me, &[]));
        self.welcome(
            me,
            Spoke::There {
                connection: connection.clone(),
                out,
            },
        );
        traffic.dealt_with();
        while let Some(frame) = wire::next(&mut receiving, MAX_MESSAGE).await {
            if frame.kind != Kind::Data {
                break;
            }
            let to = if frame.peer == EVERYONE {
                To::Everyone
            } else {
                To::Peer(frame.peer)
            };
            self.pass_on(me, to, &frame.payload);
            traffic.dealt_with();
        }
        self.leave(me, Some(&connection));
        connection.close(DONE.into(), b"");
        traffic.dealt_with();
        true
    }

    fn spokes(&self) -> MutexGuard<'_, BTreeMap<PeerId, Spoke>> {
        self.0.spokes.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `me` is on the star from now on: they and everyone else hear of each
    /// other. What was left of an earlier connection of theirs goes first.
    fn welcome(&self, me: PeerId, spoke: Spoke) {
        let mut spokes = self.spokes();
        if let Some(old) = spokes.remove(&me) {
            if let Spoke::There { connection, .. } = old {
                connection.close(DONE.into(), b"here again");
            }
            spokes.values().for_each(|other| self.tell(other, Kind::Left, me, &[]));
        }
        for (peer, other) in spokes.iter() {
            self.tell(other, Kind::Joined, me, &[]);
            self.tell(&spoke, Kind::Joined, *peer, &[]);
        }
        spokes.insert(me, spoke);
    }

    /// `me` has gone, unless they're on another connection by now.
    pub(crate) fn leave(&self, me: PeerId, connection: Option<&Connection>) {
        let mut spokes = self.spokes();
        let theirs = match (spokes.get(&me), connection) {
            (Some(Spoke::There { connection: now, .. }), Some(was)) => now.stable_id() == was.stable_id(),
            (Some(Spoke::Here(_)), None) => true,
            _ => false,
        };
        if theirs {
            spokes.remove(&me);
            spokes.values().for_each(|other| self.tell(other, Kind::Left, me, &[]));
        }
    }

    /// `bytes` from `from` to whom they're for.
    fn pass_on(&self, from: PeerId, to: To, bytes: &[u8]) {
        let spokes = self.spokes();
        for (peer, spoke) in spokes.iter() {
            let theirs = match to {
                To::Everyone => *peer != from,
                To::Peer(to) => *peer == to && to != from,
            };
            if theirs {
                self.tell(spoke, Kind::Data, from, bytes);
            }
        }
    }

    /// The host's own message.
    pub(crate) fn send(&self, from: PeerId, to: To, bytes: &[u8]) -> Result<(), CarrierError> {
        if let To::Peer(peer) = to
            && (peer == from || !self.spokes().contains_key(&peer))
        {
            return Err(CarrierError::NoSuchPeer { peer });
        }
        self.pass_on(from, to, bytes);
        Ok(())
    }

    pub(crate) fn others(&self, me: PeerId) -> Vec<PeerId> {
        self.spokes().keys().copied().filter(|peer| *peer != me).collect()
    }

    fn tell(&self, spoke: &Spoke, kind: Kind, peer: PeerId, payload: &[u8]) {
        match spoke {
            Spoke::Here(inbox) => inbox.push(match kind {
                Kind::Joined => Event::Joined { peer },
                Kind::Left => Event::Left { peer },
                _ => Event::Received {
                    from: peer,
                    bytes: payload.to_vec(),
                },
            }),
            Spoke::There { connection, out } => {
                self.0.traffic.sent();
                if !out.send(frame(kind, peer, payload)) {
                    // Gone, or it takes nothing: its own task hears it.
                    self.0.traffic.dealt_with();
                    connection.close(DONE.into(), b"too far behind");
                }
            }
        }
    }
}

impl Drop for Middle {
    fn drop(&mut self) {
        let spokes = self.spokes.get_mut().unwrap_or_else(PoisonError::into_inner);
        for spoke in spokes.values() {
            if let Spoke::There { connection, .. } = spoke {
                connection.close(DONE.into(), b"");
            }
        }
    }
}

/// How long a device has to say hello.
const PATIENCE: Duration = Duration::from_secs(10);
/// Closed because the door is.
pub(crate) const NOT_LET_IN: u32 = 1;
pub(crate) const DONE: u32 = 0;
