//! The host keeps the session contract's promises (`session-conformance`),
//! and hosts on a network that loses a fifth of everything end with the
//! same project and the same people: nothing sleeps, time is a number.

use std::sync::Arc;

use carrier::Invite;
use carrier_fake::FakeNetwork;
use session::{DeviceId, PersonId, Pointer};
use sync_fake::FakeDocument;
use timeline::Tool;

use super::*;

fn host(document: &Arc<FakeDocument>, peer: u64, me: Option<Me>) -> Host {
    let shared: SharedDocumentRef = document.clone();
    Host::new(shared, peer, me, 0.0)
}

struct Rig;

impl session_conformance::Rig for Rig {
    type Host = Host;
    fn host(&mut self) -> Host {
        host(&Arc::new(FakeDocument::new(1)), 1, None).with_network(Arc::new(FakeNetwork::new()))
    }
}

session_conformance::suite!(|| Rig);

fn me(person: u64) -> Me {
    Me {
        author: Author {
            person: PersonId(person),
            device: DeviceId(100 + person),
        },
        name: format!("Person {person}"),
        role: Role::Member,
        device: DeviceKind::Desktop,
    }
}

/// One person on the network: their copy and their host.
struct Device {
    document: Arc<FakeDocument>,
    host: Host,
}

fn on(network: &FakeNetwork, person: u64) -> Device {
    let document = Arc::new(FakeDocument::new(person));
    let host = host(&document, person, Some(me(person)));
    host.attach(
        Arc::new(network.join(PeerId(person))),
        Connection::Joined {
            invite: Invite::loopback(4100),
        },
    );
    Device { document, host }
}

fn pump(devices: &[Device], now_ms: f64) {
    for _ in 0..64 {
        let taken: usize = devices.iter().map(|device| device.host.receive(now_ms).frames).sum();
        if taken == 0 {
            return;
        }
    }
}

#[test]
fn hosts_converge_over_a_network_that_loses_a_fifth() {
    let network = FakeNetwork::losing(5, 0x5EED);
    let devices: Vec<Device> = (1..=5).map(|person| on(&network, person)).collect();
    let mut now_ms = 0.0;
    for round in 0..40_u64 {
        for (n, device) in devices.iter().enumerate() {
            device.document.edit(round * 10 + n as u64);
            device.host.announce();
            let pointer = Pointer {
                seconds: round as f64,
                track: None,
                tool: Tool::Pointer,
                down: 0.5,
            };
            device.host.set_presence(
                Presence {
                    pointer: Some(pointer),
                    ..Presence::default()
                },
                now_ms,
            );
        }
        pump(&devices, now_ms);
        if round % 5 == 4 {
            now_ms += 2_000.0;
            for device in &devices {
                device.host.heartbeat(now_ms);
            }
            pump(&devices, now_ms);
        }
    }
    // A few quiet heartbeats: what was lost is asked for again.
    for _ in 0..6 {
        now_ms += 2_000.0;
        for device in &devices {
            device.host.heartbeat(now_ms);
        }
        pump(&devices, now_ms);
    }
    assert!(network.lost() > 0, "the network lost something");
    let first = devices[0].document.state();
    assert_eq!(first.len(), 200, "every edit, from everyone");
    for device in &devices {
        assert_eq!(device.document.state(), first, "the same project");
        let people: Vec<PersonId> = device.host.session().people().iter().map(|person| person.id).collect();
        assert_eq!(people, (1..=5).map(PersonId).collect::<Vec<_>>(), "everyone sees everyone");
    }
}

#[test]
fn locked_nothing_goes_out_and_what_arrives_waits_then_unlocking_hands_both_over() {
    let network = FakeNetwork::new();
    let (a, b) = (on(&network, 1), on(&network, 2));
    let both = [a, b];
    pump(&both, 0.0);
    let [a, b] = both;
    a.host.sync(SyncAction::Lock).expect("locks");
    a.document.edit(1);
    a.host.announce();
    b.document.edit(2);
    b.host.announce();
    let both = [a, b];
    pump(&both, 0.0);
    let [a, b] = both;
    assert_eq!(a.host.held(), (true, 1, 1), "one made here, one arrived, both waiting");
    assert_eq!(a.document.state().len(), 1, "b's edit waits");
    assert_eq!(b.document.state().len(), 1, "a's edit waits");
    a.host.sync(SyncAction::Unlock).expect("unlocks");
    let both = [a, b];
    pump(&both, 0.0);
    assert_eq!(both[0].document.state(), both[1].document.state());
    assert_eq!(both[0].document.state().len(), 2);
}

#[test]
fn leaving_drops_the_carrier_and_everyone_else_and_connecting_says_who_we_are() {
    let network = FakeNetwork::new();
    let (a, b) = (on(&network, 1), on(&network, 2));
    let a_host = a.host.with_network(Arc::new(network.clone()));
    let devices = [
        Device {
            document: a.document,
            host: a_host,
        },
        b,
    ];
    pump(&devices, 0.0);
    assert_eq!(devices[0].host.session().people().len(), 2);
    devices[0].host.connect(ConnectionAction::Disconnect).expect("leaves");
    assert_eq!(
        devices[0].host.session().people().iter().map(|p| p.id).collect::<Vec<_>>(),
        [PersonId(1)],
        "alone, still ourselves"
    );
    assert_eq!(devices[0].host.status().connection, Connection::Alone);
    devices[0]
        .host
        .connect(ConnectionAction::Connect {
            invite: Invite::loopback(4100),
        })
        .expect("back");
    pump(&devices, 0.0);
    assert_eq!(devices[1].host.session().people().len(), 2, "b sees a again at once");
}

