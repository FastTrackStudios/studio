//! Against a Live played on this machine (`FakeLive`): Studio Link's side
//! of the wire, as `studio_link.py` does it.

use std::{
    net::{Ipv4Addr, SocketAddr, UdpSocket},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use midi_sync::osc;
use transport_link::{LinkError, Remote};

use super::*;

/// Studio Link on localhost: answers hellos and pings, and once told where,
/// sends its transport there every 10 ms (unless `blocked`: a firewall on
/// the way back).
struct FakeLive {
    address: SocketAddr,
    told: Arc<Mutex<Option<(String, u16)>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl FakeLive {
    fn start(blocked: bool) -> FakeLive {
        FakeLive::run(blocked, None)
    }

    /// With the Studio Follow device on Main: it answers, says why it's
    /// quiet, and sends nothing.
    fn quiet() -> FakeLive {
        FakeLive::run(true, Some("Studio Follow is on Main"))
    }

    fn run(blocked: bool, quiet: Option<&'static str>) -> FakeLive {
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
        socket.set_read_timeout(Some(Duration::from_millis(10))).expect("a timeout");
        let address = socket.local_addr().expect("bound");
        let told = Arc::new(Mutex::new(None));
        let stop = Arc::new(AtomicBool::new(false));
        let (told_there, stopping) = (told.clone(), stop.clone());
        let thread = std::thread::spawn(move || {
            let mut packet = [0u8; 512];
            let mut beats = 0.0;
            while !stopping.load(Ordering::Acquire) {
                if let Ok((size, from)) = socket.recv_from(&mut packet) {
                    let hello = osc::parse_hello(&packet[..size]);
                    if let Some(to) = &hello {
                        *told_there.lock().unwrap_or_else(PoisonError::into_inner) = Some(to.clone());
                    }
                    if hello.is_some() || osc::is_ping(&packet[..size]) {
                        let sends_to = told_there.lock().unwrap_or_else(PoisonError::into_inner).clone();
                        let pong = osc::Pong {
                            name: "voyager".into(),
                            version: "Live 12.1.5".into(),
                            sends_to,
                            commands: None,
                            quiet: quiet.map(str::to_owned),
                        };
                        let _ = socket.send_to(&osc::encode_pong(&pong), from);
                    }
                }
                let to = told_there.lock().unwrap_or_else(PoisonError::into_inner).clone();
                if let (Some((host, port)), false) = (to, blocked) {
                    beats += 0.02;
                    let transport = osc::Transport {
                        stamp_ms: beats * 500.0,
                        beats,
                        playing: true,
                        bpm: 120.0,
                        signature: (4, 4),
                    };
                    let _ = socket.send_to(&osc::encode(&transport), (host.as_str(), port));
                }
            }
        });
        FakeLive {
            address,
            told,
            stop,
            thread: Some(thread),
        }
    }

    fn told(&self) -> Option<(String, u16)> {
        self.told.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl Drop for FakeLive {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Studio's follow port, as the engine listens: `heard` once a transport
/// message arrives there.
fn listening() -> (UdpSocket, u16) {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).expect("a port");
    socket.set_nonblocking(true).expect("nonblocking");
    let port = socket.local_addr().expect("bound").port();
    (socket, port)
}

fn hears(socket: &UdpSocket) -> impl FnMut() -> bool + '_ {
    move || {
        let mut packet = [0u8; 512];
        socket.recv(&mut packet).is_ok_and(|size| !osc::parse(&packet[..size]).is_empty())
    }
}

#[test]
fn a_connect_says_hello_with_studios_own_address_and_is_done_once_live_is_heard() {
    let live = FakeLive::start(false);
    let (follow, listen) = listening();
    let started = Instant::now();
    let connected = connect("localhost", &[live.address], listen, Duration::from_secs(3), hears(&follow)).expect("heard");
    assert_eq!(
        live.told(),
        Some(("127.0.0.1".to_string(), listen)),
        "Studio's address on the way to Live: loopback here"
    );
    assert_eq!(
        connected.live,
        Remote {
            host: "localhost".into(),
            port: live.address.port()
        }
    );
    assert_eq!(
        connected.studio,
        Remote {
            host: "127.0.0.1".into(),
            port: listen
        }
    );
    assert!(
        connected.heard_after_ms < 1_000.0 && started.elapsed() < Duration::from_secs(1),
        "{connected:?}"
    );
}

#[test]
fn a_connect_with_no_port_tries_each_port_of_the_list_until_live_answers() {
    // The first ports of the list are taken by something that says nothing
    // (here: held, silent); Studio Link answers on a later one.
    let silent_a = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
    let silent_b = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
    let live = FakeLive::start(false);
    let ports = [
        silent_a.local_addr().expect("bound"),
        silent_b.local_addr().expect("bound"),
        live.address,
    ];
    let (follow, listen) = listening();
    let connected = connect("localhost", &ports, listen, Duration::from_secs(3), hears(&follow)).expect("heard on the third");
    assert_eq!(
        connected.live,
        Remote {
            host: "localhost".into(),
            port: live.address.port()
        },
        "controls Live on the port that answered"
    );
    assert_eq!(live.told(), Some(("127.0.0.1".to_string(), listen)));
}

#[test]
fn nothing_on_lives_port_is_said() {
    // A port just let go of: nothing takes it.
    let free = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))
        .expect("a port")
        .local_addr()
        .expect("bound");
    let (follow, listen) = listening();
    let Err(LinkError::NotHeard {
        host, port, seconds, hint, ..
    }) = connect("127.0.0.1", &[free], listen, Duration::from_millis(600), hears(&follow))
    else {
        panic!("nothing to hear")
    };
    assert_eq!((host.as_str(), port, seconds), ("127.0.0.1", free.port(), 0.6));
    assert!(hint.contains("says nothing takes UDP"), "{hint}");
}

#[test]
fn live_answering_with_its_transport_blocked_points_at_this_firewall() {
    let live = FakeLive::start(true);
    let (follow, listen) = listening();
    let Err(LinkError::NotHeard { hint, .. }) = connect("127.0.0.1", &[live.address], listen, Duration::from_millis(600), hears(&follow))
    else {
        panic!("the transport never arrives")
    };
    assert!(
        hint.contains("answered the hello") && hint.contains(&format!("UDP {listen}")),
        "{hint}"
    );
}

/// At the recital a Studio Follow device on Live's Main track kept Studio
/// Link quiet, and a connect blamed this computer's firewall.
#[test]
fn live_kept_quiet_by_the_studio_follow_device_says_so() {
    let live = FakeLive::quiet();
    let (follow, listen) = listening();
    let Err(LinkError::NotHeard { hint, .. }) = connect("127.0.0.1", &[live.address], listen, Duration::from_millis(600), hears(&follow))
    else {
        panic!("a quiet Studio Link sends no transport")
    };
    assert!(hint.contains("Studio Follow is on Main") && !hint.contains("firewall"), "{hint}");
    let found = find(&[live.address], Duration::from_millis(300)).expect("a socket");
    assert_eq!(
        found.first().and_then(|l| l.quiet.as_deref()),
        Some("Studio Follow is on Main"),
        "{found:?}"
    );
}

#[test]
fn a_name_with_no_address_is_refused_before_anything_is_sent() {
    assert!(matches!(
        live_address("no-such-live.invalid", 9001),
        Err(LinkError::NoAddress { .. })
    ));
    assert_eq!(live_address(" 127.0.0.1 ", 9001), Ok(SocketAddr::from((Ipv4Addr::LOCALHOST, 9001))));
}

#[test]
fn find_lists_each_live_that_answers_once() {
    let (voyager, other) = (FakeLive::start(false), FakeLive::start(false));
    // Told already: it says where it sends.
    let (_follow, listen) = listening();
    let _ = connect("127.0.0.1", &[other.address], listen, Duration::from_millis(100), || {
        other.told().is_some()
    });
    let found = find(&[voyager.address, other.address, voyager.address], Duration::from_millis(300)).expect("a socket");
    assert_eq!(found.len(), 2, "{found:?}");
    let first = found.iter().find(|live| live.live.port == voyager.address.port()).expect("voyager");
    assert_eq!(
        (first.name.as_str(), first.version.as_str(), &first.sends_to),
        ("voyager", "Live 12.1.5", &None)
    );
    let told = found.iter().find(|live| live.live.port == other.address.port()).expect("the other");
    assert_eq!(
        told.sends_to,
        Some(Remote {
            host: "127.0.0.1".into(),
            port: listen
        })
    );
    assert!(find(&[], Duration::from_millis(50)).expect("a socket").is_empty());
}

#[test]
fn a_ping_goes_to_everyone_here() {
    let to = broadcasts(&[9001, 47201]);
    assert_eq!(to[0], SocketAddr::from((Ipv4Addr::BROADCAST, 9001)));
    assert!(to.contains(&SocketAddr::from((Ipv4Addr::BROADCAST, 47201))), "every port");
    assert!(to.iter().all(|address| [9001, 47201].contains(&address.port())));
}
