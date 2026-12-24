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
//! - [`find`]: a ping broadcast on every local network and command port,
//!   and the Lives that answer.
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
#[derive(Debug, Default, Clone, PartialEq)]
struct Heard {
    /// Live's computer said nothing takes UDP on any port tried.
    refused: bool,
    /// The port Studio Link answered the hello on.
    answered: Option<u16>,
    /// Why it said it sends no transport ("Studio Follow is on Main").
    quiet: Option<String>,
}

/// One port's hello: a socket connected to Live there (the system picks
/// the interface, and says when the other end has nothing on the port).
struct Hello {
    socket: UdpSocket,
    refused: bool,
}

/// Tell Live at `lives` (its address on each command port Studio Link may
/// hold, named `host`) to send its transport to this machine's UDP
/// `listen`, until `heard` says the engine hears it, within `within`. The
/// hello goes to every port each round; the port Studio Link answers on
/// is the one in [`Connected::live`]. Studio's address in the hello is
/// this machine's own on the way to Live (its interface to that network).
pub fn connect(
    host: &str,
    lives: &[SocketAddr],
    listen: u16,
    within: Duration,
    mut heard: impl FnMut() -> bool,
) -> Result<Connected, LinkError> {
    let started = Instant::now();
    let unreachable = |why: std::io::Error| LinkError::NoAddress {
        host: host.to_string(),
        why: why.to_string(),
    };
    let first = *lives.first().ok_or_else(|| LinkError::NoAddress {
        host: host.to_string(),
        why: "no port to try".into(),
    })?;
    let mut hellos = Vec::with_capacity(lives.len());
    for live in lives {
        let any = if live.is_ipv4() {
            IpAddr::V4(Ipv4Addr::UNSPECIFIED)
        } else {
            IpAddr::V6(std::net::Ipv6Addr::UNSPECIFIED)
        };
        let socket = UdpSocket::bind((any, 0)).map_err(unreachable)?;
        socket.connect(live).map_err(unreachable)?;
        socket.set_nonblocking(true).map_err(unreachable)?;
        hellos.push(Hello { socket, refused: false });
    }
    let studio = hellos[0].socket.local_addr().map_err(unreachable)?.ip();
    let hello = osc::encode_hello(&studio.to_string(), listen);
    let mut said = Heard::default();
    let mut next_hello = started;
    let mut transport = false;
    loop {
        listen_all(&mut hellos, &mut said);
        transport = transport || heard();
        // Heard: done once the port is known too (its pong comes with the
        // transport); a Studio Link that never answers keeps the first.
        let now = Instant::now();
        let out_of_time = now.duration_since(started) >= within;
        if transport && (said.answered.is_some() || out_of_time) {
            return Ok(Connected {
                live: Remote {
                    host: host.to_string(),
                    port: said.answered.unwrap_or(first.port()),
                },
                studio: Remote {
                    host: studio.to_string(),
                    port: listen,
                },
                heard_after_ms: started.elapsed().as_secs_f64() * 1_000.0,
            });
        }
        if out_of_time {
            return Err(LinkError::NotHeard {
                host: host.to_string(),
                port: said.answered.unwrap_or(first.port()),
                listen,
                seconds: within.as_secs_f64(),
                hint: hint(&said, first.ip(), lives, listen),
            });
        }
        if now >= next_hello {
            for one in &mut hellos {
                if let Err(why) = one.socket.send(&hello) {
                    one.refused |= why.kind() == ErrorKind::ConnectionRefused;
                }
            }
            next_hello += HELLO_EVERY;
        }
        said.refused = hellos.iter().all(|one| one.refused);
        std::thread::sleep(LOOK_EVERY);
    }
}

/// Read every port's answers so far: a pong says which port Studio Link is on.
fn listen_all(hellos: &mut [Hello], said: &mut Heard) {
    let mut answer = [0u8; 512];
    for one in hellos.iter_mut() {
        loop {
            match one.socket.recv(&mut answer) {
                Ok(size) => {
                    if let Some(pong) = osc::parse_pong(&answer[..size]) {
                        if said.answered.is_none() {
                            said.answered = pong.commands.or_else(|| one.socket.peer_addr().ok().map(|peer| peer.port()));
                        }
                        said.quiet = said.quiet.take().or(pong.quiet);
                    }
                }
                Err(why) if why.kind() == ErrorKind::ConnectionRefused => one.refused = true,
                Err(_) => break,
            }
        }
    }
}

