//! A carrier between processes on one machine: a [`Relay`] listening on
//! `127.0.0.1` (a free port, chosen by the system and said), and every
//! peer a client of it ([`join`]). Nothing listens beyond loopback, and
//! nothing here reaches another machine.
//!
//! The relay hands each message to whom it's for and tells everyone who
//! came and went. It keeps the contract's promises (`carrier-conformance`,
//! `tests/conformance.rs`); delivery is ordered per sender and lossless
//! while a peer is connected, which is more than the contract asks.
//!
//! **Waiting without sleeping.** Everything in flight is counted in a
//! [`Traffic`] the relay and its peers share when they're in one process
//! (a test): every frame written counts once when written and once when
//! read, a peer leaving counts as a frame. [`Traffic::settle`] waits until
//! the two agree, bounded, on a condition variable.
//!
//! The wire: each frame is its length (u32, little-endian), a kind byte,
//! two u64s and the payload.

use std::sync::atomic::{AtomicBool, Ordering};
use std::{
    collections::BTreeSet,
    io::{self, BufReader, Read, Write},
    net::{Shutdown, SocketAddr, TcpListener, TcpStream},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};

use carrier::{Carrier, CarrierError, Event, PeerId, SMALLEST_MAX_MESSAGE, To};

/// The largest message, in bytes: the contract's smallest largest.
pub const MAX_MESSAGE: usize = SMALLEST_MAX_MESSAGE;

const HELLO: u8 = 0;
const DATA: u8 = 1;
const JOINED: u8 = 2;
const LEFT: u8 = 3;
/// `to` meaning everyone.
const EVERYONE: u64 = u64::MAX;
/// A frame's fixed part after its length: kind, two u64s.
const HEADER: usize = 1 + 8 + 8;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

// ── traffic ─────────────────────────────────────────────────────────────

/// Frames written and frames read, network-wide, for waiting on what's in
/// flight. Clone it to share it.
#[derive(Clone, Default)]
pub struct Traffic {
    counts: Arc<(Mutex<(u64, u64)>, Condvar)>,
}

impl Traffic {
    fn wrote(&self) {
        lock(&self.counts.0).0 += 1;
    }

    fn read(&self) {
        lock(&self.counts.0).1 += 1;
        self.counts.1.notify_all();
    }

    /// Wait until everything written has been read, for at most `bound`.
    /// False when the bound passed first.
    pub fn settle(&self, bound: Duration) -> bool {
        let until = Instant::now() + bound;
        let mut counts = lock(&self.counts.0);
        while counts.0 != counts.1 {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            counts = self.counts.1.wait_timeout(counts, left).unwrap_or_else(PoisonError::into_inner).0;
        }
        true
    }
}

// ── the wire ────────────────────────────────────────────────────────────

fn write_frame(stream: &mut TcpStream, kind: u8, a: u64, b: u64, payload: &[u8]) -> io::Result<()> {
    let length = u32::try_from(HEADER + payload.len()).map_err(|_| io::Error::other("too large"))?;
    let mut frame = Vec::with_capacity(4 + HEADER + payload.len());
    frame.extend_from_slice(&length.to_le_bytes());
    frame.push(kind);
    frame.extend_from_slice(&a.to_le_bytes());
    frame.extend_from_slice(&b.to_le_bytes());
    frame.extend_from_slice(payload);
    stream.write_all(&frame)
}

struct Frame {
    kind: u8,
    a: u64,
    b: u64,
    payload: Vec<u8>,
}

fn read_frame(reader: &mut impl Read) -> io::Result<Frame> {
    let mut length = [0; 4];
    reader.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length) as usize;
    if !(HEADER..=HEADER + MAX_MESSAGE).contains(&length) {
        return Err(io::Error::other("not a frame"));
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body)?;
    let word = |at: usize| u64::from_le_bytes(body[at..at + 8].try_into().expect("eight bytes"));
    Ok(Frame {
        kind: body[0],
        a: word(1),
        b: word(9),
        payload: body[HEADER..].to_vec(),
    })
}

// ── the relay ───────────────────────────────────────────────────────────

/// Who's connected, and how to write to each.
type Table = Arc<Mutex<Vec<(PeerId, TcpStream)>>>;

