//! The DMX transport: one socket set and the USB serial ports, and a frame
//! out of them per universe at a bounded rate.
//!
//! The facade of the `dmx` feature. It owns the sockets, the rate
//! limiting and the Art-Net poll/reply loop; it owns no packet layout.
//! Every byte on the wire is built by a backend
//! (the `sacn` and `artnet` modules), which is what lets a
//! universe carry either protocol, or both, without this file knowing
//! how either is framed.
//!
//! ```text
//! encoder frame: HashMap<u16, [u8; 512]>
//!        │
//!        ▼
//!   Sender::send(&frame, now)      per universe: changed? due? keep-alive?
//!        ├── sacn::data_packet ──▶ multicast 239.255.x.y:5568 / unicast
//!        ├── artnet::art_dmx ────▶ broadcast :6454 / unicast
//!        └── Sink::frame(universe, &bytes)   the visualizer's loopback
//! ```
//!
//! The contract all three crates agree on -- `OutputConfig`, `Sink`,
//! `Status` -- is the `proto` module, re-exported at the root.

use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::hash::{Hash, Hasher};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub mod artnet;
pub mod proto;
pub mod sacn;
pub mod service;
pub mod usb;

pub use artnet::PortAddress;
pub use proto::*;

// ---------------------------------------------------------------------
// Rate limiting
// ---------------------------------------------------------------------

/// Decides, per universe, whether a frame goes out now: a changed frame
/// no sooner than `1/max_hz` after the last, an unchanged one no later
/// than `1/keepalive_hz` after the last.
// r[impl dmx.rate]
#[derive(Debug, Clone)]
pub struct RateLimiter {
    min_interval: Duration,
    keepalive: Duration,
    last_sent: Option<Instant>,
    last_frame: Option<[u8; 512]>,
    pending: bool,
    /// Times the last frame is still to be sent again.
    repeats: u8,
}

impl RateLimiter {
    #[must_use]
    pub fn new(max_hz: f32, keepalive_hz: f32) -> Self {
        let max_hz = if max_hz.is_finite() && max_hz > 0.0 {
            max_hz
        } else {
            default_max_hz()
        };
        let keepalive_hz = if keepalive_hz.is_finite() && keepalive_hz > 0.0 {
            keepalive_hz
        } else {
            default_keepalive_hz()
        };
        Self {
            min_interval: Duration::from_secs_f32(1.0 / max_hz),
            keepalive: Duration::from_secs_f32(1.0 / keepalive_hz),
            last_sent: None,
            last_frame: None,
            pending: false,
            repeats: 0,
        }
    }

    /// Should `frame` be sent at `now`? Call once per encoder tick;
    /// returns `true` at most `max_hz` times a second and at least
    /// `keepalive_hz` times a second once anything has been sent.
    pub fn should_send(&mut self, frame: &[u8; 512], now: Instant) -> bool {
        let changed = self.last_frame.as_ref() != Some(frame);
        // A change we could not send yet stays owed until the window opens,
        // even if the very next frame happens to equal the last one sent.
        self.pending |= changed;
        let send = match self.last_sent {
            None => true,
            Some(last) => {
                let since = now.saturating_duration_since(last);
                ((self.pending || self.repeats > 0) && since >= self.min_interval) || since >= self.keepalive
            }
        };
        if send {
            // A packet lost on the way isn't known here: a change goes out twice
            // more (E1.31 6.6.1), or a black out waits for the keep-alive.
            self.repeats = if self.pending {
                dmx_out::REPEATS
            } else {
                self.repeats.saturating_sub(1)
            };
            self.last_sent = Some(now);
            self.last_frame = Some(*frame);
            self.pending = false;
        }
        send
    }

    /// The frame just let through reached nobody: it's still owed, as soon as
    /// the window opens.
    pub const fn failed(&mut self) {
        self.pending = true;
    }

    /// Forget the last frame so the next tick sends regardless.
    pub const fn reset(&mut self) {
        self.last_sent = None;
        self.last_frame = None;
        self.pending = false;
    }
}

// ---------------------------------------------------------------------
// Sender
// ---------------------------------------------------------------------

/// Where the sockets bind. The defaults are what a real rig wants; tests
/// bind loopback on ephemeral ports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BindAddrs {
    pub sacn: SocketAddr,
    pub artnet: SocketAddr,
}

impl Default for BindAddrs {
    fn default() -> Self {
        Self {
            sacn: SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0),
            artnet: SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), artnet::ARTNET_PORT),
        }
    }
}

struct UniverseState {
    limiter: RateLimiter,
    sacn_seq: u8,
    artnet_seq: u8,
    sent_at: VecDeque<Instant>,
    last_sent: Option<Instant>,
}

impl UniverseState {
    fn new(output: &UniverseOutput) -> UniverseState {
        UniverseState {
            limiter: RateLimiter::new(output.max_hz, output.keepalive_hz),
            sacn_seq: 0,
            artnet_seq: 0,
            sent_at: VecDeque::new(),
            last_sent: None,
        }
    }
}

struct Inner {
    universes: HashMap<u16, UniverseState>,
    sink: Option<Box<dyn Sink>>,
    errors: Vec<String>,
    /// The error per (universe, protocol) target that fails now, so a dead
    /// node does not flood the list every tick and one that's back leaves it.
    reported: Reported,
    ended: Ended,
    nodes: Nodes,
}

/// A socket for each node sent to by its address, made at its first packet.
/// What waits for a node that isn't there fills its socket's buffer: another's
/// frames never wait behind it, nor does the caller.
type Nodes = HashMap<SocketAddr, UdpSocket>;

/// Send `pkt` to `node` on its own socket, from the address `shared` has.
fn send_to_node(nodes: &mut Nodes, shared: &UdpSocket, node: SocketAddr, pkt: &[u8]) -> std::io::Result<usize> {
    let sock = match nodes.entry(node) {
        std::collections::hash_map::Entry::Occupied(there) => there.into_mut(),
        std::collections::hash_map::Entry::Vacant(first) => {
            let sock = UdpSocket::bind(SocketAddr::new(shared.local_addr()?.ip(), 0))?;
            sock.set_nonblocking(true)?;
            // A subnet's broadcast address is a node's like any.
            sock.set_broadcast(true)?;
            first.insert(sock)
        }
    };
    sock.send_to(pkt, node).map_err(|why| match why.kind() {
        std::io::ErrorKind::WouldBlock => std::io::Error::new(why.kind(), "it isn't answering"),
        _ => why,
    })
}

/// The sACN streams ended, by universe: whether it's still ended, and when it
/// last began again.
type Ended = HashMap<u16, (bool, Option<Instant>)>;