/// What a connect not heard adds to its refusal: what came back.
fn hint(said: &Heard, ip: IpAddr, lives: &[SocketAddr], listen: u16) -> String {
    let ports = lives.iter().map(|live| live.port().to_string()).collect::<Vec<_>>().join(", ");
    match said {
        Heard {
            answered: Some(port),
            quiet: Some(why),
            ..
        } => format!(
            " (Studio Link at {ip}:{port} answered the hello but sends no transport: {why}. The device sends wherever it was set up to; take it off Main and Studio Link sends here within a second)"
        ),
        Heard { answered: Some(port), .. } => {
            format!(
                " (Studio Link at {ip}:{port} answered the hello, but its transport doesn't reach UDP {listen} here: this computer's firewall?)"
            )
        }
        Heard { refused: true, .. } => format!(" ({ip} says nothing takes UDP {ports}: Live closed, or Studio Link not picked)"),
        Heard { .. } => format!(" (nothing came back from {ip} on UDP {ports})"),
    }
}

/// Where a ping goes on each of `ports`: everyone on this network
/// (255.255.255.255), and the broadcast of every local IPv4 network this
/// machine is on (its own broadcast and its /24's), not only the default
/// route's: a Live on the wired network is reached while the default
/// route is Wi-Fi.
pub fn broadcasts(ports: &[u16]) -> Vec<SocketAddr> {
    let mut networks = vec![Ipv4Addr::BROADCAST];
    for (ip, mask) in interfaces() {
        if ip.is_loopback() || ip.is_unspecified() || ip.is_link_local() {
            continue;
        }
        let [a, b, c, _] = ip.octets();
        let own = Ipv4Addr::from(u32::from(ip) | !u32::from(mask));
        for broadcast in [own, Ipv4Addr::new(a, b, c, 255)] {
            if !networks.contains(&broadcast) {
                networks.push(broadcast);
            }
        }
    }
    ports
        .iter()
        .flat_map(|port| networks.iter().map(move |ip| SocketAddr::from((*ip, *port))))
        .collect()
}

/// This machine's IPv4 addresses and their netmasks, every interface up.
#[cfg(unix)]
#[allow(unsafe_code)]
fn interfaces() -> Vec<(Ipv4Addr, Ipv4Addr)> {
    let mut found = Vec::new();
    let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: getifaddrs fills `list` with a linked list we free below, once.
    if unsafe { libc::getifaddrs(&raw mut list) } != 0 {
        return default_route().into_iter().collect();
    }
    let mut at = list;
    while !at.is_null() {
        // SAFETY: `at` is a node of the list getifaddrs gave, not yet freed.
        let node = unsafe { &*at };
        at = node.ifa_next;
        if node.ifa_addr.is_null() || node.ifa_netmask.is_null() || node.ifa_flags & libc::IFF_UP as libc::c_uint == 0 {
            continue;
        }
        // SAFETY: a non-null ifa_addr points at a sockaddr; read as sockaddr_in only when it is AF_INET.
        if i32::from(unsafe { (*node.ifa_addr).sa_family }) != libc::AF_INET {
            continue;
        }
        // SAFETY: both are AF_INET sockaddrs (a netmask has its address's family).
        let (ip, mask) = unsafe {
            (
                &*node.ifa_addr.cast::<libc::sockaddr_in>(),
                &*node.ifa_netmask.cast::<libc::sockaddr_in>(),
            )
        };
        found.push((
            Ipv4Addr::from(u32::from_be(ip.sin_addr.s_addr)),
            Ipv4Addr::from(u32::from_be(mask.sin_addr.s_addr)),
        ));
    }
    // SAFETY: the list getifaddrs gave, freed once.
    unsafe { libc::freeifaddrs(list) };
    found
}

/// Elsewhere: the interface the default route leaves by, as a /24.
#[cfg(not(unix))]
fn interfaces() -> Vec<(Ipv4Addr, Ipv4Addr)> {
    default_route().into_iter().collect()
}

/// The interface the default route leaves by (a connected UDP socket
/// sends nothing), as a /24.
fn default_route() -> Option<(Ipv4Addr, Ipv4Addr)> {
    let own = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))
        .and_then(|socket| socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).and_then(|()| socket.local_addr()));
    match own {
        Ok(SocketAddr::V4(own)) => Some((*own.ip(), Ipv4Addr::new(255, 255, 255, 0))),
        _ => None,
    }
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
        // The port it said it holds (a Studio Link before that answered
        // from wherever it sends).
        let live = Remote {
            host: from.ip().to_string(),
            port: pong.commands.unwrap_or(from.port()),
        };
        if found.iter().all(|seen| seen.live != live) {
            found.push(FoundLive {
                live,
                name: pong.name,
                version: pong.version,
                sends_to: pong.sends_to.map(|(host, port)| Remote { host, port }),
                quiet: pong.quiet,
            });
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests;