/// The relay every peer connects to. Dropping it stops listening; the
/// peers already connected stay until they leave.
pub struct Relay {
    addr: SocketAddr,
    stopping: Arc<AtomicBool>,
    listener: Option<thread::JoinHandle<()>>,
}

impl Relay {
    /// Listen on a free port on `127.0.0.1`.
    pub fn start() -> io::Result<Relay> {
        Relay::start_counted(Traffic::default())
    }

    /// The same, counting what it writes and reads in `traffic`.
    pub fn start_counted(traffic: Traffic) -> io::Result<Relay> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let addr = listener.local_addr()?;
        let table: Table = Arc::default();
        let stopping = Arc::new(AtomicBool::new(false));
        let stop = stopping.clone();
        let listener = thread::Builder::new().name("loopback relay".into()).spawn(move || {
            for stream in listener.incoming() {
                if stop.load(Ordering::Acquire) {
                    break;
                }
                let Ok(stream) = stream else { continue };
                let (table, traffic) = (table.clone(), traffic.clone());
                let _ = thread::Builder::new()
                    .name("loopback peer".into())
                    .spawn(move || serve(stream, &table, &traffic));
            }
        })?;
        Ok(Relay {
            addr,
            stopping,
            listener: Some(listener),
        })
    }

    /// Where peers connect: `127.0.0.1:<port>`.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        // Wake accept and release the port before returning. Each connected
        // peer has its own thread and a share of the routing table.
        self.stopping.store(true, Ordering::Release);
        if TcpStream::connect_timeout(&self.addr, Duration::from_millis(200)).is_ok()
            && let Some(listener) = self.listener.take()
        {
            let _ = listener.join();
        }
    }
}

/// One peer's connection, for as long as it lasts.
fn serve(stream: TcpStream, table: &Table, traffic: &Traffic) {
    let _ = stream.set_nodelay(true);
    let Ok(mut reader) = stream.try_clone().map(BufReader::new) else {
        return;
    };
    let Ok(hello) = read_frame(&mut reader) else { return };
    if hello.kind != HELLO {
        return;
    }
    let me = PeerId(hello.a);
    {
        let mut table = lock(table);
        let mut newcomer = stream;
        for (peer, other) in table.iter_mut() {
            // Each hears of the other; a write that fails is a peer leaving.
            traffic.wrote();
            let _ = write_frame(other, JOINED, me.0, 0, &[]);
            traffic.wrote();
            let _ = write_frame(&mut newcomer, JOINED, peer.0, 0, &[]);
        }
        table.push((me, newcomer));
    }
    traffic.read();
    while let Ok(frame) = read_frame(&mut reader) {
        if frame.kind == DATA {
            let mut table = lock(table);
            for (peer, other) in table.iter_mut() {
                let wanted = if frame.b == EVERYONE { *peer != me } else { peer.0 == frame.b };
                if wanted {
                    traffic.wrote();
                    let _ = write_frame(other, DATA, me.0, frame.b, &frame.payload);
                }
            }
        }
        traffic.read();
    }
    // Gone: everyone left hears it.
    let mut table = lock(table);
    table.retain(|(peer, _)| *peer != me);
    for (_, other) in table.iter_mut() {
        traffic.wrote();
        let _ = write_frame(other, LEFT, me.0, 0, &[]);
    }
    traffic.read();
}

// ── a peer ──────────────────────────────────────────────────────────────

/// What a peer's reader thread hands over.
#[derive(Default)]
struct Inbox {
    events: Vec<Event>,
    peers: BTreeSet<PeerId>,
}

/// One peer, connected to a [`Relay`]. Dropping it is leaving.
pub struct LoopbackCarrier {
    me: PeerId,
    stream: Mutex<TcpStream>,
    inbox: Arc<Mutex<Inbox>>,
    traffic: Traffic,
}

/// Join the relay at `addr` as `me`.
pub fn join(addr: SocketAddr, me: PeerId) -> io::Result<LoopbackCarrier> {
    join_counted(addr, me, Traffic::default())
}