/// A stream ended begins again at most this often: a node goes dark at the
/// end of one, so output switched off and on and off is a strobe.
const BEGINS_AGAIN: Duration = Duration::from_secs(1);

type Reported = HashMap<String, String>;

/// The transmit side. One per engine; `Clone`-free, share it in an `Arc`.
pub struct Sender {
    config: OutputConfig,
    source_name: String,
    cid: [u8; 16],
    sacn_socket: Option<UdpSocket>,
    artnet_socket: Option<Arc<UdpSocket>>,
    enabled: AtomicBool,
    stopped: AtomicBool,
    inner: Mutex<Inner>,
}

impl Sender {
    /// Open the sockets and get ready to send. Never panics and never
    /// fails: a socket that would not bind is reported in [`Sender::status`],
    /// and the other protocol still runs.
    // r[impl dmx.output-toggle]
    #[must_use]
    pub fn bind(config: &OutputConfig, source_name: &str) -> Self {
        Self::bind_at(config.clone(), source_name, BindAddrs::default())
    }

    /// [`Sender::bind`] with explicit bind addresses.
    #[must_use]
    pub fn bind_at(config: OutputConfig, source_name: &str, addrs: BindAddrs) -> Self {
        let mut errors = Vec::new();
        let sacn_socket = config.wants_sacn().then(|| open_sacn(addrs, &mut errors)).flatten();
        let artnet_socket = config.wants_artnet().then(|| open_artnet(addrs, &mut errors)).flatten();
        let universes = config
            .universes
            .iter()
            .filter(|(_, u)| u.has_protocol())
            .map(|(n, u)| (*n, UniverseState::new(u)))
            .collect();

        Self {
            cid: stable_cid(source_name),
            config,
            source_name: source_name.to_string(),
            sacn_socket,
            artnet_socket,
            enabled: AtomicBool::new(true),
            stopped: AtomicBool::new(false),
            inner: Mutex::new(Inner {
                universes,
                sink: None,
                errors,
                reported: Reported::default(),
                ended: Ended::new(),
                nodes: Nodes::new(),
            }),
        }
    }

    /// Send as `config` says from now on, on the sockets there are. A universe
    /// it leaves as it was goes on as if nothing happened; one that no longer
    /// goes out by sACN, or goes elsewhere, is let go of where it went.
    pub fn reconfigure(&mut self, config: OutputConfig, addrs: BindAddrs) {
        let sacn_of = |config: &OutputConfig, number: u16| {
            let output = config.universes.get(&number).filter(|output| output.enabled)?;
            output.sacn.clone()
        };
        let let_go: BTreeMap<u16, SacnOutput> = self
            .config
            .universes
            .keys()
            .filter_map(|number| {
                let mut gone = sacn_of(&self.config, *number)?;
                if let Some(now) = sacn_of(&config, *number) {
                    gone.multicast &= !now.multicast;
                    gone.unicast.retain(|target| !now.unicast.contains(target));
                }
                (gone.multicast || !gone.unicast.is_empty()).then_some((*number, gone))
            })
            .collect();
        self.terminate(&let_go);
        self.ends(
            let_go
                .iter()
                .filter(|(number, gone)| sacn_of(&self.config, **number).as_ref() == Some(*gone))
                .map(|(number, _)| *number),
        );
        let was = std::mem::replace(&mut self.config, config);
        let Inner {
            universes,
            errors,
            reported,
            nodes,
            ..
        } = self.inner.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut before = std::mem::take(universes);
        for (number, output) in self.config.universes.iter().filter(|(_, output)| output.has_protocol()) {
            let state = match before.remove(number) {
                Some(state) if was.universes.get(number) == Some(output) => state,
                Some(state) => UniverseState {
                    limiter: RateLimiter::new(output.max_hz, output.keepalive_hz),
                    ..state
                },
                None => UniverseState::new(output),
            };
            universes.insert(*number, state);
        }
        nodes.clear();
        // What fails still is said again.
        for (_, msg) in reported.drain() {
            errors.retain(|error| *error != msg);
        }
        if !self.config.wants_sacn() {
            self.sacn_socket = None;
        } else if self.sacn_socket.is_none() {
            errors.retain(|error| !error.starts_with("sACN: bind"));
            self.sacn_socket = open_sacn(addrs, errors);
        }
        if !self.config.wants_artnet() {
            self.artnet_socket = None;
            errors.retain(|error| !error.starts_with("Art-Net:"));
        } else if self.artnet_socket.is_none() {
            errors.retain(|error| !error.starts_with("Art-Net:"));
            self.artnet_socket = open_artnet(addrs, errors);
        }
    }

    /// Attach the loopback: every universe sent also lands here, as the
    /// same 512 bytes the packets carried.
    // r[impl dmx.loopback]
    #[must_use]
    pub fn with_sink(self, sink: Box<dyn Sink>) -> Self {
        self.set_sink(Some(sink));
        self
    }

    pub fn set_sink(&self, sink: Option<Box<dyn Sink>>) {
        self.lock().sink = sink;
    }

    pub const fn config(&self) -> &OutputConfig {
        &self.config
    }

    pub fn source_name(&self) -> &str {
        &self.source_name
    }

    /// The component identifier every sACN packet from this process carries.
    pub const fn cid(&self) -> &[u8; 16] {
        &self.cid
    }

    /// The desk toggle. Off means nothing leaves the socket — not even
    /// keep-alives — and the next enable resends every universe at once.
    // r[impl dmx.output-toggle]
    pub fn set_enabled(&self, enabled: bool) {
        let was = self.enabled.swap(enabled, Ordering::SeqCst);
        if enabled && !was {
            for u in self.lock().universes.values_mut() {
                u.limiter.reset();
            }
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::SeqCst) && !self.stopped.load(Ordering::SeqCst)
    }

