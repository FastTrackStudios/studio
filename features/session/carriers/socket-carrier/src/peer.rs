//! A peer of a session's relay: a window's (or an engine's) carrier into
//! it. Joining checks the socket is this user's and private before the pass
//! goes anywhere, says hello with the pass, and waits for the relay's
//! answer: let in, or refused with the reason.

use std::{
    collections::BTreeSet,
    io::BufReader,
    os::unix::net::UnixStream,
    path::Path,
    sync::{
        Arc, Condvar, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use carrier::{Carrier, CarrierError, Event, PeerId, To};

use crate::door::{self, DoorError, Pass};
use crate::wire::{ACCEPT, DATA, EVERYONE, HELLO, JOINED, LEFT, MAX_MESSAGE, REFUSE, read_frame, refusal_of, write_frame};
use crate::{HostGone, Traffic, guard};

/// How long a relay may take to answer a hello: it answers at once, so
/// this only bounds a relay that's stuck.
const ANSWER: Duration = Duration::from_secs(10);

/// What a peer's reader thread hands over.
#[derive(Default)]
struct Inbox {
    events: Vec<Event>,
    peers: BTreeSet<PeerId>,
    /// The connection has ended.
    closed: bool,
}

/// One peer, let into a [`crate::Relay`]. Dropping it is leaving.
pub struct SocketCarrier {
    me: PeerId,
    stream: Mutex<UnixStream>,
    inbox: Arc<(Mutex<Inbox>, Condvar)>,
    traffic: Traffic,
    leaving: Arc<AtomicBool>,
    host_gone: HostGone,
}

/// Join the relay at `socket` as `me`, with `pass` (none: knocking).
///
/// # Errors
/// [`DoorError::Refused`] when the socket or its folder isn't this user's
/// and private, or the relay turns this peer away; [`DoorError::Io`] when
/// nothing answers there.
pub fn join(socket: &Path, me: PeerId, pass: Option<&Pass>) -> Result<SocketCarrier, DoorError> {
    join_with(socket, me, pass, Traffic::default(), HostGone::default())
}

/// The same, counting in `traffic`, and raising `host_gone` if the relay
/// closes this peer's connection (the host stopped the session).
///
/// # Errors
/// As [`join`].
pub fn join_with(
    socket: &Path,
    me: PeerId,
    pass: Option<&Pass>,
    traffic: Traffic,
    host_gone: HostGone,
) -> Result<SocketCarrier, DoorError> {
    let folder = socket
        .parent()
        .ok_or_else(|| DoorError::Io(format!("{} has no folder", socket.display())))?;
    door::check_private(folder, true)?;
    door::check_private(socket, false)?;
    let io = |why: std::io::Error| DoorError::Io(format!("{}: {why}", socket.display()));
    let mut stream = UnixStream::connect(socket).map_err(io)?;
    traffic.wrote();
    write_frame(&mut stream, HELLO, me.0, 0, pass.map_or(&[][..], Pass::bytes)).map_err(io)?;
    let mut reader = BufReader::new(stream.try_clone().map_err(io)?);
    stream.set_read_timeout(Some(ANSWER)).map_err(io)?;
    let answer = read_frame(&mut reader, 0).map_err(io)?;
    traffic.read();
    match answer.kind {
        ACCEPT => {}
        // The relay closes after refusing: nothing more is done with the
        // socket (macOS refuses even a timeout on it then).
        REFUSE => return Err(DoorError::Refused(refusal_of(answer.a))),
        _ => return Err(DoorError::Io("the relay answered with something else".into())),
    }
    stream.set_read_timeout(None).map_err(io)?;
    let inbox: Arc<(Mutex<Inbox>, Condvar)> = Arc::default();
    let leaving = Arc::new(AtomicBool::new(false));
    let (filling, counting, left, gone) = (inbox.clone(), traffic.clone(), leaving.clone(), host_gone.clone());
    thread::Builder::new()
        .name("socket carrier".into())
        .spawn(move || {
            while let Ok(frame) = read_frame(&mut reader, MAX_MESSAGE) {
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
            // The connection ended. Not by this peer leaving: the host
            // stopped, and everyone with it.
            if !left.load(Ordering::Acquire) {
                let mut inbox = guard(&filling.0);
                let peers: Vec<PeerId> = std::mem::take(&mut inbox.peers).into_iter().collect();
                inbox.events.extend(peers.into_iter().map(|peer| Event::Left { peer }));
                gone.raise();
                inbox.closed = true;
            }
            filling.1.notify_all();
        })
        .map_err(io)?;
    Ok(SocketCarrier {
        me,
        stream: Mutex::new(stream),
        inbox,
        traffic,
        leaving,
        host_gone,
    })
}

impl SocketCarrier {
    /// Whether the host stopped the session under this peer.
    pub fn host_gone(&self) -> bool {
        self.host_gone.is_raised()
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

impl Drop for SocketCarrier {
    fn drop(&mut self) {
        self.leaving.store(true, Ordering::Release);
        // The relay reads the close as the last frame.
        self.traffic.wrote();
        let _ = guard(&self.stream).shutdown(std::net::Shutdown::Both);
    }
}

impl Carrier for SocketCarrier {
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
        self.traffic.wrote();
        write_frame(&mut *guard(&self.stream), DATA, self.me.0, to, &bytes).map_err(|_| CarrierError::Closed)
    }

    fn receive(&self) -> Vec<Event> {
        std::mem::take(&mut guard(&self.inbox.0).events)
    }
}
