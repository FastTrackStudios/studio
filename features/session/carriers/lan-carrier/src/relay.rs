//! The relay a show's host runs: TCP on the local network. A connection
//! from beyond it ([`Reach::Lan`]) is closed unanswered; each other is let
//! in only through the door ([`crate::wire`]): the peer proves it holds the
//! pass, or is told why not and closed. After that it's the loopback
//! relay's job: each message to whom it's for, everyone told who came and
//! went. Every connection hears a ping each second and is dropped after
//! [`crate::SILENCE`] without a frame, so a phone that walked away is gone
//! from the table in seconds, not at TCP's leisure. Dropping the relay
//! closes every connection.

use std::{
    io::BufReader,
    net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::Duration,
};

use carrier::{PeerId, Refusal};

use crate::pass::Pass;
use crate::wire::{
    ACCEPT, CHALLENGE, DATA, DOOR, Door, EVERYONE, HELLO, JOINED, LEFT, MAX_MESSAGE, PING, PROVE, REFUSE, Seal, Way, nonce, proves,
    read_frame, refusal_code, write_frame,
};
use crate::{PING_EVERY, SILENCE, Traffic, WRITE_WAIT, guard};

/// One peer let in: its id, which connection it is, how to write to it.
struct Joined {
    peer: PeerId,
    serial: u64,
    stream: TcpStream,
    seal: Seal,
}

type Table = Arc<Mutex<Vec<Joined>>>;

/// Who may knock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Reach {
    /// This machine and the local network only: private, link-local and
    /// carrier-grade (a tailnet's) addresses. A gig's default.
    #[default]
    Lan,
    /// Anyone who can reach the port (the pass still decides).
    Any,
}

impl Reach {
    /// Whether a connection from `ip` is answered.
    #[must_use]
    pub fn answers(self, ip: IpAddr) -> bool {
        match self {
            Reach::Any => true,
            Reach::Lan => nearby(ip),
        }
    }
}

/// This machine, or the local network.
#[must_use]
pub fn nearby(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            v4.is_loopback() || v4.is_private() || v4.is_link_local() || (a == 100 && (64..128).contains(&b))
        }
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => nearby(IpAddr::V4(v4)),
            None => {
                let first = v6.segments()[0];
                v6.is_loopback() || (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80
            }
        },
    }
}

/// A show's relay. Dropping it closes every connection.
pub struct Relay {
    listener: Option<thread::JoinHandle<()>>,
    addr: SocketAddr,
    table: Table,
    stopping: Arc<AtomicBool>,
}

/// How long a knock has to get through the door.
const DOOR_WAIT: Duration = Duration::from_secs(5);

impl Relay {
    /// Listen at `bind` for those who bring `pass`, from the local network.
    ///
    /// # Errors
    /// The port can't be had.
    pub fn start(bind: SocketAddr, pass: Pass) -> std::io::Result<Relay> {
        Relay::start_with(bind, pass, Reach::Lan, Traffic::default())
    }

    /// The same, answering whom `reach` says and counting in `traffic`.
    ///
    /// # Errors
    /// As [`Relay::start`].
    pub fn start_with(bind: SocketAddr, pass: Pass, reach: Reach, traffic: Traffic) -> std::io::Result<Relay> {
        let listener = TcpListener::bind(bind)?;
        let addr = listener.local_addr()?;
        let table: Table = Arc::default();
        let stopping = Arc::new(AtomicBool::new(false));
        let key = pass.key();
        let serials = Arc::new(AtomicU64::new(0));
        let (serving, stopped) = (table.clone(), stopping.clone());
        let serving_thread = thread::Builder::new().name("lan relay".into()).spawn(move || {
            for stream in listener.incoming() {
                if stopped.load(Ordering::Acquire) {
                    break;
                }
                let Ok(stream) = stream else { continue };
                if !stream.peer_addr().is_ok_and(|from| reach.answers(from.ip())) {
                    continue;
                }
                let (table, traffic) = (serving.clone(), traffic.clone());
                let serial = serials.fetch_add(1, Ordering::Relaxed);
                let _ = thread::Builder::new()
                    .name("lan peer".into())
                    .spawn(move || serve(stream, serial, key, &table, &traffic));
            }
        })?;
        let (pinging, stopped) = (table.clone(), stopping.clone());
        thread::Builder::new().name("lan relay pings".into()).spawn(move || {
            while !stopped.load(Ordering::Acquire) {
                thread::sleep(PING_EVERY);
                for joined in guard(&pinging).iter_mut() {
                    if write_frame(&mut joined.stream, Some(&mut joined.seal), PING, 0, 0, &[]).is_err() {
                        let _ = joined.stream.shutdown(Shutdown::Both);
                    }
                }
            }
        })?;
        Ok(Relay {
            addr,
            table,
            stopping,
            listener: Some(serving_thread),
        })
    }