    /// Offer the encoder's frame. Each configured universe present in
    /// `frame` goes out if its rate limiter says so; the rest wait.
    // r[impl dmx.one-frame]
    // r[impl dmx.rate]
    // r[impl dmx.sequence]
    // The lock genuinely needs to stay held for the whole per-universe loop
    // below: a sequence number, `sent_at` and the loopback sink all have to
    // move together per frame, and dropping it mid-loop to placate the lint
    // would let a concurrent `send`/`stop` interleave universes.
    #[expect(
        clippy::significant_drop_tightening,
        reason = "the lock is held for the whole per-universe update on purpose; see the comment above"
    )]
    pub fn send(&self, frame: &HashMap<u16, [u8; 512]>, now: Instant) {
        if !self.is_enabled() {
            return;
        }
        let mut inner = self.lock();
        let inner = &mut *inner;
        for (number, cfg) in &self.config.universes {
            if !cfg.enabled {
                continue;
            }
            let Some(data) = frame.get(number) else {
                continue;
            };
            let Some(state) = inner.universes.get_mut(number) else {
                continue;
            };
            let soon = |began: &Option<Instant>| began.is_some_and(|began| now.saturating_duration_since(began) < BEGINS_AGAIN);
            let waits = cfg.sacn.is_some() && inner.ended.get(number).is_some_and(|(ended, began)| *ended && soon(began));
            if (waits && cfg.artnet.is_none() && cfg.usb.is_none()) || !state.limiter.should_send(data, now) {
                continue;
            }
            // Its sACN, still waiting, is owed.
            let mut arrived = !waits;
            if let Some((ended, began)) = inner.ended.get_mut(number).filter(|(ended, _)| *ended && !waits) {
                (*ended, *began) = (false, Some(now));
            }
            if !waits && let (Some(sacn), Some(sock)) = (&cfg.sacn, &self.sacn_socket) {
                let pkt = sacn::data_packet(&self.cid, &self.source_name, sacn.priority, state.sacn_seq, *number, data);
                state.sacn_seq = state.sacn_seq.wrapping_add(1);
                arrived &= send_sacn(sock, sacn, *number, &pkt, &mut inner.nodes, &mut inner.errors, &mut inner.reported);
            }
            if let (Some((art, taken)), Some(sock)) = (
                self.config.artnet_free(*number, |other| frame.contains_key(&other)),
                &self.artnet_socket,
            ) {
                let art = &art;
                let key = format!("artnet/{number}/taken");
                if let Some(other) = taken {
                    let why = format!("Art-Net: universe {number} isn't sent where universe {other} has its address");
                    record(&mut inner.errors, &mut inner.reported, key, why);
                } else {
                    recovered(&mut inner.errors, &mut inner.reported, &key);
                }
                let pkt = artnet::art_dmx(state.artnet_seq, PortAddress::from(art), data);
                // Art-Net's sequence is 1..=255; 0 means "not used".
                state.artnet_seq = match state.artnet_seq.wrapping_add(1) {
                    0 => 1,
                    n => n,
                };
                arrived &= send_artnet(sock, art, *number, &pkt, &mut inner.nodes, &mut inner.errors, &mut inner.reported);
            }
            if !arrived {
                // A cable out for a moment: a black out isn't left for the
                // next keep-alive.
                state.limiter.failed();
            }
            state.last_sent = Some(now);
            state.sent_at.push_back(now);
            while let Some(t) = state.sent_at.front() {
                if now.saturating_duration_since(*t) > Duration::from_secs(1) {
                    state.sent_at.pop_front();
                } else {
                    break;
                }
            }
            // The loopback sees the frame whether or not a socket took it:
            // the visualizer must show the bytes the engine *meant* to send.
            if let Some(sink) = inner.sink.as_mut() {
                sink.frame(*number, data);
            }
        }
    }

    /// Leave every sACN universe: the stream-terminated frame, three
    /// times, so nodes release it at once. Output is disabled afterwards;
    /// `set_enabled(true)` starts it again.
    // r[impl dmx.sacn.addressing]
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        let every = self
            .config
            .universes
            .iter()
            .filter_map(|(number, output)| Some((*number, output.sacn.clone()?)))
            .collect();
        self.terminate(&every);
        self.ends(every.keys().copied());
    }

    /// `universes`' sACN streams end everywhere they went.
    fn ends(&self, universes: impl Iterator<Item = u16>) {
        let mut inner = self.lock();
        for number in universes {
            inner.ended.entry(number).or_default().0 = true;
        }
    }

    /// The stream-terminated frame, three times, to where each universe of
    /// `let_go` went by sACN, if it has.
    #[expect(
        clippy::significant_drop_tightening,
        reason = "the lock is held for the whole per-universe terminate loop on purpose"
    )]
    fn terminate(&self, let_go: &BTreeMap<u16, SacnOutput>) {
        let mut inner = self.lock();
        let inner = &mut *inner;
        let Some(sock) = &self.sacn_socket else {
            return;
        };
        for (number, sacn) in let_go {
            let Some(state) = inner.universes.get_mut(number) else { continue };
            if state.last_sent.is_none() {
                continue; // never claimed, nothing to release
            }
            for _ in 0..3 {
                let pkt = sacn::terminate_packet(&self.cid, &self.source_name, sacn.priority, state.sacn_seq, *number);
                state.sacn_seq = state.sacn_seq.wrapping_add(1);
                send_sacn(sock, sacn, *number, &pkt, &mut inner.nodes, &mut inner.errors, &mut inner.reported);
            }
            state.limiter.reset();
        }
    }

    /// Start again after [`Sender::stop`].
    pub fn restart(&self) {
        self.stopped.store(false, Ordering::SeqCst);
        // Whichever way each goes: a frame offered next goes out at once.
        for universe in self.lock().universes.values_mut() {
            universe.limiter.reset();
        }
        self.set_enabled(true);
    }

    /// What the desk shows.
    // r[impl dmx.output-toggle]
    pub fn status(&self) -> Status {
        let inner = self.lock();
        let has_socket = self.sacn_socket.is_some() || self.artnet_socket.is_some();
        let per_universe = self
            .config
            .universes
            .iter()
            .filter(|(_, u)| u.enabled)
            .map(|(n, u)| {
                let mut protocols = Vec::new();
                if u.sacn.is_some() && self.sacn_socket.is_some() {
                    protocols.push(Protocol::Sacn);
                }
                if u.artnet.is_some() && self.artnet_socket.is_some() {
                    protocols.push(Protocol::Artnet);
                }
                let state = inner.universes.get(n);
                UniverseStatus {
                    universe: *n,
                    protocols,
                    last_sent: state.and_then(|s| s.last_sent),
                    hz: state.map_or(0.0, |s| sent_count_as_hz(s.sent_at.len())),
                }
            })
            .collect::<Vec<_>>();
        Status {
            enabled: self.is_enabled(),
            sending: self.is_enabled() && has_socket && per_universe.iter().any(|u| !u.protocols.is_empty()),
            per_universe,
            errors: inner.errors.clone(),
        }
    }

    /// The address a poll reply should advertise: the Art-Net socket's
    /// own, or the unspecified address when it is not bound to one.
    fn advertised_ip(&self) -> Ipv4Addr {
        match self.artnet_socket.as_ref().and_then(|s| s.local_addr().ok()) {
            Some(SocketAddr::V4(a)) if !a.ip().is_unspecified() => *a.ip(),
            _ => Ipv4Addr::UNSPECIFIED,
        }
    }

    /// The `ArtPollReply` packets that describe this source: one per
    /// (net, sub-net) page of up to four universes.
    // r[impl dmx.artnet.addressing]
    pub fn poll_replies(&self) -> Vec<Vec<u8>> {
        let mut pages: BTreeMap<(u8, u8), Vec<u8>> = BTreeMap::new();
        for cfg in self.config.universes.values().filter(|u| u.enabled) {
            if let Some(a) = &cfg.artnet {
                let pa = PortAddress::from(a);
                pages.entry((pa.net, pa.subnet)).or_default().push(pa.universe);
            }
        }
        let ip = self.advertised_ip();
        let mut out = Vec::new();
        let mut bind_index = 1u8;
        for ((net, subnet), universes) in pages {
            for chunk in universes.chunks(4) {
                out.push(artnet::art_poll_reply(&artnet::PollReply {
                    ip,
                    short_name: "Ignition".into(),
                    long_name: format!("Ignition - {}", self.source_name),
                    node_report: format!("#0001 [{bind_index:04}] Ignition"),
                    net,
                    subnet,
                    universes: chunk.to_vec(),
                    bind_index,
                }));
                bind_index = bind_index.wrapping_add(1).max(1);
            }
        }
        out
    }

    /// Read whatever is waiting on the Art-Net socket (up to the socket's
    /// read timeout, 250 ms) and answer each `ArtPoll`. Returns how many
    /// polls were answered. Drive this from a thread, or use
    /// [`Sender::poll_reply_loop`].
    // r[impl dmx.artnet.addressing]
    pub fn respond_to_polls(&self) -> usize {
        let Some(sock) = &self.artnet_socket else {
            return 0;
        };
        let mut buf = [0u8; 1024];
        let mut answered: usize = 0;
        loop {
            match sock.recv_from(&mut buf) {
                Ok((len, from)) => {
                    // `recv_from` never returns a length past the buffer it
                    // filled, but the data is still bytes off the wire, and
                    // `get` costs nothing here for the guarantee.
                    let Some(bytes) = buf.get(..len) else {
                        continue;
                    };
                    if let Some(artnet::Packet::Poll(_)) = artnet::parse(bytes) {
                        let target = artnet::reply_target(from);
                        for reply in self.poll_replies() {
                            if let Err(e) = sock.send_to(&reply, target) {
                                self.lock().errors.push(format!("Art-Net: poll reply to {target} failed: {e}"));
                            }
                        }
                        answered = answered.saturating_add(1);
                    }
                    // Anything else on the port (another controller's
                    // ArtDmx, replies) is not ours to handle.
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::TimedOut => {
                    return answered;
                }
                Err(e) => {
                    self.lock().errors.push(format!("Art-Net: recv failed: {e}"));
                    return answered;
                }
            }
        }
    }

    /// Answer polls until `stop()` is called. Meant for a dedicated thread:
    /// `let s = sender.clone(); thread::spawn(move || s.poll_reply_loop());`
    pub fn poll_reply_loop(&self) {
        while !self.stopped.load(Ordering::SeqCst) {
            if self.artnet_socket.is_none() {
                return;
            }
            self.respond_to_polls();
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// The sACN socket; `None` with the reason in `errors`.
fn open_sacn(addrs: BindAddrs, errors: &mut Vec<String>) -> Option<UdpSocket> {
    match UdpSocket::bind(addrs.sacn) {
        Ok(s) => {
            let _ = s.set_multicast_ttl_v4(4);
            let _ = s.set_multicast_loop_v4(true);
            Some(s)
        }
        Err(e) => {
            errors.push(format!("sACN: bind {} failed: {e}", addrs.sacn));
            None
        }
    }
}

/// The Art-Net socket; `None` with the reason in `errors`.
fn open_artnet(addrs: BindAddrs, errors: &mut Vec<String>) -> Option<Arc<UdpSocket>> {
    match UdpSocket::bind(addrs.artnet).or_else(|_| {
        // 6454 is taken (often by our own visualizer's listener): sent from
        // any other, nothing is lost but a poll nobody here would answer.
        UdpSocket::bind(SocketAddr::new(addrs.artnet.ip(), 0))
    }) {
        Ok(s) => {
            if let Err(e) = s.set_broadcast(true) {
                errors.push(format!("Art-Net: set_broadcast failed: {e}"));
            }
            let _ = s.set_read_timeout(Some(Duration::from_millis(250)));
            Some(Arc::new(s))
        }
        Err(e) => {
            errors.push(format!("Art-Net: bind failed: {e}"));
            None
        }
    }
}

/// `sent_at.len()` — how many frames went out in the trailing second — as
/// a rate for [`Status`]. Bounded above by whatever `max_hz` a venue
/// config can hold (nothing sane runs a universe past a few hundred Hz),
/// nowhere near where an `f32` mantissa starts dropping counts.
#[expect(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "sent_at.len() is bounded by realistic frame rates; see the doc comment"
)]
const fn sent_count_as_hz(count: usize) -> f32 {
    count as f32
}

fn record(errors: &mut Vec<String>, reported: &mut Reported, key: String, msg: String) {
    if let std::collections::hash_map::Entry::Vacant(first) = reported.entry(key) {
        errors.push(msg.clone());
        first.insert(msg);
    }
}

/// `key`'s target took a packet: what it was reported for is over.
fn recovered(errors: &mut Vec<String>, reported: &mut Reported, key: &str) {
    if let Some(msg) = reported.remove(key) {
        errors.retain(|error| *error != msg);
    }
}

/// `i` is the enumerate index of a 16-byte CID's 8-byte halves — always 0
/// or 1 — widened to a fixed-width type so the hash salt (and so the CID
/// itself) does not change between a 32-bit and a 64-bit build.
#[expect(
    clippy::as_conversions,
    reason = "usize -> u64 is infallible on every target this ships to; see the doc comment"
)]
const fn chunk_salt(i: usize) -> u64 {
    i as u64
}