/// The same, counting what it writes and reads in `traffic`.
pub fn join_counted(addr: SocketAddr, me: PeerId, traffic: Traffic) -> io::Result<LoopbackCarrier> {
    if !addr.ip().is_loopback() {
        return Err(io::Error::other("a loopback carrier connects to 127.0.0.1 only"));
    }
    let mut stream = TcpStream::connect(addr)?;
    stream.set_nodelay(true)?;
    traffic.wrote();
    write_frame(&mut stream, HELLO, me.0, 0, &[])?;
    let inbox: Arc<Mutex<Inbox>> = Arc::default();
    let mut reader = BufReader::new(stream.try_clone()?);
    let (filling, counting) = (inbox.clone(), traffic.clone());
    thread::Builder::new().name("loopback carrier".into()).spawn(move || {
        while let Ok(frame) = read_frame(&mut reader) {
            {
                let mut inbox = lock(&filling);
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
            counting.read();
        }
    })?;
    Ok(LoopbackCarrier {
        me,
        stream: Mutex::new(stream),
        inbox,
        traffic,
    })
}

impl Drop for LoopbackCarrier {
    fn drop(&mut self) {
        // The relay reads the close as the last frame.
        self.traffic.wrote();
        let _ = lock(&self.stream).shutdown(Shutdown::Both);
    }
}

impl Carrier for LoopbackCarrier {
    fn me(&self) -> PeerId {
        self.me
    }

    fn peers(&self) -> Vec<PeerId> {
        lock(&self.inbox).peers.iter().copied().collect()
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
            To::Peer(peer) if peer != self.me && lock(&self.inbox).peers.contains(&peer) => peer.0,
            To::Peer(peer) => return Err(CarrierError::NoSuchPeer { peer }),
            To::Everyone => EVERYONE,
        };
        self.traffic.wrote();
        write_frame(&mut lock(&self.stream), DATA, self.me.0, to, &bytes).map_err(|_| CarrierError::Closed)
    }

    fn receive(&self) -> Vec<Event> {
        std::mem::take(&mut lock(&self.inbox).events)
    }
}

// ── a network of relays ─────────────────────────────────────────────────

/// Sessions on this machine as a [`carrier::Network`]: sharing starts a
/// [`Relay`] on a free port of 127.0.0.1 (the invite is its address) and
/// joins it; connecting joins the relay at an invite's address, which must
/// be 127.0.0.1. `wrap` makes each carrier the service the host takes (the
/// assembly wraps it in `Traced`).
pub struct LoopbackNetwork {
    traffic: Traffic,
    wrap: Arc<dyn Fn(LoopbackCarrier) -> carrier::CarrierRef + Send + Sync>,
}

impl LoopbackNetwork {
    pub fn new(wrap: impl Fn(LoopbackCarrier) -> carrier::CarrierRef + Send + Sync + 'static) -> LoopbackNetwork {
        LoopbackNetwork::counted(Traffic::default(), wrap)
    }

    /// The same, counting what's in flight in `traffic` (a test waits on it).
    pub fn counted(traffic: Traffic, wrap: impl Fn(LoopbackCarrier) -> carrier::CarrierRef + Send + Sync + 'static) -> LoopbackNetwork {
        LoopbackNetwork {
            traffic,
            wrap: Arc::new(wrap),
        }
    }
}

fn unreachable(why: &io::Error) -> carrier::CarrierError {
    carrier::CarrierError::Unreachable { why: why.to_string() }
}

impl carrier::Network for LoopbackNetwork {
    fn share(&self, me: PeerId) -> Result<carrier::Shared, carrier::CarrierError> {
        let relay = Relay::start_counted(self.traffic.clone()).map_err(|why| unreachable(&why))?;
        let carrier = join_counted(relay.addr(), me, self.traffic.clone()).map_err(|why| unreachable(&why))?;
        Ok(carrier::Shared {
            invite: carrier::Invite::loopback(relay.addr().port()),
            carrier: (self.wrap)(carrier),
            keep: Box::new(relay),
        })
    }

    fn connect(&self, invite: &carrier::Invite, me: PeerId) -> Result<carrier::CarrierRef, carrier::CarrierError> {
        let port = invite.loopback_port()?;
        let addr = SocketAddr::from(([127, 0, 0, 1], port));
        join_counted(addr, me, self.traffic.clone())
            .map(|carrier| (self.wrap)(carrier))
            .map_err(|why| unreachable(&why))
    }
}

#[cfg(test)]
mod tests;
