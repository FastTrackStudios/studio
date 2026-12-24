//! A page's side, natively: a [`WebCarrier`] whose socket a thread owns.
//! For the tests and for a tool that talks to a gateway as a page does.

use std::{
    io,
    net::{SocketAddr, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use carrier::PeerId;
use tungstenite::{Message, WebSocket};

use crate::WebCarrier;
use crate::wire::{Down, Hello};

const POLL: Duration = Duration::from_millis(2);
const ANSWER: Duration = Duration::from_secs(5);

/// The thread carrying a [`connect`]ed carrier's frames. Dropping it closes the connection.
pub struct NativeLink {
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Drop for NativeLink {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            // A thread that panicked has nothing left to close.
            let _ = thread.join();
        }
    }
}

/// Into the relay behind the gateway at `addr`, as `me`, with `pass`.
///
/// # Errors
///
/// Nothing answered, or the gateway turned the page away (its words).
pub fn connect(addr: SocketAddr, me: PeerId, pass: &str) -> Result<(WebCarrier, NativeLink), String> {
    let stream = TcpStream::connect_timeout(&addr, ANSWER).map_err(|why| format!("{addr}: {why}"))?;
    stream.set_nodelay(true).map_err(|why| why.to_string())?;
    stream.set_read_timeout(Some(ANSWER)).map_err(|why| why.to_string())?;
    let (mut socket, _) = tungstenite::client(format!("ws://{addr}/"), stream).map_err(|why| format!("{addr}: {why}"))?;
    let hello = serde_json::to_string(&Hello {
        peer: me.0,
        pass: pass.to_owned(),
    })
    .map_err(|why| why.to_string())?;
    socket.send(Message::Text(hello.into())).map_err(|why| why.to_string())?;
    let carrier = match socket.read().map_err(|why| why.to_string())? {
        Message::Binary(frame) => match Down::decode(&frame) {
            Some(Down::Welcome { me, max }) => WebCarrier::welcomed(me, max),
            Some(Down::Refused(why)) => return Err(why),
            _ => return Err("the gateway said something else first".into()),
        },
        _ => return Err("the gateway said something else first".into()),
    };
    socket.get_ref().set_read_timeout(Some(POLL)).map_err(|why| why.to_string())?;
    let stop = Arc::new(AtomicBool::new(false));
    let thread = {
        let (carrier, stop) = (carrier.clone(), stop.clone());
        thread::Builder::new()
            .name("web-carrier".into())
            .spawn(move || run(&mut socket, &carrier, &stop))
            .map_err(|why| why.to_string())?
    };
    Ok((
        carrier,
        NativeLink {
            stop,
            thread: Some(thread),
        },
    ))
}

fn run(socket: &mut WebSocket<TcpStream>, carrier: &WebCarrier, stop: &AtomicBool) {
    let started = Instant::now();
    let now = || started.elapsed().as_secs_f64() * 1e3;
    while !stop.load(Ordering::Relaxed) {
        for frame in carrier.take_outgoing() {
            if socket.write(Message::Binary(frame.into())).is_err() {
                carrier.closed("the gateway went");
                return;
            }
        }
        if socket.flush().is_err() {
            carrier.closed("the gateway went");
            return;
        }
        match socket.read() {
            Ok(Message::Binary(frame)) => carrier.heard(&frame, now()),
            Ok(Message::Close(_)) => {
                carrier.closed("the gateway closed");
                return;
            }
            Ok(_) => {}
            Err(tungstenite::Error::Io(why)) if matches!(why.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {}
            Err(why) => {
                carrier.closed(&why.to_string());
                return;
            }
        }
    }
    // Leaving: the gateway drops this page's peer, then the connection;
    // waiting for that means the relay has heard the peer go once this returns.
    let _ = socket.close(None);
    let until = Instant::now() + ANSWER;
    while Instant::now() < until {
        match socket.read() {
            Err(tungstenite::Error::Io(why)) if matches!(why.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {}
            Err(_) => return,
            Ok(_) => {}
        }
    }
}

/// Wait until `carrier` has heard `pongs` pongs, for at most `bound`.
#[must_use]
pub fn wait_for_pongs(carrier: &WebCarrier, pongs: u64, bound: Duration) -> bool {
    let until = Instant::now() + bound;
    while carrier.pongs() < pongs {
        if Instant::now() > until {
            return false;
        }
        thread::yield_now();
    }
    true
}
