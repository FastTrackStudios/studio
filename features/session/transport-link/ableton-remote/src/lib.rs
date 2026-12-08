//! Studio and Ableton Live's Studio Link on the network: the I/O behind
//! `transport_link`'s [`ConnectAbleton`](transport_link::LinkAction::ConnectAbleton)
//! and [`FindAbleton`](transport_link::LinkAction::FindAbleton), on the wire
//! `midi_sync::osc` speaks.
//!
//! - [`live_address`]: Live's address from a host (an address or a name).
//! - [`connect`]: Studio's own address on the way to Live, said in a hello
//!   (`/studio/hello <studio> <listen>`, again every [`HELLO_EVERY`]) until
//!   the engine hears Live's transport, or why not: nothing listens there,
//!   or Live answered and its transport doesn't get back.
//! - [`find`]: a ping broadcast, and the Lives that answer.
//!
//! The engine's part (following the port, the lock) is the caller's: it
//! says when it hears Live through `heard`.

use std::{
    io::ErrorKind,
    net::{IpAddr, Ipv4Addr, SocketAddr, ToSocketAddrs, UdpSocket},
    time::{Duration, Instant},
};

use midi_sync::osc;
use transport_link::{Connected, FoundLive, LinkError, Remote};

/// How often a connect says hello again, until Live is heard.
pub const HELLO_EVERY: Duration = Duration::from_millis(250);
/// How often a connect looks for Live's answer and asks `heard`.
const LOOK_EVERY: Duration = Duration::from_millis(5);

/// Live's address: `host` (an address or a name) and its command `port`;
/// IPv4 first, as Studio Link listens on IPv4.
pub fn live_address(host: &str, port: u16) -> Result<SocketAddr, LinkError> {
    let host = host.trim();
    let no_address = |why: String| LinkError::NoAddress {
        host: host.to_string(),
        why,
    };
    let found: Vec<SocketAddr> = (host, port).to_socket_addrs().map_err(|why| no_address(why.to_string()))?.collect();
    found
        .iter()
        .find(|address| address.is_ipv4())
        .or(found.first())
        .copied()
        .ok_or_else(|| no_address("the name has no address".into()))
}

/// What came back from Live while saying hello.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Heard {
    /// Live's computer said nothing takes UDP on its port.
    refused: bool,
    /// Studio Link answered the hello.
    answered: bool,
}

/// Tell Live at `live` (named `host`) to send its transport to this
/// machine's UDP `listen`, until `heard` says the engine hears it, within
/// `within`. Studio's address in the hello is this machine's own on the
/// way to Live (its interface to that network).
pub fn connect(
    host: &str,
    live: SocketAddr,
    listen: u16,
    within: Duration,
    mut heard: impl FnMut() -> bool,
) -> Result<Connected, LinkError> {
    let started = Instant::now();
    let unreachable = |why: std::io::Error| LinkError::NoAddress {
        host: host.to_string(),
        why: why.to_string(),
    };
    let any = if live.is_ipv4() {
        IpAddr::V4(Ipv4Addr::UNSPECIFIED)
    } else {
        IpAddr::V6(std::net::Ipv6Addr::UNSPECIFIED)
    };
    let socket = UdpSocket::bind((any, 0)).map_err(unreachable)?;
    // A connected socket: the system picks the interface, and says when
    // the other end has nothing on the port.
    socket.connect(live).map_err(unreachable)?;
    socket.set_nonblocking(true).map_err(unreachable)?;
    let studio = socket.local_addr().map_err(unreachable)?.ip();
    let hello = osc::encode_hello(&studio.to_string(), listen);
    let mut said = Heard::default();
    let mut next_hello = started;
    let mut answer = [0u8; 512];
    loop {
        if heard() {
            return Ok(Connected {
                live: Remote {
                    host: host.to_string(),
                    port: live.port(),
                },
                studio: Remote {
                    host: studio.to_string(),
                    port: listen,
                },
                heard_after_ms: started.elapsed().as_secs_f64() * 1_000.0,
            });
        }
        let now = Instant::now();
        if now.duration_since(started) >= within {
            return Err(LinkError::NotHeard {
                host: host.to_string(),
                port: live.port(),
                listen,
                seconds: within.as_secs_f64(),
                hint: hint(said, live, listen),
            });
        }
        if now >= next_hello {
            if let Err(why) = socket.send(&hello) {
                said.refused |= why.kind() == ErrorKind::ConnectionRefused;
            }
            next_hello += HELLO_EVERY;
        }
        loop {
            match socket.recv(&mut answer) {
                Ok(size) => said.answered |= osc::parse_pong(&answer[..size]).is_some(),
                Err(why) => {
                    said.refused |= why.kind() == ErrorKind::ConnectionRefused;
                    if why.kind() != ErrorKind::ConnectionRefused {
                        break;
                    }
                }
            }
        }
        std::thread::sleep(LOOK_EVERY);
    }
}