/// Send to every target of `cfg`; whether each took it.
fn send_sacn(
    sock: &UdpSocket,
    cfg: &SacnOutput,
    universe: u16,
    pkt: &[u8],
    nodes: &mut Nodes,
    errors: &mut Vec<String>,
    reported: &mut Reported,
) -> bool {
    let mut every = true;
    if cfg.multicast {
        let target = sacn::multicast_addr(universe);
        let key = format!("sacn/{universe}/multicast");
        match sock.send_to(pkt, target) {
            Ok(_) => {
                recovered(errors, reported, &key);
            }
            Err(e) => {
                every = false;
                record(
                    errors,
                    reported,
                    key,
                    format!("sACN: universe {universe} multicast to {target} failed: {e}"),
                );
            }
        }
    }
    for target in &cfg.unicast {
        let key = format!("sacn/{universe}/{target}");
        match send_to_node(nodes, sock, *target, pkt) {
            Ok(_) => {
                recovered(errors, reported, &key);
            }
            Err(e) => {
                every = false;
                record(
                    errors,
                    reported,
                    key,
                    format!("sACN: universe {universe} unicast to {target} failed: {e}"),
                );
            }
        }
    }
    every
}

/// Send to every target of `cfg`; whether each took it.
fn send_artnet(
    sock: &UdpSocket,
    cfg: &ArtnetOutput,
    universe: u16,
    pkt: &[u8],
    nodes: &mut Nodes,
    errors: &mut Vec<String>,
    reported: &mut Reported,
) -> bool {
    let mut every = true;
    if cfg.broadcast {
        let target = SocketAddr::new(IpAddr::V4(cfg.broadcast_addr), artnet::ARTNET_PORT);
        let key = format!("artnet/{universe}/broadcast");
        match sock.send_to(pkt, target) {
            Ok(_) => {
                recovered(errors, reported, &key);
            }
            Err(e) => {
                every = false;
                record(
                    errors,
                    reported,
                    key,
                    format!("Art-Net: universe {universe} broadcast to {target} failed: {e}"),
                );
            }
        }
    }
    for target in &cfg.unicast {
        let key = format!("artnet/{universe}/{target}");
        match send_to_node(nodes, sock, *target, pkt) {
            Ok(_) => {
                recovered(errors, reported, &key);
            }
            Err(e) => {
                every = false;
                record(
                    errors,
                    reported,
                    key,
                    format!("Art-Net: universe {universe} unicast to {target} failed: {e}"),
                );
            }
        }
    }
    every
}

