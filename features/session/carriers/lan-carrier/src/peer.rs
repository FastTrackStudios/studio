//! A peer of a show's relay: a controller's (a phone's) carrier into it, or
//! the host's own. Joining goes through the door ([`crate::wire`]): the
//! relay proves it holds the pass before this peer proves it does, so a
//! peer that reached the wrong machine tells nobody anything. A peer pings
//! each second and takes [`crate::SILENCE`] without a frame as the
//! connection lost.

use std::{
    collections::BTreeSet,
    io::BufReader,
    net::{Shutdown, SocketAddr, TcpStream},
    sync::{
        Arc, Condvar, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use carrier::{Carrier, CarrierError, Event, PeerId, Refusal, To};

use crate::pass::Pass;
use crate::wire::{
    ACCEPT, CHALLENGE, DATA, DOOR, Door, EVERYONE, HELLO, JOINED, LEFT, MAX_MESSAGE, PING, PROVE, REFUSE, Seal, Way, nonce, proves,
    read_frame, refusal_of, write_frame,
};
use crate::{PING_EVERY, SILENCE, Traffic, WRITE_WAIT, guard};

/// How long a relay has to answer at the door.
const ANSWER: Duration = Duration::from_secs(5);
/// How long a connection may take to open.
const DIAL: Duration = Duration::from_secs(3);

/// Why joining failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JoinError {
    /// The relay turned this peer away (or couldn't prove it holds the pass).
    Refused(Refusal),
    /// Nothing answered there, or the connection broke.
    Io(String),
}

impl std::fmt::Display for JoinError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            JoinError::Refused(reason) => write!(f, "refused: {reason}"),
            JoinError::Io(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for JoinError {}

/// What a peer's reader hands over.
#[derive(Default)]
struct Inbox {
    events: Vec<Event>,
    peers: BTreeSet<PeerId>,
    /// The connection has ended.
    closed: bool,
}

/// One peer, let into a [`crate::Relay`]. Dropping it is leaving.
pub struct LanCarrier {
    me: PeerId,
    stream: Arc<Mutex<(TcpStream, Seal)>>,
    inbox: Arc<(Mutex<Inbox>, Condvar)>,
    traffic: Traffic,
    leaving: Arc<AtomicBool>,
}

/// Join the relay at `addr` as `me`, with `pass`.
///
/// # Errors
/// [`JoinError::Refused`] when the pass isn't the relay's (or the relay
/// can't prove it is), [`JoinError::Io`] when nothing answers there.
pub fn join(addr: SocketAddr, me: PeerId, pass: &Pass) -> Result<LanCarrier, JoinError> {
    join_with(addr, me, pass, Traffic::default())
}

/// The same, counting in `traffic`.
///
/// # Errors
/// As [`join`].
pub fn join_with(addr: SocketAddr, me: PeerId, pass: &Pass, traffic: Traffic) -> Result<LanCarrier, JoinError> {
    let io = |why: std::io::Error| JoinError::Io(format!("{addr}: {why}"));
    let mut stream = TcpStream::connect_timeout(&addr, DIAL).map_err(io)?;
    stream.set_nodelay(true).map_err(io)?;
    stream.set_write_timeout(Some(WRITE_WAIT)).map_err(io)?;
    stream.set_read_timeout(Some(ANSWER)).map_err(io)?;
    let mut reader = BufReader::new(stream.try_clone().map_err(io)?);
    let nc = nonce().map_err(io)?;
    write_frame(&mut stream, None, HELLO, me.0, 0, &nc).map_err(io)?;
    let challenge = read_frame(&mut reader, None, DOOR).map_err(io)?;
    if challenge.kind != CHALLENGE || challenge.payload.len() != 64 {
        return Err(JoinError::Io(format!("{addr}: not a show's relay")));
    }
    let (ns, relay_proof) = challenge.payload.split_at(32);
    let ns: [u8; 32] = ns.try_into().map_err(|_| JoinError::Io("a short challenge".into()))?;
    let door = Door::new(pass.key(), nc, ns);
    if !proves(relay_proof, &door.relay_proof()) {
        let _ = stream.shutdown(Shutdown::Both);
        return Err(JoinError::Refused(Refusal::WrongToken));
    }
    write_frame(&mut stream, None, PROVE, 0, 0, door.peer_proof(me.0).as_bytes()).map_err(io)?;
    let answer = read_frame(&mut reader, None, 0).map_err(io)?;
    match answer.kind {
        ACCEPT => {}
        REFUSE => return Err(JoinError::Refused(refusal_of(answer.a))),
        _ => return Err(JoinError::Io(format!("{addr}: the relay answered with something else"))),
    }
    stream.set_read_timeout(Some(SILENCE)).map_err(io)?;
    let session = door.session();
    let mut from_relay = Seal::new(session, Way::ToPeer);
    let stream = Arc::new(Mutex::new((stream, Seal::new(session, Way::ToRelay))));
    let inbox: Arc<(Mutex<Inbox>, Condvar)> = Arc::default();
    let leaving = Arc::new(AtomicBool::new(false));
    let (filling, counting, left) = (inbox.clone(), traffic.clone(), leaving.clone());
    thread::Builder::new()
        .name("lan carrier".into())
        .spawn(move || {
            while let Ok(frame) = read_frame(&mut reader, Some(&mut from_relay), MAX_MESSAGE) {
                if frame.kind == PING {
                    continue;
                }
                {
                    let mut inbox = guard(&filling.0);
                    let peer = PeerId(frame.a);
                    match frame.kind {
                        JOINED => {
                            inbox.peers.insert(peer);
                            inbox.events.push(Event::Joined { peer });
                        }
                        LEFT => {
                            inbox.peers.remove(&peer);
                            inbox.events.push(Event::Left { peer });
                        }
                        DATA => inbox.events.push(Event::Received {
                            from: peer,
                            bytes: frame.payload,
                        }),
                        _ => {}
                    }
                }
                filling.1.notify_all();
                counting.read();
            }
            // Ended (the relay stopped, the network went, a seal broke):
            // everyone this peer knew of is gone from here.
            let mut inbox = guard(&filling.0);
            if !left.load(Ordering::Acquire) {
                let peers: Vec<PeerId> = std::mem::take(&mut inbox.peers).into_iter().collect();
                inbox.events.extend(peers.into_iter().map(|peer| Event::Left { peer }));
            }
            inbox.closed = true;
            drop(inbox);
            filling.1.notify_all();
        })
        .map_err(io)?;
    let (pinging, closed, gone) = (stream.clone(), inbox.clone(), leaving.clone());
    thread::Builder::new()
        .name("lan carrier pings".into())
        .spawn(move || {
            loop {
                {
                    let shut = guard(&closed.0);
                    let shut = closed
                        .1
                        .wait_timeout_while(shut, PING_EVERY, |inbox| !inbox.closed)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0;
                    if shut.closed || gone.load(Ordering::Acquire) {
                        return;
                    }
                }
                let mut line = guard(&pinging);
                let (stream, seal) = &mut *line;
                if write_frame(stream, Some(seal), PING, 0, 0, &[]).is_err() {
                    let _ = stream.shutdown(Shutdown::Both);
                    return;
                }
            }
        })
        .map_err(io)?;
    Ok(LanCarrier {
        me,
        stream,
        inbox,
        traffic,
        leaving,
    })
}

impl LanCarrier {
    /// Whether the connection has ended.
    pub fn is_closed(&self) -> bool {
        guard(&self.inbox.0).closed
    }

    /// Wait until something has arrived to [`receive`](Carrier::receive),
    /// or the connection has ended, for at most `bound`. False when the
    /// bound passed first. Never called on an audio thread.
    pub fn wait(&self, bound: Duration) -> bool {
        let until = Instant::now() + bound;
        let mut inbox = guard(&self.inbox.0);
        while inbox.events.is_empty() && !inbox.closed {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            inbox = self.inbox.1.wait_timeout(inbox, left).unwrap_or_else(PoisonError::into_inner).0;
        }
        true
    }
}

impl Drop for LanCarrier {
    fn drop(&mut self) {
        self.leaving.store(true, Ordering::Release);
        // The relay reads the close as the last frame.
        self.traffic.wrote();
        let _ = guard(&self.stream).0.shutdown(Shutdown::Both);
        self.inbox.1.notify_all();
    }
}

impl Carrier for LanCarrier {
    fn me(&self) -> PeerId {
        self.me
    }

    fn peers(&self) -> Vec<PeerId> {
        guard(&self.inbox.0).peers.iter().copied().collect()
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
        let to = match to {
            To::Peer(peer) if peer != self.me && guard(&self.inbox.0).peers.contains(&peer) => peer.0,
            To::Peer(peer) => return Err(CarrierError::NoSuchPeer { peer }),
            To::Everyone => EVERYONE,
        };
        if self.is_closed() {
            return Err(CarrierError::Closed);
        }
        self.traffic.wrote();
        let mut line = guard(&self.stream);
        let (stream, seal) = &mut *line;
        write_frame(stream, Some(seal), DATA, self.me.0, to, &bytes).map_err(|_| {
            let _ = stream.shutdown(Shutdown::Both);
            CarrierError::Closed
        })
    }

    fn receive(&self) -> Vec<Event> {
        std::mem::take(&mut guard(&self.inbox.0).events)
    }
}
