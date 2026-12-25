//! The door and the link: a wrong pass refused, typed, by either end; a
//! knock from beyond the local network not answered; a link that loses
//! its connection (cut, or the relay gone and back) joins again by itself
//! and its peers hear it go and come back. Waits are on a condition,
//! bounded, never a fixed time.

use std::{
    net::IpAddr,
    time::{Duration, Instant},
};

use crate::{JoinError, Link, LinkState, Pass, Reach, Relay, join};
use carrier::{Carrier, Event, PeerId, Refusal, To};

fn relay(pass: &Pass) -> Relay {
    Relay::start("127.0.0.1:0".parse().expect("an address"), pass.clone()).expect("a relay")
}

/// Until `done`, for at most ten seconds.
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::yield_now();
        std::thread::park_timeout(Duration::from_millis(5));
    }
}

#[test]
fn the_right_pass_is_let_in_and_a_wrong_one_refused() {
    let pass = Pass::mint().expect("a pass");
    let relay = relay(&pass);
    let host = join(relay.addr(), PeerId(1), &pass).expect("let in");
    let wrong = Pass::parse("0000-0000-0000").expect("a pass");
    assert_eq!(
        join(relay.addr(), PeerId(2), &wrong).err(),
        Some(JoinError::Refused(Refusal::WrongToken))
    );
    until("only the host is in", || relay.peers() == [PeerId(1)]);
    drop(host);
}

#[test]
fn a_relay_without_the_pass_is_found_out_before_the_peer_proves_anything() {
    // The peer checks the relay's proof first: a machine that isn't the
    // show's gets nothing it could test a pass against.
    let theirs = Pass::mint().expect("a pass");
    let relay = relay(&theirs);
    let mine = Pass::mint().expect("another");
    assert_eq!(
        join(relay.addr(), PeerId(7), &mine).err(),
        Some(JoinError::Refused(Refusal::WrongToken))
    );
    assert!(relay.peers().is_empty());
}

#[test]
fn only_the_local_network_is_answered() {
    let ip = |text: &str| text.parse::<IpAddr>().expect("an address");
    for near in [
        "127.0.0.1",
        "192.168.1.20",
        "10.0.0.4",
        "172.20.1.1",
        "169.254.3.3",
        "100.101.2.3",
        "::1",
        "fe80::1",
        "fd7a:115c:a1e0::1",
        "::ffff:192.168.1.2",
    ] {
        assert!(Reach::Lan.answers(ip(near)), "{near} is near");
    }
    for far in ["8.8.8.8", "1.1.1.1", "2606:4700::1111", "::ffff:8.8.8.8"] {
        assert!(!Reach::Lan.answers(ip(far)), "{far} is far");
        assert!(Reach::Any.answers(ip(far)));
    }
}

#[test]
fn a_link_joins_again_after_its_connection_is_cut_and_the_host_hears_it() {
    let pass = Pass::mint().expect("a pass");
    let relay = relay(&pass);
    let host = join(relay.addr(), PeerId(1), &pass).expect("the host");
    let phone = Link::open(&relay.addr().to_string(), PeerId(2), pass).expect("a link");
    until("the link is up", || phone.state() == LinkState::Up && phone.peers() == [PeerId(1)]);
    phone.send(To::Peer(PeerId(1)), b"go".to_vec()).expect("sent");
    let mut heard = Vec::new();
    until("the host heard the phone come and press", || {
        heard.extend(host.receive());
        heard.contains(&Event::Received {
            from: PeerId(2),
            bytes: b"go".to_vec(),
        })
    });
    assert!(heard.contains(&Event::Joined { peer: PeerId(2) }));
    phone.cut();
    assert!(
        phone.send(To::Peer(PeerId(1)), b"lost".to_vec()).is_err(),
        "nothing goes while it's down"
    );
    until("the link is up again", || {
        phone.state() == LinkState::Up && phone.peers() == [PeerId(1)]
    });
    phone.send(To::Peer(PeerId(1)), b"back".to_vec()).expect("sent again");
    let mut after = Vec::new();
    until("the host heard it back", || {
        after.extend(host.receive());
        after.contains(&Event::Received {
            from: PeerId(2),
            bytes: b"back".to_vec(),
        })
    });
    assert!(!after.contains(&Event::Received {
        from: PeerId(2),
        bytes: b"lost".to_vec()
    }));
    assert!(after.contains(&Event::Joined { peer: PeerId(2) }), "joined again: {after:?}");
}

/// A host whose own seat was dropped sits down again: its followers hear it
/// without anything started again.
#[test]
fn a_host_s_own_seat_is_taken_at_once_and_again_after_it_is_lost() {
    let pass = Pass::mint().expect("a pass");
    let relay = relay(&pass);
    let address = relay.addr().to_string();
    let within = Duration::from_secs(5);
    let host = Link::open_joined(&address, PeerId(1), pass.clone(), within).expect("the host");
    assert_eq!(host.state(), LinkState::Up);
    let phone = join(relay.addr(), PeerId(2), &pass).expect("a follower");
    host.cut();
    until("the host is back", || host.state() == LinkState::Up && host.peers() == [PeerId(2)]);
    host.send(To::Everyone, b"here".to_vec()).expect("sent");
    let mut heard = Vec::new();
    until("the follower hears it", || {
        heard.extend(phone.receive());
        heard.contains(&Event::Received {
            from: PeerId(1),
            bytes: b"here".to_vec(),
        })
    });
    let other = Pass::mint().expect("a pass");
    assert!(matches!(
        Link::open_joined(&address, PeerId(3), other, within),
        Err(JoinError::Refused(_))
    ));
}

#[test]
fn a_link_waits_out_a_relay_that_went_and_joins_the_one_that_came_back() {
    let pass = Pass::mint().expect("a pass");
    let first = relay(&pass);
    let addr = first.addr();
    let phone = Link::open(&addr.to_string(), PeerId(2), pass.clone()).expect("a link");
    until("up", || phone.state() == LinkState::Up);
    drop(first);
    until("it knows the relay went", || matches!(phone.state(), LinkState::Connecting { .. }));
    let again = Relay::start(addr, pass).expect("the relay back on its port");
    phone.retry();
    until("up on the new relay", || {
        phone.state() == LinkState::Up && again.peers() == [PeerId(2)]
    });
}

#[test]
fn a_link_with_the_wrong_pass_stops_and_says_why() {
    let relay = relay(&Pass::mint().expect("a pass"));
    let phone = Link::open(&relay.addr().to_string(), PeerId(2), Pass::mint().expect("not it")).expect("a link");
    until("refused", || phone.state() == LinkState::Refused(Refusal::WrongToken));
    assert!(phone.send(To::Everyone, vec![1]).is_err());
}

/// Another computer had the relay's address for a while.
#[test]
fn a_link_refused_joins_once_the_right_relay_is_there() {
    let pass = Pass::mint().expect("a pass");
    let other = relay(&Pass::mint().expect("another"));
    let addr = other.addr();
    let phone = Link::open(&addr.to_string(), PeerId(2), pass.clone()).expect("a link");
    until("refused", || phone.state() == LinkState::Refused(Refusal::WrongToken));
    drop(other);
    // The other's port is let go of a moment later.
    let mut right = None;
    until("the right relay on its port", || {
        right = Relay::start(addr, pass.clone()).ok();
        right.is_some()
    });
    until("up by itself", || phone.state() == LinkState::Up);
}
