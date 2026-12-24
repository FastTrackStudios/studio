//! The machine's side: a WebSocket listener whose every connection is a
//! peer of a relay. A page's [`Hello`] names its peer and brings a pass;
//! the gateway joins the relay with them ([`Join`], the assembly's: the
//! relay checks the pass) and from then on carries frames both ways, a
//! thread per page. It speaks plain `ws://`: bind it to 127.0.0.1 and put
//! a TLS front with a real certificate before anything beyond this
//! machine.

use std::{
    io,
    net::{SocketAddr, TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use carrier::{Carrier as _, CarrierRef, Event, PeerId, To};
use tungstenite::{Message, WebSocket};

use crate::wire::{Down, Hello, Up};

/// How the gateway joins the relay for a page: its peer and the pass it
/// brought, to that peer's carrier, or why not (in words the page shows).
pub type Join = Arc<dyn Fn(PeerId, &str) -> Result<CarrierRef, String> + Send + Sync>;

/// How long a page has to say hello.
const HELLO_WAIT: Duration = Duration::from_secs(5);
/// How long a connection's thread waits for the page before it hands on
/// what the relay sent: the most a control message waits on this side.
const POLL: Duration = Duration::from_millis(2);

/// A gateway listening (see the module's docs). Dropping it stops
/// listening; pages already in keep their connections until they go.
pub struct Gateway {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
}

impl Gateway {
    /// Listening on `bind`, each page joined with `join`.
    ///
    /// # Errors
    ///
    /// The address couldn't be bound.
    pub fn start(bind: SocketAddr, join: Join) -> io::Result<Gateway> {
        let listener = TcpListener::bind(bind)?;
        let addr = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        thread::Builder::new().name("web-gateway".into()).spawn(move || {
            for stream in listener.incoming() {
                if stopping.load(Ordering::Relaxed) {
                    break;
                }
                let Ok(stream) = stream else { continue };
                let join = join.clone();
                // A connection that can't get a thread is dropped: the page sees it close.
                let _ = thread::Builder::new()
                    .name("web-gateway-page".into())
                    .spawn(move || page(stream, &join));
            }
        })?;
        Ok(Gateway { addr, stop })
    }

    /// Where it listens (the port, when bound to 0).
    #[must_use]
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }
}

impl Drop for Gateway {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // The accept loop wakes on a connection and sees the flag; one that fails is a listener already gone.
        let _ = TcpStream::connect_timeout(&self.addr, Duration::from_millis(200));
    }
}

fn binary(frame: Vec<u8>) -> Message {
    Message::Binary(frame.into())
}

/// One page, from its hello until it goes.
fn page(stream: TcpStream, join: &Join) {
    let _ = stream.set_nodelay(true); // Only latency: frames go either way.
    if stream.set_read_timeout(Some(HELLO_WAIT)).is_err() {
        return;
    }
    let Ok(mut socket) = tungstenite::accept(stream) else { return };
    let hello = match socket.read() {
        Ok(Message::Text(text)) => serde_json::from_str::<Hello>(text.as_str()).ok(),
        _ => None,
    };
    let Some(hello) = hello else {
        refuse(&mut socket, "the page didn't say who it is");
        return;
    };
    let carrier = match join(PeerId(hello.peer), &hello.pass) {
        Ok(carrier) => carrier,
        Err(why) => {
            refuse(&mut socket, &why);
            return;
        }
    };
    let welcome = Down::Welcome {
        me: carrier.me(),
        max: carrier.max_message(),
    };
    if socket.send(binary(welcome.encode())).is_err() || socket.get_ref().set_read_timeout(Some(POLL)).is_err() {
        return;
    }
    carry(&mut socket, &carrier);
}

fn refuse(socket: &mut WebSocket<TcpStream>, why: &str) {
    // The page is told why, then the connection closes; a page already gone hears nothing either way.
    let _ = socket.send(binary(Down::Refused(why.to_owned()).encode()));
    let _ = socket.close(None);
    let _ = socket.flush();
}

/// The relay's events to the page; the page's frames to the relay; until either goes.
fn carry(socket: &mut WebSocket<TcpStream>, carrier: &CarrierRef) {
    loop {
        match socket.read() {
            Ok(Message::Binary(frame)) => match Up::decode(&frame) {
                // A send the relay refuses (a peer just gone) is the page's to notice from the Left that follows.
                Some(Up::ToPeer { peer, bytes }) => drop(carrier.send(To::Peer(peer), bytes)),
                Some(Up::ToEveryone(bytes)) => drop(carrier.send(To::Everyone, bytes)),
                Some(Up::Ping(token)) => {
                    // After everything the relay has handed over so far.
                    if !hand_on(socket, carrier) || socket.send(binary(Down::Pong(token).encode())).is_err() {
                        return;
                    }
                }
                None => {}
            },
            Ok(Message::Close(_)) => return,
            Ok(_) => {}
            Err(tungstenite::Error::Io(why)) if matches!(why.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {}
            Err(_) => return,
        }
        if !hand_on(socket, carrier) {
            return;
        }
    }
}

/// What the relay sent, to the page; false when the page is gone.
fn hand_on(socket: &mut WebSocket<TcpStream>, carrier: &CarrierRef) -> bool {
    let events = carrier.receive();
    if events.is_empty() {
        return true;
    }
    for event in events {
        let frame = match event {
            Event::Joined { peer } => Down::Joined(peer),
            Event::Left { peer } => Down::Left(peer),
            Event::Received { from, bytes } => Down::Received { from, bytes },
        };
        if socket.write(binary(frame.encode())).is_err() {
            return false;
        }
    }
    socket.flush().is_ok()
}