/// What a connect not heard adds to its refusal: what came back.
fn hint(said: Heard, live: SocketAddr, listen: u16) -> String {
    let ip = live.ip();
    match said {
        Heard { answered: true, .. } => {
            format!(
                " (Studio Link at {ip} answered the hello, but its transport doesn't reach UDP {listen} here: this computer's firewall?)"
            )
        }
        Heard { refused: true, .. } => format!(
            " ({ip} says nothing takes UDP {}: Live closed, or Studio Link not picked)",
            live.port()
        ),
        Heard { .. } => format!(" (nothing came back from {ip})"),
    }
}

/// Where a ping goes on `port`: everyone on this network
/// (255.255.255.255), and this machine's own /24 broadcast (some systems
/// send the first out of one interface only).
pub fn broadcasts(port: u16) -> Vec<SocketAddr> {
    let mut to = vec![SocketAddr::from((Ipv4Addr::BROADCAST, port))];
    // The interface the default route leaves by (a connected UDP socket
    // sends nothing).
    let own = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
        .and_then(|socket| socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).and_then(|()| socket.local_addr()));
    if let Ok(SocketAddr::V4(own)) = own
        && !own.ip().is_unspecified()
        && !own.ip().is_loopback()
    {
        let [a, b, c, _] = own.ip().octets();
        to.push(SocketAddr::from((Ipv4Addr::new(a, b, c, 255), port)));
    }
    to
}

/// The Lives with Studio Link that answer a ping to `to` within `within`,
/// each once, in the order they answered.
pub fn find(to: &[SocketAddr], within: Duration) -> Result<Vec<FoundLive>, LinkError> {
    let unreachable = |why: std::io::Error| LinkError::NoAddress {
        host: "this network".into(),
        why: why.to_string(),
    };
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).map_err(unreachable)?;
    socket.set_broadcast(true).map_err(unreachable)?;
    let ping = osc::encode_ping();
    for address in to {
        // One address not reachable (no route for a broadcast) leaves the others.
        let _ = socket.send_to(&ping, address);
    }
    let started = Instant::now();
    let mut found: Vec<FoundLive> = Vec::new();
    let mut answer = [0u8; 512];
    while let Some(left) = within.checked_sub(started.elapsed()).filter(|left| !left.is_zero()) {
        socket.set_read_timeout(Some(left)).map_err(unreachable)?;
        let Ok((size, from)) = socket.recv_from(&mut answer) else {
            continue;
        };
        let Some(pong) = osc::parse_pong(&answer[..size]) else { continue };
        let live = Remote {
            host: from.ip().to_string(),
            port: from.port(),
        };
        if found.iter().all(|seen| seen.live != live) {
            found.push(FoundLive {
                live,
                name: pong.name,
                version: pong.version,
                sends_to: pong.sends_to.map(|(host, port)| Remote { host, port }),
            });
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests;
