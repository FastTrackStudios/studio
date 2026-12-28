//! Home's end: a way into its session for each device let in.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, PoisonError, mpsc},
    time::Duration,
};

use carrier::{Carrier, CarrierError, CarrierRef, Event, PeerId, To};
use iroh::{EndpointId, endpoint::Connection};
use n0_future::{task, time};

use crate::{
    DONE, NOT_LET_IN, Traffic,
    wire::{self, EVERYONE, Frame, Kind, MAX_MESSAGE, Out, frame},
};

/// Whether the device with this key is let in.
pub type Door = Arc<dyn Fn(EndpointId) -> bool + Send + Sync>;

/// A carrier into home's own session, as the peer it's given.
pub type Inside = Arc<dyn Fn(PeerId) -> Result<CarrierRef, CarrierError> + Send + Sync>;

/// How often what the session says is looked for: a carrier wakes nobody.
const LOOK: Duration = Duration::from_millis(2);
/// How long a device has to say hello.
const PATIENCE: Duration = Duration::from_secs(10);

/// Lets devices into home's session. Clone it to share it.
#[derive(Clone)]
pub struct Gate(Arc<Shared>);

/// The connection a peer has now, if any, and how many it has had.
type Line = (Option<Connection>, u64);

struct Shared {
    door: Door,
    inside: Inside,
    /// Each device's peers.
    lines: Mutex<BTreeMap<(EndpointId, PeerId), Line>>,
    traffic: Traffic,
}

impl Gate {
    #[must_use]
    pub fn new(door: Door, inside: Inside, traffic: Traffic) -> Gate {
        Gate(Arc::new(Shared {
            door,
            inside,
            lines: Mutex::default(),
            traffic,
        }))
    }

    /// See to `connection`, which asked for [`crate::SESSION`], until it
    /// ends: false when the device isn't let in.
    pub async fn answer(&self, connection: Connection) -> bool {
        let who = connection.remote_id();
        if !(self.0.door)(who) {
            connection.close(NOT_LET_IN.into(), b"not let in");
            return false;
        }
        // Whoever is let in says so at once: nobody holds a place open.
        let hello = time::timeout(PATIENCE, async {
            let (sending, mut receiving) = connection.accept_bi().await.ok()?;
            let hello = wire::next(&mut receiving, 0).await?;
            (hello.kind == Kind::Hello).then_some((sending, receiving, hello.peer))
        });
        let Ok(Some((sending, mut receiving, peer))) = hello.await else {
            connection.close(DONE.into(), b"");
            return true;
        };
        let traffic = &self.0.traffic;
        let (out, frames, waiting) = Out::new();
        task::spawn(wire::write_all(sending, frames, waiting));
        let (said, heard) = mpsc::channel();
        let me = self.line(who, peer, &connection);
        let (inside, line, counted) = (Arc::clone(&self.0.inside), connection.clone(), traffic.clone());
        let pumping = std::thread::Builder::new().name("a device's session".into()).spawn(move || {
            match inside(me) {
                Ok(carrier) => {
                    counted.sent();
                    out.send(frame(Kind::Accept, me, &[]));
                    counted.dealt_with();
                    pump(&carrier, &heard, &out, &counted);
                    drop(carrier);
                    counted.dealt_with();
                }
                Err(why) => tracing::warn!(error = %why, "home's session wouldn't have a device let in"),
            }
            line.close(DONE.into(), b"");
        });
        if pumping.is_ok() {
            while let Some(frame) = wire::next(&mut receiving, MAX_MESSAGE).await {
                if frame.kind != Kind::Data || said.send(frame).is_err() {
                    break;
                }
            }
        }
        drop(said);
        connection.close(DONE.into(), b"");
        self.let_go(who, peer, &connection);
        true
    }

    /// This line of `peer`'s is over. The count stays, for the next one's
    /// number is another.
    fn let_go(&self, who: EndpointId, peer: PeerId, connection: &Connection) {
        let mut lines = self.0.lines.lock().unwrap_or_else(PoisonError::into_inner);
        let full = lines.len() > MOST_REMEMBERED;
        let Some((line, _)) = lines.get_mut(&(who, peer)) else { return };
        if line.as_ref().is_some_and(|line| line.stable_id() == connection.stable_id()) {
            *line = None;
            if full {
                lines.remove(&(who, peer));
            }
        }
    }

    /// `peer` of the device `who` is on this line now, and no other: which
    /// peer it is in the session. Another each time, for the session may not
    /// have seen its last line go yet.
    fn line(&self, who: EndpointId, peer: PeerId, connection: &Connection) -> PeerId {
        let mut lines = self.0.lines.lock().unwrap_or_else(PoisonError::into_inner);
        let times = match lines.remove(&(who, peer)) {
            Some((old, times)) => {
                if let Some(old) = old {
                    old.close(DONE.into(), b"here again");
                }
                times + 1
            }
            None => 0,
        };
        lines.insert((who, peer), (Some(connection.clone()), times));
        PeerId(peer.0 ^ (times << 48))
    }
}

/// Peers whose count is kept after they've gone.
const MOST_REMEMBERED: usize = 256;

/// What goes either way between a device and the session, until either ends.
fn pump(session: &CarrierRef, heard: &mpsc::Receiver<Frame>, out: &Out, traffic: &Traffic) {
    loop {
        let mut next = match heard.recv_timeout(LOOK) {
            Ok(frame) => Some(frame),
            Err(mpsc::RecvTimeoutError::Timeout) => None,
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        };
        while let Some(frame) = next {
            let to = if frame.peer == EVERYONE {
                To::Everyone
            } else {
                To::Peer(frame.peer)
            };
            // Someone who has just gone: the device will hear so.
            let sent = session.send(to, frame.payload);
            traffic.dealt_with();
            if sent == Err(CarrierError::Closed) {
                return;
            }
            next = heard.try_recv().ok();
        }
        traffic.sent();
        for event in session.receive() {
            traffic.sent();
            let bytes = match event {
                Event::Joined { peer } => frame(Kind::Joined, peer, &[]),
                Event::Left { peer } => frame(Kind::Left, peer, &[]),
                Event::Received { from, bytes } => frame(Kind::Data, from, &bytes),
            };
            if !out.send(bytes) {
                return;
            }
        }
        traffic.dealt_with();
    }
}
