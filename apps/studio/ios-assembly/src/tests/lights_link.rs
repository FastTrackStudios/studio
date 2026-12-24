//! The phone's lights link end to end over real TCP on 127.0.0.1: a press
//! on the phone reaches the lights machine's busk and its state comes back;
//! a wrong pass is turned away and said so; a link cut comes back by
//! itself and gets the busk whole. Waits are on a condition, bounded.

use std::{
    net::SocketAddr,
    sync::Arc,
    time::{Duration, Instant},
};

use carrier::{CarrierRef, PeerId};
use ignition_link::{DESK, DeskHost, DeskLink, Heard, Status};
use launcher_model::busk::{Busk, BuskPress, Hold};

fn now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}

/// The lights machine: its relay on a free port and its own peer.
fn lights() -> (lan_carrier::Relay, CarrierRef, String) {
    let pass = lan_carrier::Pass::mint().expect("a pass");
    let relay = lan_carrier::Relay::start(SocketAddr::from(([127, 0, 0, 1], 0)), pass.clone()).expect("a relay");
    let own = lan_carrier::join(relay.addr(), DESK, &pass).expect("its own peer");
    (relay, Arc::new(own), pass.reveal())
}

/// Poll both sides until `done`, for at most ten seconds.
fn until(what: &str, host: &mut DeskHost, busk: &mut Busk, phone: &mut DeskLink, mut done: impl FnMut(&DeskLink) -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        for heard in host.poll(now()) {
            if let Heard::Press { press, .. } = heard {
                busk.press(press);
            }
        }
        host.publish_busk(busk, now());
        phone.poll(now());
        if done(phone) {
            return;
        }
        assert!(Instant::now() < end, "never: {what}");
        std::thread::park_timeout(Duration::from_millis(5));
    }
}

#[test]
fn a_press_on_the_phone_plays_on_the_lights_machine_and_comes_back() {
    let (relay, own, pass) = lights();
    let (mut host, mut busk) = (DeskHost::new(own), Busk::default());
    let link = crate::lights_link(&relay.addr().to_string(), 42, &pass.to_lowercase()).expect("a link");
    let mut phone = DeskLink::new(link.carrier());
    until(
        "the phone has the busk and a round trip",
        &mut host,
        &mut busk,
        &mut phone,
        |phone| phone.busk().is_some() && matches!(phone.status(now()), Status::Up { .. }),
    );
    assert!(link.trouble().is_none());
    phone.press(BuskPress::Hold(Hold::BlueOut)).expect("sent");
    until("blue out came back", &mut host, &mut busk, &mut phone, |phone| {
        phone.busk().is_some_and(|b| b.hold == Some(Hold::BlueOut))
    });
    assert_eq!(busk.hold, Some(Hold::BlueOut), "the lights machine's busk is the one that changed");
}

#[test]
fn a_wrong_pass_is_turned_away_and_said() {
    let (relay, _own, _pass) = lights();
    let link = crate::lights_link(&relay.addr().to_string(), 42, "0000-0000-0000").expect("a link");
    let end = Instant::now() + Duration::from_secs(10);
    while !link.refused() {
        assert!(Instant::now() < end, "never refused");
        std::thread::park_timeout(Duration::from_millis(5));
    }
    assert_eq!(link.trouble().as_deref(), Some("the pass isn't this machine's"));
    assert!(relay.peers() == [DESK], "only the lights machine's own peer is in");
    assert!(crate::check_pass("not a pass").is_err());
}

#[test]
fn a_phone_cut_off_rejoins_and_the_lights_machine_runs_on() {
    let (relay, own, pass) = lights();
    let (mut host, mut busk) = (DeskHost::new(own), Busk::default());
    let link = crate::lights_link(&relay.addr().to_string(), 42, &pass).expect("a link");
    let mut phone = DeskLink::new(link.carrier());
    until("up", &mut host, &mut busk, &mut phone, |phone| phone.busk().is_some());
    // The phone goes (the relay drops it); the lights machine changes on its own meanwhile.
    for peer in relay.peers().into_iter().filter(|p| *p != DESK) {
        assert_eq!(peer, PeerId(42));
    }
    drop(phone);
    drop(link);
    busk.press(BuskPress::Hold(Hold::BlackOut));
    let link = crate::lights_link(&relay.addr().to_string(), 42, &pass).expect("back");
    let mut phone = DeskLink::new(link.carrier());
    until(
        "the phone back with what happened while it was gone",
        &mut host,
        &mut busk,
        &mut phone,
        |phone| phone.busk().is_some_and(|b| b.hold == Some(Hold::BlackOut)),
    );
}