/// A step of our own goes out alone: what came in some other way (taken in
/// apart, a whole session) is not sent with it again.
#[test]
fn a_step_announced_since_its_own_before_sends_the_step_alone() {
    let network = FakeNetwork::new();
    let devices: Vec<Device> = (1..=3).map(|person| on(&network, person)).collect();
    pump(&devices, 0.0);
    // Fifty edits of the first copy's, into the second's copy behind its host's back.
    for n in 0..50 {
        devices[0].document.edit(n);
    }
    let theirs = devices[0]
        .document
        .updates_since(Version::NOTHING)
        .expect("a version")
        .expect("the edits");
    devices[1].document.receive(vec![theirs]).expect("taken in");
    // The second's own step, and only it, reaches the third.
    let before = devices[1].document.version();
    devices[1].document.edit(1_000);
    devices[1].host.announce_since(before);
    pump(&devices, 0.0);
    assert_eq!(
        devices[2].document.state().len(),
        1,
        "the step alone: {:?}",
        devices[2].document.state()
    );
}

/// The engine opened another song (its document is another): a window
/// still holding the last song neither sends it into the new one nor is
/// sent the new one, however many heartbeats; a window given the new
/// song's document fills from the engine. Before, the window's version
/// was answered and its edits taken in: two songs merged, and play
/// sounded both.
#[test]
fn a_copy_of_the_last_song_never_merges_into_the_next() {
    use std::sync::atomic::{AtomicU64, Ordering};
    let network = FakeNetwork::new();
    let song = Arc::new(AtomicU64::new(1));
    let engine_document = Arc::new(FakeDocument::new(9));
    let engine = {
        let song = song.clone();
        host(&engine_document, 9, None).with_document(move || Some(song.load(Ordering::Relaxed)))
    };
    engine.attach(
        Arc::new(network.join(PeerId(9))),
        Connection::Joined {
            invite: Invite::loopback(4100),
        },
    );
    let stale = on(&network, 1);
    stale.host.set_document(Some(1));
    stale.document.edit(1);
    stale.host.announce();
    let pump_all = |devices: &[&Host], now_ms: f64| {
        for _ in 0..64 {
            if devices.iter().map(|host| host.receive(now_ms).frames).sum::<usize>() == 0 {
                return;
            }
        }
    };
    pump_all(&[&engine, &stale.host], 0.0);
    assert_eq!(engine_document.state().len(), 1, "the same song: taken in");
    // Another song: a fresh document on the engine's side.
    song.store(2, Ordering::Relaxed);
    let next = Arc::new(FakeDocument::new(9));
    let engine = {
        let song = song.clone();
        host(&next, 19, None).with_document(move || Some(song.load(Ordering::Relaxed)))
    };
    engine.attach(
        Arc::new(network.join(PeerId(19))),
        Connection::Joined {
            invite: Invite::loopback(4100),
        },
    );
    next.edit(2);
    next.edit(3);
    engine.announce();
    stale.document.edit(4);
    stale.host.announce();
    let fresh = on(&network, 2);
    fresh.host.set_document(engine.document());
    for beat in 1..=4 {
        let now_ms = f64::from(beat) * 2_000.0;
        for host in [&engine, &stale.host, &fresh.host] {
            host.heartbeat(now_ms);
        }
        pump_all(&[&engine, &stale.host, &fresh.host], now_ms);
    }
    assert_eq!(next.state().len(), 2, "the new song alone: nothing of the last one");
    assert_eq!(stale.document.state().len(), 2, "the stale window keeps its song, unmerged");
    assert_eq!(fresh.document.state(), next.state(), "the window that followed has the new song");
    assert!(engine.foreign() > 0 && stale.host.foreign() > 0, "both dropped the other's frames");
}

/// Session's clock starts with the program, Keyflow's in 1970: each still
/// sees the other while they're here, and no longer than that.
#[test]
fn two_clocks_far_apart_see_each_other_until_one_goes_quiet() {
    const SINCE_1970: f64 = 1_798_000_000_000.0;
    let network = FakeNetwork::new();
    let (a, b) = (on(&network, 1), on(&network, 2));
    let here = |device: &Device| device.host.session().people().len();
    let both = [a, b];
    let mut now_ms = 0.0;
    for _ in 0..20 {
        now_ms += 1_000.0;
        // One says so now and then; the other looks at who is here in between.
        both[0].host.heartbeat(now_ms);
        both[1].host.receive(now_ms + SINCE_1970);
        both[1].host.heartbeat(now_ms + SINCE_1970);
        both[0].host.receive(now_ms);
        assert_eq!((here(&both[0]), here(&both[1])), (2, 2), "at {now_ms} ms");
    }
    // The second stops saying anything: gone, by the first's clock.
    both[0].host.heartbeat(now_ms + session::PRESENCE_TIMEOUT_MS + 1.0);
    assert_eq!(here(&both[0]), 1);
}