/// A CID that is the same every time this machine runs this source name.
///
/// So a node sees one source across restarts (E1.31 §6.2.3 wants the CID
/// to persist), and different for two Ignitions on two machines.
// r[impl dmx.sacn.priority]
#[must_use]
pub fn stable_cid(source_name: &str) -> [u8; 16] {
    let host = std::env::var("HOSTNAME")
        .ok()
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .filter(|host| !host.trim().is_empty())
        // A Mac has neither in an app: every one of them would be one source.
        .or_else(host_name)
        // An iPhone says "localhost", all of them: one of its own then, for
        // as long as the app runs.
        .filter(|host| host.trim() != "localhost")
        .unwrap_or_else(|| {
            static OWN: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
            let own = || std::hash::BuildHasher::hash_one(&std::hash::RandomState::new(), "own");
            OWN.get_or_init(own).to_string()
        });
    cid_of(host.trim(), source_name)
}

/// The machine's name, as the system has it.
fn host_name() -> Option<String> {
    let mut name = [0u8; 256];
    // SAFETY: the buffer is ours, and its length is said.
    if unsafe { libc::gethostname(name.as_mut_ptr().cast(), name.len()) } != 0 {
        return None;
    }
    let end = name.iter().position(|byte| *byte == 0).unwrap_or(name.len());
    let name = String::from_utf8_lossy(name.get(..end)?).trim().to_owned();
    (!name.is_empty()).then_some(name)
}

fn cid_of(host: &str, source_name: &str) -> [u8; 16] {
    let mut out = [0u8; 16];
    for (i, chunk) in out.chunks_mut(8).enumerate() {
        let mut h = DefaultHasher::new();
        // Two independent halves from the same inputs; the salt makes
        // them differ.
        (chunk_salt(i), "ignition-io", host, source_name).hash(&mut h);
        chunk.copy_from_slice(&h.finish().to_be_bytes());
    }
    // Mark it as a version-4 (random-style) UUID with the RFC variant so
    // tools that pretty-print CIDs are not confused.
    out[6] = (out[6] & 0x0f) | 0x40;
    out[8] = (out[8] & 0x3f) | 0x80;
    out
}

#[cfg(test)]
mod tests {
    mod conformance;
    mod device;
    mod ports;
    mod serial;
    mod usb;

    use super::*;
    use std::sync::mpsc;