    /// Where it listens.
    #[must_use]
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// The peers let in now.
    #[must_use]
    pub fn peers(&self) -> Vec<PeerId> {
        guard(&self.table).iter().map(|joined| joined.peer).collect()
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        // The listener waits in accept: one knock wakes it to stop.
        let knock = if self.addr.ip().is_unspecified() {
            SocketAddr::new(IpAddr::from([127, 0, 0, 1]), self.addr.port())
        } else {
            self.addr
        };
        if let Ok(wake) = TcpStream::connect_timeout(&knock, Duration::from_millis(200)) {
            drop(wake);
            // A successful stop releases the port before the next pass binds it.
            if let Some(listener) = self.listener.take() {
                drop(listener.join());
            }
        }
        for joined in guard(&self.table).iter() {
            let _ = joined.stream.shutdown(Shutdown::Both);
        }
    }
}

/// Through the door: the peer's id and the session's key, or nothing
/// (refused, or it went).
fn door(stream: &mut TcpStream, reader: &mut impl std::io::Read, key: [u8; 32]) -> Option<(PeerId, [u8; 32])> {
    let hello = read_frame(reader, None, DOOR).ok()?;
    let nc: [u8; 32] = hello.payload.as_slice().try_into().ok().filter(|_| hello.kind == HELLO)?;
    let ns = nonce().ok()?;
    let door = Door::new(key, nc, ns);
    let mut challenge = ns.to_vec();
    challenge.extend_from_slice(door.relay_proof().as_bytes());
    write_frame(stream, None, CHALLENGE, 0, 0, &challenge).ok()?;
    let proof = read_frame(reader, None, DOOR).ok().filter(|frame| frame.kind == PROVE)?;
    let refused = if proof.payload.is_empty() {
        Some(Refusal::NoToken)
    } else {
        (!proves(&proof.payload, &door.peer_proof(hello.a))).then_some(Refusal::WrongToken)
    };
    if let Some(reason) = refused {
        let _ = write_frame(stream, None, REFUSE, refusal_code(reason), 0, &[]);
        return None;
    }
    Some((PeerId(hello.a), door.session()))
}

/// One peer's connection, for as long as it lasts.
fn serve(stream: TcpStream, serial: u64, key: [u8; 32], table: &Table, traffic: &Traffic) {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_write_timeout(Some(WRITE_WAIT));
    let _ = stream.set_read_timeout(Some(DOOR_WAIT));
    let Ok(mut reader) = stream.try_clone().map(BufReader::new) else {
        return;
    };
    let mut newcomer = stream;
    let Some((me, session)) = door(&mut newcomer, &mut reader, key) else {
        let _ = newcomer.shutdown(Shutdown::Both);
        return;
    };
    let (mut to_peer, mut from_peer) = (Seal::new(session, Way::ToPeer), Seal::new(session, Way::ToRelay));
    {
        let mut table = guard(table);
        // The same peer again (its last connection not yet timed out): the
        // new one takes its place.
        for stale in table.iter().filter(|joined| joined.peer == me) {
            let _ = stale.stream.shutdown(Shutdown::Both);
        }
        table.retain(|joined| joined.peer != me);
        // The introductions below are counted before the newcomer hears
        // ACCEPT, so a joiner never settles ahead of them.
        for _ in 0..table.len() * 2 {
            traffic.wrote();
        }
        if write_frame(&mut newcomer, None, ACCEPT, 0, 0, &[]).is_err() {
            for _ in 0..table.len() * 2 {
                traffic.read();
            }
            return;
        }
        for joined in table.iter_mut() {
            // Each hears of the other; a write that fails is a peer leaving.
            let _ = write_frame(&mut joined.stream, Some(&mut joined.seal), JOINED, me.0, 0, &[]);
            let _ = write_frame(&mut newcomer, Some(&mut to_peer), JOINED, joined.peer.0, 0, &[]);
        }
        let Ok(stream) = newcomer.try_clone() else { return };
        table.push(Joined {
            peer: me,
            serial,
            stream,
            seal: to_peer,
        });
    }
    let _ = newcomer.set_read_timeout(Some(SILENCE));
    while let Ok(frame) = read_frame(&mut reader, Some(&mut from_peer), MAX_MESSAGE) {
        if frame.kind == DATA {
            let mut table = guard(table);
            for joined in table.iter_mut() {
                let wanted = if frame.b == EVERYONE {
                    joined.peer != me
                } else {
                    joined.peer.0 == frame.b
                };
                if wanted {
                    traffic.wrote();
                    if write_frame(&mut joined.stream, Some(&mut joined.seal), DATA, me.0, frame.b, &frame.payload).is_err() {
                        let _ = joined.stream.shutdown(Shutdown::Both);
                    }
                }
            }
            traffic.read();
        }
    }
    let _ = newcomer.shutdown(Shutdown::Both);
    // Gone: everyone left hears it, unless a newer connection of the same
    // peer has taken its place. The close counts as read only after those
    // words are counted as written, so nothing settles in between.
    let mut table = guard(table);
    if table.iter().any(|joined| joined.serial == serial) {
        table.retain(|joined| joined.serial != serial);
        for joined in table.iter_mut() {
            traffic.wrote();
            let _ = write_frame(&mut joined.stream, Some(&mut joined.seal), LEFT, me.0, 0, &[]);
        }
    }
    traffic.read();
}