    fn cfg_json() -> &'static str {
        r#"{ "universes": { "1": { "sacn": { "priority": 100 }, "artnet": { "net": 0, "subnet": 0, "universe": 0 } } } }"#
    }

    /// r[verify dmx.venue-config]
    #[test]
    fn config_deserialises_the_venue_shape_with_defaults_and_round_trips() {
        let cfg: OutputConfig = serde_json::from_str(cfg_json()).unwrap();
        let u = &cfg.universes[&1];
        assert!(u.enabled);
        // Exact equality is right here: these came straight from serde's
        // `#[serde(default)]` constants, not through any float arithmetic.
        assert!((u.max_hz - 44.0).abs() < f32::EPSILON);
        assert!((u.keepalive_hz - 1.0).abs() < f32::EPSILON);
        let s = u.sacn.as_ref().unwrap();
        assert_eq!(s.priority, 100);
        assert!(s.multicast);
        assert!(s.unicast.is_empty());
        let a = u.artnet.as_ref().unwrap();
        assert_eq!(PortAddress::from(a), PortAddress::new(0, 0, 0));
        assert!(a.broadcast);
        assert_eq!(a.broadcast_addr, Ipv4Addr::BROADCAST);

        let json = serde_json::to_string(&cfg).unwrap();
        let back: OutputConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(back, cfg);

        // From a manifest's flattened extras.
        let mut extra = serde_json::Map::new();
        extra.insert("dmx".into(), serde_json::from_str(cfg_json()).unwrap());
        assert_eq!(OutputConfig::from_venue_extra(&extra).unwrap(), cfg);
        assert!(!OutputConfig::from_venue_extra(&serde_json::Map::default()).unwrap().has_output());
    }

    /// r[verify dmx.rate]
    #[test]
    fn rate_limiter_caps_at_44_hz_and_keeps_alive_at_1_hz() {
        let mut rl = RateLimiter::new(44.0, 1.0);
        let t0 = Instant::now();
        let a = [1u8; 512];
        let b = [2u8; 512];
        assert!(rl.should_send(&a, t0), "first frame always goes");
        assert!(!rl.should_send(&b, t0 + Duration::from_millis(5)), "changed but too soon");
        assert!(!rl.should_send(&b, t0 + Duration::from_millis(20)), "still inside 1/44 s");
        assert!(rl.should_send(&b, t0 + Duration::from_millis(23)), "window open, change owed");
        // Unchanged: twice more in case it was lost, then nothing until the
        // keep-alive.
        assert!(!rl.should_send(&b, t0 + Duration::from_millis(30)), "no faster for that");
        assert!(rl.should_send(&b, t0 + Duration::from_millis(46)));
        assert!(rl.should_send(&b, t0 + Duration::from_millis(69)));
        let t1 = t0 + Duration::from_millis(69);
        assert!(!rl.should_send(&b, t1 + Duration::from_millis(23)));
        assert!(!rl.should_send(&b, t1 + Duration::from_millis(500)));
        assert!(!rl.should_send(&b, t1 + Duration::from_millis(999)));
        assert!(rl.should_send(&b, t1 + Duration::from_secs(1)), "keep-alive at 1 Hz");

        // Over one simulated second of a changing frame, at most 44 go out.
        let mut rl = RateLimiter::new(44.0, 1.0);
        let mut sent = 0;
        for i in 0..1000u64 {
            let mut f = [0u8; 512];
            // Same wrap `as u8` gave: only distinctness across frames
            // matters here, not the exact byte.
            f[0] = u8::try_from(i % 256).unwrap_or(0);
            if rl.should_send(&f, t0 + Duration::from_millis(i)) {
                sent += 1;
            }
        }
        assert!((40..=45).contains(&sent), "sent {sent} in 1 s at 44 Hz");
    }

    #[test]
    fn a_change_that_arrived_too_soon_is_not_lost_when_the_frame_reverts() {
        let mut rl = RateLimiter::new(44.0, 1.0);
        let t0 = Instant::now();
        assert!(rl.should_send(&[0; 512], t0));
        assert!(!rl.should_send(&[9; 512], t0 + Duration::from_millis(1)));
        // The encoder is back to the old bytes, but a receiver that missed
        // the blip is still in sync, so nothing is owed... except we said
        // pending stays owed. Either is defensible; we choose to resend so a
        // node that *did* see the blip is guaranteed to see the revert.
        assert!(rl.should_send(&[0; 512], t0 + Duration::from_millis(30)));
    }

    #[test]
    fn cid_is_stable_for_a_name_and_differs_between_names() {
        let a = stable_cid("Ignition");
        assert_eq!(a, stable_cid("Ignition"));
        assert_ne!(a, stable_cid("Other"));
        assert_eq!(a[6] >> 4, 4, "version nibble");
        assert_eq!(a[8] & 0xc0, 0x80, "variant bits");
    }

    fn loopback(port: u16) -> SocketAddr {
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)
    }

    fn local_receiver() -> (UdpSocket, SocketAddr) {
        let s = UdpSocket::bind(loopback(0)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let addr = s.local_addr().unwrap();
        (s, addr)
    }

    fn test_sender(sacn_to: SocketAddr, artnet_to: SocketAddr) -> Sender {
        let mut cfg = OutputConfig::default();
        cfg.universes.insert(
            1,
            UniverseOutput {
                sacn: Some(SacnOutput {
                    priority: 120,
                    unicast: vec![sacn_to],
                    multicast: false,
                }),
                artnet: Some(ArtnetOutput {
                    net: 0,
                    subnet: 1,
                    universe: 2,
                    unicast: vec![artnet_to],
                    broadcast: false,
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
        Sender::bind_at(
            cfg,
            "Ignition test",
            BindAddrs {
                sacn: loopback(0),
                artnet: loopback(0),
            },
        )
    }

    fn recv(s: &UdpSocket) -> Vec<u8> {
        let mut buf = [0u8; 1024];
        let (n, _) = s.recv_from(&mut buf).expect("a packet within the timeout");
        buf[..n].to_vec()
    }

    /// Two universes to one address of one node would show in turn, a flicker
    /// neither has: the first goes out, and the status says so.
    #[test]
    fn a_universe_at_anothers_artnet_address_is_not_sent() {
        let (rx, node) = local_receiver();
        let at = |universe: u8| UniverseOutput {
            artnet: Some(ArtnetOutput {
                universe,
                unicast: vec![node],
                broadcast: false,
                ..Default::default()
            }),
            ..Default::default()
        };
        let addrs = BindAddrs {
            sacn: loopback(0),
            artnet: loopback(0),
        };
        let mut cfg = OutputConfig::default();
        cfg.universes.insert(1, at(0));
        cfg.universes.insert(2, at(0));
        let mut sender = Sender::bind_at(cfg.clone(), "Ignition test", addrs);
        let frame = HashMap::from([(1u16, [255u8; 512]), (2, [0; 512])]);
        let t0 = Instant::now();
        let level = |rx: &UdpSocket| match artnet::parse(&recv(rx)).unwrap() {
            artnet::Packet::Dmx { port_address, data, .. } => (port_address, data[0]),
            other => panic!("{other:?}"),
        };
        for tick in 0..2 {
            sender.send(&frame, t0 + Duration::from_millis(tick * 30));
        }
        let first = (PortAddress::new(0, 0, 0), 255);
        assert_eq!((level(&rx), level(&rx)), (first, first));
        assert!(sender.status().errors[0].contains("universe 2 isn't sent where"));
        // Put at an address of its own, it goes out.
        cfg.universes.insert(2, at(1));
        sender.reconfigure(cfg, addrs);
        sender.send(&frame, t0 + Duration::from_millis(1100));
        assert_eq!((level(&rx), level(&rx)), (first, (PortAddress::new(0, 0, 1), 0)));
        assert!(sender.status().errors.is_empty());
    }

    /// r[verify dmx.protocols]
    /// r[verify dmx.one-frame]
    /// r[verify dmx.sacn.priority]
    /// r[verify dmx.sequence]
    /// r[verify dmx.loopback]
    #[test]
    fn what_is_sent_on_loopback_is_what_the_receiver_parses_and_what_the_sink_saw() {
        let (sacn_rx, sacn_addr) = local_receiver();
        let (art_rx, art_addr) = local_receiver();
        let (tx, sink_rx) = mpsc::channel::<(u16, [u8; 512])>();
        let sender = test_sender(sacn_addr, art_addr).with_sink(Box::new(move |u: u16, d: &[u8; 512]| {
            tx.send((u, *d)).unwrap();
        }));
        let st = sender.status();
        assert!(st.errors.is_empty(), "{:?}", st.errors);
        assert!(st.sending);
        assert_eq!(st.per_universe[0].protocols, vec![Protocol::Sacn, Protocol::Artnet]);

        let mut data = [0u8; 512];
        data[0] = 200;
        data[511] = 17;
        let mut frame = HashMap::new();
        frame.insert(1u16, data);
        frame.insert(7u16, [3u8; 512]); // unconfigured: must not be sent
        let t0 = Instant::now();
        sender.send(&frame, t0);

        let s = sacn::parse(&recv(&sacn_rx)).unwrap();
        assert_eq!(s.cid, *sender.cid());
        assert_eq!(s.source_name, "Ignition test");
        assert_eq!(s.priority, 120);
        assert_eq!(s.sequence, 0);
        assert_eq!(s.universe, 1);
        assert_eq!(s.data, data.to_vec());

        match artnet::parse(&recv(&art_rx)).unwrap() {
            artnet::Packet::Dmx {
                sequence,
                port_address,
                data: d,
            } => {
                assert_eq!(sequence, 0);
                assert_eq!(port_address, PortAddress::new(0, 1, 2));
                assert_eq!(d, data.to_vec());
            }
            other => panic!("{other:?}"),
        }
        let (u, d) = sink_rx.recv().unwrap();
        assert_eq!((u, d), (1, data));
        assert!(sink_rx.try_recv().is_err(), "universe 7 is not configured");

        // Second frame, changed, after the rate window: sequence advances.
        data[1] = 1;
        frame.insert(1, data);
        sender.send(&frame, t0 + Duration::from_millis(30));
        assert_eq!(sacn::parse(&recv(&sacn_rx)).unwrap().sequence, 1);
        let st = sender.status();
        assert!((st.per_universe[0].hz - 2.0).abs() < f32::EPSILON);
        assert!(st.per_universe[0].last_sent.is_some());
    }

    /// r[verify dmx.sequence]
    #[test]
    fn sequence_numbers_wrap_at_255() {
        let (sacn_rx, sacn_addr) = local_receiver();
        let (art_rx, art_addr) = local_receiver();
        let sender = test_sender(sacn_addr, art_addr);
        let t0 = Instant::now();
        let mut frame = HashMap::new();
        let mut last_sacn = 0u8;
        let mut last_art = 0u8;
        for i in 0..260u32 {
            let mut d = [0u8; 512];
            // Same wrap `as u8` gave for the low byte; `i` never exceeds
            // 260 so the high byte fits `u8` without truncating anything.
            d[0] = u8::try_from(i % 256).unwrap_or(0);
            d[1] = u8::try_from(i >> 8).unwrap_or(0);
            frame.insert(1u16, d);
            sender.send(&frame, t0 + Duration::from_millis(u64::from(i) * 25));
            last_sacn = sacn::parse(&recv(&sacn_rx)).unwrap().sequence;
            if let Some(artnet::Packet::Dmx { sequence, .. }) = artnet::parse(&recv(&art_rx)) {
                last_art = sequence;
            }
        }
        // 260 sACN sends: 0..=255 then 0,1,2,3.
        assert_eq!(last_sacn, 3);
        // Art-Net skips 0 after wrapping: 0..=255 then 1,2,3,4.
        assert_eq!(last_art, 4);
    }

    /// r[verify dmx.sacn.addressing]
    /// r[verify dmx.output-toggle]
    #[test]
    fn stop_terminates_three_times_and_the_toggle_silences_output() {
        let (sacn_rx, sacn_addr) = local_receiver();
        let (_art_rx, art_addr) = local_receiver();
        let sender = test_sender(sacn_addr, art_addr);
        let mut frame = HashMap::new();
        frame.insert(1u16, [5u8; 512]);
        let t0 = Instant::now();

        sender.set_enabled(false);
        assert!(!sender.status().sending);
        sender.send(&frame, t0);
        assert!(sacn_rx.recv_from(&mut [0u8; 1024]).is_err(), "disabled sends nothing");

        sender.set_enabled(true);
        sender.send(&frame, t0 + Duration::from_secs(1));
        assert!(!sacn::parse(&recv(&sacn_rx)).unwrap().is_terminated());

        sender.stop();
        for i in 0..3 {
            let p = sacn::parse(&recv(&sacn_rx)).unwrap();
            assert!(p.is_terminated(), "terminate #{i}");
            assert_eq!(p.sequence, 1 + i);
            assert_eq!(p.universe, 1);
        }
        assert!(sacn_rx.recv_from(&mut [0u8; 1024]).is_err(), "exactly three");
        assert!(!sender.status().sending);
        sender.send(&frame, t0 + Duration::from_secs(2));
        assert!(sacn_rx.recv_from(&mut [0u8; 1024]).is_err(), "stopped sends nothing");
    }

    /// r[verify dmx.artnet.addressing]
    #[test]
    fn art_poll_is_answered_with_a_reply_naming_the_source() {
        let (_sacn_rx, sacn_addr) = local_receiver();
        let (poller, poller_addr) = local_receiver();
        let sender = test_sender(sacn_addr, poller_addr);
        let our_port = sender.artnet_socket.as_ref().unwrap().local_addr().unwrap();
        let mut poll = Vec::new();
        poll.extend_from_slice(b"Art-Net\0");
        poll.extend_from_slice(&artnet::OP_POLL.to_le_bytes());
        poll.extend_from_slice(&[0, 14, 0, 0]);
        poller.send_to(&poll, our_port).unwrap();

        assert_eq!(sender.respond_to_polls(), 1);
        match artnet::parse(&recv(&poller)).unwrap() {
            artnet::Packet::PollReply {
                short_name,
                long_name,
                style,
                net,
                subnet,
                universes,
            } => {
                assert_eq!(short_name, "Ignition");
                assert_eq!(long_name, "Ignition - Ignition test");
                assert_eq!(style, artnet::STYLE_CONTROLLER);
                assert_eq!((net, subnet), (0, 1));
                assert_eq!(universes, vec![2]);
            }
            other => panic!("{other:?}"),
        }
    }

    /// r[verify dmx.output-toggle]
    #[test]
    fn a_socket_that_will_not_bind_is_a_status_error_not_a_panic() {
        let (holder, held) = local_receiver();
        let mut cfg = OutputConfig::default();
        cfg.universes.insert(
            1,
            UniverseOutput {
                sacn: Some(SacnOutput::default()),
                artnet: Some(ArtnetOutput::default()),
                ..Default::default()
            },
        );
        // Art-Net's preferred port is taken; it sends from another.
        // sACN is asked to bind a port that is also taken: hard error.
        let sender = Sender::bind_at(cfg, "x", BindAddrs { sacn: held, artnet: held });
        drop(holder);
        let st = sender.status();
        assert_eq!(st.errors.len(), 1, "{:?}", st.errors);
        assert!(st.errors[0].starts_with("sACN: bind"));
        assert!(st.sending, "Art-Net still runs from its fallback port");
        assert_eq!(st.per_universe[0].protocols, vec![Protocol::Artnet]);
    }

    /// Another universe added, and this one's priority changed: nothing on it
    /// ends, and its count goes on. Taken away, it's let go of.
    #[test]
    fn a_change_of_outputs_ends_no_stream_but_the_one_taken_away() {
        let (sacn_rx, sacn_addr) = local_receiver();
        let (_art_rx, art_addr) = local_receiver();
        let addrs = BindAddrs {
            sacn: loopback(0),
            artnet: loopback(0),
        };
        let mut sender = test_sender(sacn_addr, art_addr);
        let artnet_port = sender.artnet_socket.as_ref().unwrap().local_addr().unwrap();
        let frame = HashMap::from([(1u16, [9u8; 512])]);
        let start = Instant::now();
        sender.send(&frame, start);
        assert_eq!(sacn::parse(&recv(&sacn_rx)).unwrap().sequence, 0);

        let mut more = sender.config().clone();
        more.universes.insert(2, more.universes[&1].clone());
        more.universes.get_mut(&1).unwrap().sacn.as_mut().unwrap().priority = 90;
        sender.reconfigure(more.clone(), addrs);
        sender.send(&frame, start + Duration::from_millis(1));
        let next = sacn::parse(&recv(&sacn_rx)).unwrap();
        assert_eq!((next.sequence, next.priority), (1, 90), "the next of the same stream");
        assert!(!next.is_terminated());
        assert_eq!(sender.artnet_socket.as_ref().unwrap().local_addr().unwrap(), artnet_port);

        more.universes.remove(&1);
        sender.reconfigure(more, addrs);
        assert!(sacn::parse(&recv(&sacn_rx)).unwrap().is_terminated());
    }

    /// Off and on again as fast as it can be pressed: a node that goes dark at
    /// the end of a stream comes back once a second.
    #[test]
    fn output_switched_off_and_on_begins_its_stream_once_a_second() {
        let (sacn_rx, sacn_addr) = local_receiver();
        let (_art_rx, art_addr) = local_receiver();
        let sender = test_sender(sacn_addr, art_addr);
        let frame = HashMap::from([(1u16, [9u8; 512])]);
        let start = Instant::now();
        sender.send(&frame, start);
        for tick in 1..=80u32 {
            if tick % 2 == 0 {
                sender.restart();
            } else {
                sender.stop();
            }
            sender.send(&frame, start + Duration::from_millis(25) * tick);
        }
        sacn_rx.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        let (mut dark, mut began) = (true, 0);
        let mut packet = [0u8; 1024];
        while let Ok((len, _)) = sacn_rx.recv_from(&mut packet) {
            let ended = sacn::parse(&packet[..len]).unwrap().is_terminated();
            began += u32::from(dark && !ended);
            dark = ended;
        }
        // The first, the first press on, and one a second after it.
        assert_eq!(began, 3);
    }

    /// A universe that goes out by USB too: its sACN waiting to begin again
    /// doesn't hold what the USB port is sent. And one with no sACN is sent as
    /// soon as output is on again, its look as it was.
    #[test]
    fn what_goes_out_by_usb_never_waits_for_a_stream() {
        let (_sacn_rx, sacn_addr) = local_receiver();
        let usb = || Some(dmx_out::Usb::new(dmx_out::UsbDevice::Serial("A10K".into())));
        for sacn in [
            Some(SacnOutput {
                multicast: false,
                unicast: vec![sacn_addr],
                ..SacnOutput::default()
            }),
            None,
        ] {
            let output = UniverseOutput {
                usb: usb(),
                sacn,
                ..UniverseOutput::default()
            };
            let config = OutputConfig {
                universes: BTreeMap::from([(1, output)]),
            };
            let sent = Arc::new(Mutex::new(Vec::new()));
            let keeps = sent.clone();
            let addrs = BindAddrs {
                sacn: loopback(0),
                artnet: loopback(0),
            };
            let sender = Sender::bind_at(config, "x", addrs)
                .with_sink(Box::new(move |_: u16, data: &[u8; 512]| keeps.lock().unwrap().push(data[0])));
            let start = Instant::now();
            for (at, level) in [(0, 9), (100, 9), (200, 5)] {
                sender.send(&HashMap::from([(1u16, [level; 512])]), start + Duration::from_millis(at));
                sender.stop();
                sender.restart();
            }
            assert_eq!(*sent.lock().unwrap(), [9, 9, 5]);
        }
    }

    /// Each node has a socket of its own, that never waits: what's queued for
    /// one that isn't there holds up nobody else's frames.
    #[test]
    fn each_node_is_sent_to_on_its_own_socket() {
        let ((here, first), (there, second)) = (local_receiver(), local_receiver());
        let shared = UdpSocket::bind(loopback(0)).unwrap();
        let mut nodes = Nodes::new();
        for node in [first, second, first] {
            send_to_node(&mut nodes, &shared, node, b"levels").unwrap();
        }
        assert_eq!(nodes.len(), 2);
        let mut packet = [0u8; 16];
        let from = [here.recv_from(&mut packet).unwrap().1, there.recv_from(&mut packet).unwrap().1];
        assert_ne!(from[0], from[1]);
        nodes[&first].set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let asked = Instant::now();
        let waits = nodes[&first].recv_from(&mut packet).unwrap_err();
        assert_eq!(waits.kind(), std::io::ErrorKind::WouldBlock);
        assert!(asked.elapsed() < Duration::from_secs(4), "it never waits");
        assert!(nodes[&first].broadcast().unwrap(), "a subnet's broadcast address too");
    }

    /// A cue whose packet reached nobody goes out again at once, not at the
    /// next keep-alive; and what failed isn't an error once it's back.
    #[test]
    fn a_frame_that_reached_nobody_is_sent_again_at_the_next_window() {
        let mut sender = test_sender(loopback(9), loopback(9));
        let output = sender.config.universes.get_mut(&1).unwrap();
        output.artnet = None;
        // An IPv6 address on an IPv4 socket: refused by the system.
        output.sacn.as_mut().unwrap().unicast = vec!["[::1]:9".parse().unwrap()];
        let frame = HashMap::from([(1u16, [0u8; 512])]);
        let start = Instant::now();
        sender.send(&frame, start);
        assert_eq!(sender.status().errors.len(), 1);
        let (sacn_rx, sacn_addr) = local_receiver();
        let there = &mut sender.config.universes.get_mut(&1).unwrap().sacn.as_mut().unwrap().unicast;
        there.push(sacn_addr);
        sender.send(&frame, start + Duration::from_millis(30));
        assert_eq!(sacn::parse(&recv(&sacn_rx)).unwrap().data, vec![0; 512]);
        let mut errors = vec!["sent".to_owned()];
        let mut reported = Reported::from([("key".to_owned(), "sent".to_owned())]);
        recovered(&mut errors, &mut reported, "key");
        assert!(errors.is_empty() && reported.is_empty());
    }

    #[test]
    fn two_machines_are_two_sources() {
        assert_ne!(cid_of("one", "Studio"), cid_of("two", "Studio"));
        assert!(host_name().is_some());
    }
}
