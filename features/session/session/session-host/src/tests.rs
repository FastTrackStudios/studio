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

/// A device that keeps several songs, each a document of its own, one open.
#[derive(Clone)]
struct Songs {
    kept: Arc<Mutex<std::collections::BTreeMap<u64, Arc<FakeDocument>>>>,
    open: Arc<Mutex<Option<u64>>>,
    peer: u64,
    /// What it makes of its own the next time it takes something in; then
    /// not handed over yet.
    makes: Arc<Mutex<Option<Update>>>,
    put_back: Arc<Mutex<Option<Update>>>,
    /// Whether what's open here can't be let go of.
    stays: Arc<Mutex<bool>>,
}

impl Songs {
    fn new(peer: u64) -> Songs {
        Songs {
            kept: Arc::default(),
            open: Arc::default(),
            peer,
            makes: Arc::default(),
            put_back: Arc::default(),
            stays: Arc::default(),
        }
    }

    fn open(&self, song: u64) {
        let peer = self.peer * 100 + song;
        self.kept
            .lock()
            .unwrap()
            .entry(song)
            .or_insert_with(|| Arc::new(FakeDocument::new(peer)));
        *self.open.lock().unwrap() = Some(song);
    }

    fn song(&self, song: u64) -> Arc<FakeDocument> {
        self.kept.lock().unwrap()[&song].clone()
    }

    fn now(&self) -> Option<u64> {
        *self.open.lock().unwrap()
    }

    fn host(&self, network: &FakeNetwork) -> Host {
        let (tagged, taking, following) = (self.clone(), self.clone(), self.clone());
        Host::new(Arc::new(self.clone()), self.peer, None, 0.0)
            .with_network(Arc::new(network.clone()))
            .with_document(move || tagged.now())
            .with_documents(
                move |song, updates| {
                    let kept = taking.kept.lock().unwrap().get(&song).cloned();
                    kept.map_or(Ok(false), |kept| {
                        kept.receive(updates)?;
                        if let Some(own) = taking.makes.lock().unwrap().take() {
                            kept.receive(vec![own.clone()])?;
                            *taking.put_back.lock().unwrap() = Some(own);
                        }
                        Ok(true)
                    })
                },
                move |song, _| {
                    let stays = *following.stays.lock().unwrap();
                    if !stays {
                        following.open(song);
                    }
                    !stays
                },
            )
    }
}

impl SharedDocument for Songs {
    fn version(&self) -> Version {
        self.now().map_or(Version::NOTHING, |song| self.song(song).version())
    }

    fn updates_since(&self, theirs: Version) -> Result<Option<Update>, SyncError> {
        self.now().map_or(Ok(None), |song| self.song(song).updates_since(theirs))
    }

    fn receive(&self, updates: Vec<Update>) -> Result<(), SyncError> {
        self.now().map_or(Ok(()), |song| self.song(song).receive(updates))
    }

    fn put_back(&self) -> Option<Update> {
        self.put_back.lock().unwrap().take()
    }
}

/// `sharing` shares its song 1, `joined` connects and has it.
fn shared_and_joined(network: &FakeNetwork) -> [(Songs, Host); 2] {
    let (sharing, joined) = (Songs::new(1), Songs::new(2));
    let hosts = [sharing.host(network), joined.host(network)];
    sharing.open(1);
    sharing.song(1).edit(10);
    hosts[0].connect(ConnectionAction::Share).expect("shares");
    hosts[1]
        .connect(ConnectionAction::Connect {
            invite: Invite::loopback(4100),
        })
        .expect("connects");
    run(&hosts.each_ref());
    assert_eq!(joined.now(), Some(1), "it's of the song shared");
    assert_eq!(joined.song(1).state(), sharing.song(1).state());
    let [first, second] = hosts;
    [(sharing, first), (joined, second)]
}

/// Everything announced and taken in, until a round brings nothing.
fn run(hosts: &[&Host]) {
    for _ in 0..64 {
        let mut taken = 0;
        for host in hosts {
            host.announce();
            taken += host.receive(0.0).frames;
        }
        if taken == 0 {
            return;
        }
    }
    panic!("frames still arriving after 64 rounds");
}

/// Who shares the session opens another song: a device joined from
/// elsewhere follows, and what it did in the last one before it heard is in
/// the last one, on the host.
#[test]
fn a_joined_copy_follows_to_the_next_song_and_its_last_edit_stays_in_the_song_it_was_made_in() {
    let network = FakeNetwork::new();
    let [(sharing, host), (joined, guest)] = shared_and_joined(&network);
    joined.song(1).edit(11);
    sharing.open(2);
    sharing.song(2).edit(20);
    // The host first: it's on the next song as the edit arrives.
    host.announce();
    run(&[&guest, &host]);
    assert_eq!(joined.now(), Some(2), "it followed");
    assert_eq!(joined.song(2).state(), sharing.song(2).state());
    assert_eq!(sharing.song(2).state().len(), 1, "nothing of the last song in it");
    assert_eq!(sharing.song(1).state().len(), 2, "the late edit is in the song it was made in");
}

/// Which song it is is said again with every heartbeat, for whoever missed
/// it; a copy still on the last one says nothing that is taken for a song
/// opened, and a song of the guest's own, opened since, stays.
#[test]
fn only_who_shares_the_session_says_which_song_it_is_and_only_a_change_is_followed() {
    let network = FakeNetwork::new();
    let [(sharing, host), (joined, guest)] = shared_and_joined(&network);
    // A window of the host's left on song 1.
    let stale = on(&network, 3);
    stale.host.set_document(Some(1));
    stale.document.edit(12);
    joined.open(7);
    joined.song(7).edit(70);
    for beat in 1..=3 {
        for host in [&host, &guest, &stale.host] {
            host.heartbeat(f64::from(beat) * 2_000.0);
        }
        run(&[&host, &guest, &stale.host]);
    }
    assert_eq!(joined.now(), Some(7), "its own song stays: the host opened no other");
    assert_eq!(joined.song(7).state().len(), 1, "and nothing went in it");
    sharing.open(2);
    host.heartbeat(8_000.0);
    run(&[&host, &guest, &stale.host]);
    assert_eq!((sharing.now(), joined.now()), (Some(2), Some(2)), "another song opened is followed");
    assert!(joined.song(2).state().is_empty());
}

/// Locked, a song changes under what's held: unlocked, each update is in
/// the song it's of.
#[test]
fn what_a_lock_held_goes_to_the_song_it_is_of() {
    let network = FakeNetwork::new();
    let [(sharing, host), (joined, guest)] = shared_and_joined(&network);
    host.sync(SyncAction::Lock).expect("locks");
    joined.song(1).edit(11);
    sharing.song(1).edit(12);
    run(&[&guest, &host]);
    assert_eq!(host.held(), (true, 1, 1));
    sharing.open(2);
    host.sync(SyncAction::Unlock).expect("unlocks");
    assert!(
        sharing.song(2).state().is_empty(),
        "song 2 was opened while locked: none of it is its"
    );
    assert_eq!(sharing.song(1).state().len(), 3, "both made in song 1, and the one it had");
    guest.receive(0.0);
    assert_eq!(joined.song(1).state().len(), 3, "and what was held here went out as song 1's");
}

/// What a copy makes of its own as it takes the others' in is nobody
/// else's: they have it at once, without another edit here.
#[test]
fn what_a_copy_puts_back_is_sent_at_once() {
    let network = FakeNetwork::new();
    let [(sharing, host), (joined, guest)] = shared_and_joined(&network);
    let own = {
        let elsewhere = FakeDocument::new(77);
        let nothing = elsewhere.version();
        elsewhere.edit(70);
        elsewhere.updates_since(nothing).expect("a version").expect("an edit")
    };
    // As if the edit coming took the place of one of its own.
    *sharing.makes.lock().unwrap() = Some(own);
    joined.song(1).edit(11);
    run(&[&guest, &host]);
    assert_eq!(joined.song(1).state().len(), 3);
    assert_eq!(joined.song(1).state(), sharing.song(1).state());
}

/// A copy that couldn't follow (what's open there was never saved) is told
/// again, and follows once it can.
#[test]
fn a_song_not_followed_to_is_followed_to_once_it_can_be() {
    let network = FakeNetwork::new();
    let [(sharing, host), (joined, guest)] = shared_and_joined(&network);
    *joined.stays.lock().unwrap() = true;
    sharing.open(2);
    sharing.song(2).edit(20);
    for beat in 1..=2 {
        host.heartbeat(f64::from(beat) * 2_000.0);
        run(&[&host, &guest]);
        assert_eq!(joined.now(), Some(1), "it stays");
    }
    *joined.stays.lock().unwrap() = false;
    host.heartbeat(6_000.0);
    run(&[&host, &guest]);
    assert_eq!(joined.now(), Some(2));
    assert_eq!(joined.song(2).state(), sharing.song(2).state());
}

/// Something done here is lost if who shares the session goes before they're
/// known to have it, and when it's done with them gone, or back with another
/// song that can't be followed to yet. It's lost no more once they have it.
#[test]
fn what_is_done_here_is_lost_until_who_shares_the_session_has_it() {
    let network = FakeNetwork::new();
    let [(sharing, host), (joined, guest)] = shared_and_joined(&network);
    // What was done is told by the first, and that it's there by the next.
    let beat = |now_ms: f64| {
        for now_ms in [now_ms, now_ms + 500.0] {
            host.heartbeat(now_ms);
            guest.heartbeat(now_ms);
            run(&[&host, &guest]);
        }
    };
    joined.song(1).edit(11);
    beat(2_000.0);
    host.connect(ConnectionAction::Disconnect).expect("goes");
    guest.receive(2_501.0);
    assert!(!guest.is_lost(), "they had all of it");
    joined.song(1).edit(12);
    guest.announce();
    assert!(guest.is_lost(), "they're gone");
    host.connect(ConnectionAction::Share).expect("comes back");
    beat(4_000.0);
    assert_eq!(sharing.song(1).state().len(), 3);
    assert!(!guest.is_lost(), "they have it now");
    // Back with another song, and ours has to stay for a while.
    host.connect(ConnectionAction::Disconnect).expect("goes");
    guest.receive(4_501.0);
    *joined.stays.lock().unwrap() = true;
    sharing.open(2);
    host.connect(ConnectionAction::Share).expect("comes back");
    beat(6_000.0);
    assert!(guest.stays_behind() && !guest.is_lost());
    joined.song(1).edit(13);
    guest.announce();
    assert!(guest.is_lost(), "done to a song they've left");
    *joined.stays.lock().unwrap() = false;
    beat(8_000.0);
    assert_eq!(joined.now(), Some(2));
    assert!(!guest.stays_behind() && !guest.is_lost(), "it went with the song it was done to");
}

/// It's on its own from when they go to when they're heard again, through
/// every attempt to join in between; and not once it left by itself.
#[test]
fn a_guest_is_on_its_own_until_who_shares_the_session_is_back() {
    let network = FakeNetwork::new();
    let [(_, host), (_, guest)] = shared_and_joined(&network);
    host.heartbeat(2_000.0);
    run(&[&host, &guest]);
    assert!(!guest.is_on_its_own() && !host.is_on_its_own());

    host.connect(ConnectionAction::Disconnect).expect("goes");
    guest.receive(2_501.0);
    assert!(guest.is_on_its_own() && !host.is_on_its_own());

    host.connect(ConnectionAction::Share).expect("comes back");
    for now_ms in [4_000.0, 4_500.0] {
        host.heartbeat(now_ms);
        guest.heartbeat(now_ms);
        run(&[&host, &guest]);
    }
    assert!(!guest.is_on_its_own());

    guest.connect(ConnectionAction::Disconnect).expect("leaves");
    assert!(!guest.is_on_its_own(), "it left");
}

/// What's held while locked isn't there either.
#[test]
fn what_a_lock_holds_is_lost_if_its_copy_goes() {
    let network = FakeNetwork::new();
    let [(_, host), (joined, guest)] = shared_and_joined(&network);
    guest.sync(SyncAction::Lock).expect("locks");
    assert!(!guest.is_lost());
    joined.song(1).edit(11);
    guest.announce();
    assert!(guest.is_lost());
    guest.sync(SyncAction::Unlock).expect("unlocks");
    host.heartbeat(2_000.0);
    run(&[&host, &guest]);
    host.heartbeat(4_000.0);
    run(&[&host, &guest]);
    assert!(!guest.is_lost(), "it's there now");
}

/// A copy that couldn't follow once has nothing to do with the next session.
#[test]
fn a_song_not_followed_to_is_forgotten_with_its_session() {
    let network = FakeNetwork::new();
    let [(sharing, host), (joined, guest)] = shared_and_joined(&network);
    *joined.stays.lock().unwrap() = true;
    sharing.open(2);
    host.heartbeat(2_000.0);
    run(&[&host, &guest]);
    assert!(guest.stays_behind());
    guest.connect(ConnectionAction::Disconnect).expect("leaves");
    guest
        .connect(ConnectionAction::Connect {
            invite: Invite::loopback(4100),
        })
        .expect("connects");
    assert!(!guest.stays_behind());
}

#[test]
fn one_large_answer_while_a_peer_is_joining_then_repair() {
    let network = FakeNetwork::new();
    let source = on(&network, 1);
    let receiver = on(&network, 2);
    pump_source(&source, &receiver, 0.);
    for n in 0..12_000 {
        source.document.edit(n);
    }
    let before = source.host.sent();
    pump_source(&source, &receiver, 100.);
    assert_eq!(source.host.sent(), before + 1);
    // The receiver is busy opening the song. Its heartbeat still says
    // it has nothing, even twice within one turn.
    receiver.host.inner().say_version();
    pump_source(&source, &receiver, 2100.);
    assert_eq!(source.host.sent(), before + 1);
    pump_source(&source, &receiver, 10100.);
    assert_eq!(source.host.sent(), before + 2);
    source.document.edit(12_000);
    pump_source(&source, &receiver, 10101.);
    assert_eq!(source.host.sent(), before + 3);
    receiver.host.receive(10102.);
    assert_eq!(source.document.version(), receiver.document.version());

    fn pump_source(source: &Device, receiver: &Device, now: f64) {
        receiver.host.inner().say_version();
        source.host.receive(now);
    }
}

#[test]
fn a_network_window_leaves_a_large_join_to_the_host_but_repairs_a_persistent_gap() {
    let network = FakeNetwork::new();
    let window = on(&network, 1);
    let receiver = on(&network, 2);
    window.host.set_network(Arc::new(network.clone()));
    window.host.receive(0.);
    receiver.host.receive(0.);
    for n in 0..12_000 {
        window.document.edit(n);
    }
    let before = window.host.sent();
    for at in [100., 2100., 4100.] {
        receiver.host.inner().say_version();
        window.host.receive(at);
        assert_eq!(window.host.sent(), before);
    }
    receiver.host.inner().say_version();
    window.host.receive(6100.);
    assert_eq!(window.host.sent(), before + 1);
    receiver.host.receive(6101.);
    assert_eq!(window.document.version(), receiver.document.version());
}

#[test]
fn sharing_an_open_song_answers_joiners_without_broadcasting_the_initial_read() {
    let network = Arc::new(FakeNetwork::new());
    let original = Arc::new(FakeDocument::new(1));
    let copy = Arc::new(FakeDocument::new(2));
    let source = host(&original, 1, None).with_network(network.clone());
    let receiver = host(&copy, 2, None).with_network(network);
    original.edit(10);
    source.connect(ConnectionAction::Share).unwrap();
    let before = source.sent();
    source.announce();
    assert_eq!(source.sent(), before);
    receiver
        .connect(ConnectionAction::Connect {
            invite: Invite::loopback(4100),
        })
        .unwrap();
    run(&[&source, &receiver]);
    assert_eq!(copy.state(), original.state());
    original.edit(11);
    source.announce();
    receiver.receive(10.);
    assert_eq!(copy.state(), original.state());
}

/// A song opened here whose copies the windows are handed: sent to them as
/// well, a big one took a second to write out and another to read back.
#[test]
fn a_song_whose_copies_are_handed_over_is_not_sent_but_what_comes_after_is() {
    let network = FakeNetwork::new();
    let joined = [on(&network, 1), on(&network, 2)];
    let [(ours, source), (window, receiver)] = joined.each_ref().map(|device| (&device.document, &device.host));
    run(&[source, receiver]);

    let handing = source.hand_over();
    ours.edit(10);
    let before = source.sent();
    source.announce();
    assert_eq!(source.sent(), before, "on their way to it otherwise");
    window
        .receive(vec![ours.updates_since(Version::NOTHING).unwrap().unwrap()])
        .unwrap();
    handing.they_have(ours.version());
    source.announce();
    assert_eq!(source.sent(), before, "they have it");
    ours.edit(11);
    source.announce();
    receiver.receive(10.);
    assert_eq!(window.state(), ours.state());

    // None were handed any: everyone is sent it after all.
    let handing = source.hand_over();
    ours.edit(12);
    drop(handing);
    source.announce();
    receiver.receive(20.);
    assert_eq!(window.state(), ours.state());
}

#[test]
fn a_join_during_reversals_gets_one_update_after_the_last_answer() {
    let network = FakeNetwork::new();
    let mut devices = vec![on(&network, 1), on(&network, 2)];
    pump(&devices, 0.0);
    let first = &devices[0];
    first.host.begin_reversal();
    first.host.begin_reversal();
    let before = first.document.version();
    first.document.edit(11);
    first.host.announce_since(before);
    first.host.finish_reversal();
    devices.push(on(&network, 3));
    for device in &devices {
        device.host.heartbeat(1000.0);
    }
    pump(&devices, 1000.0);
    for peer in &devices[1..] {
        assert!(peer.document.state().is_empty());
    }
    // One collaborator edits while another joins.
    devices[1].document.edit(22);
    devices[1].host.announce();
    pump(&devices, 1200.0);
    assert_eq!(devices[0].document.state().len(), 2);
    assert_eq!(devices[2].document.state().len(), 1);
    let before = devices[0].document.version();
    devices[0].document.edit(33);
    devices[0].host.announce_since(before);
    devices[0].host.finish_reversal();
    pump(&devices, 1500.0);
    for peer in &devices[1..] {
        assert_eq!(peer.document.state(), devices[0].document.state());
    }
}

/// Said on the device of peer `at`.
fn called(text: &str, at: u64) -> impl FnOnce(&call::Calls) -> Result<call::Calls, std::convert::Infallible> {
    let call = call::Call {
        text: text.into(),
        kind: call::CallKind::Custom,
        lands_at: Some(6.0),
        over_at: Some(6.0),
        entry: None,
        by: "Mina".into(),
        at: 1,
        queued: false,
    };
    move |calls| Ok(calls.with(call, at))
}

fn standing(host: &Host) -> Option<String> {
    host.calls().standing.map(|call| call.text)
}

#[test]
fn a_call_is_on_every_computer_and_whoever_joins_late_has_it_too() {
    let network = FakeNetwork::new();
    let mut devices = vec![on(&network, 1), on(&network, 2)];
    pump(&devices, 0.0);
    let Ok(()) = devices[0].host.call(called("Chorus again", 1));
    pump(&devices, 0.0);
    assert_eq!(standing(&devices[1].host).as_deref(), Some("Chorus again"));
    devices.push(on(&network, 3));
    pump(&devices, 0.0);
    assert_eq!(
        standing(&devices[2].host).as_deref(),
        Some("Chorus again"),
        "with no heartbeat waited for"
    );
    // Taken off from another computer than the one it was said on.
    let Ok(()) = devices[2].host.call(|calls| Ok::<_, std::convert::Infallible>(calls.cleared(3)));
    pump(&devices, 0.0);
    assert!(devices.iter().all(|device| standing(&device.host).is_none()));
}

#[test]
fn calls_come_to_the_same_over_a_network_that_loses_a_fifth() {
    let network = FakeNetwork::losing(5, 0xCA11);
    let devices: Vec<Device> = (1..=4).map(|person| on(&network, person)).collect();
    for said in 0..12 {
        let Ok(()) = devices[said % 4].host.call(called(&format!("Call {said}"), said as u64 % 4 + 1));
        pump(&devices, 0.0);
    }
    for round in 1..=8 {
        let now_ms = f64::from(round) * 2_000.0;
        for device in &devices {
            device.host.heartbeat(now_ms);
        }
        pump(&devices, now_ms);
    }
    assert!(network.lost() > 0, "the network lost something");
    let first = devices[0].host.calls();
    assert!(first.standing.is_some());
    for device in &devices {
        assert_eq!(device.host.calls(), first);
    }
}

#[test]
fn a_guest_hears_the_call_and_cant_say_one() {
    let network = FakeNetwork::new();
    let devices = [on(&network, 1), on(&network, 2)];
    devices[0].host.hold_to(
        Arc::new(|peer| if peer == PeerId(2) { Standing::Looks } else { Standing::Member }),
        Arc::new(|_, _| false),
    );
    pump(&devices, 0.0);
    let Ok(()) = devices[0].host.call(called("Out", 1));
    pump(&devices, 0.0);
    assert_eq!(standing(&devices[1].host).as_deref(), Some("Out"));
    let Ok(()) = devices[1].host.call(called("Mine", 2));
    pump(&devices, 0.0);
    assert_eq!(standing(&devices[0].host).as_deref(), Some("Out"));
}

fn sits(host: &Host, person: u64) -> Option<String> {
    host.session().seat_of(PersonId(person)).map(|seat| seat.name.clone())
}

fn seat(person: u64, name: &str) -> SessionAction {
    SessionAction::Seat {
        person: PersonId(person),
        seat: Some(session::Seat {
            id: "guitar".into(),
            name: name.into(),
        }),
    }
}

#[test]
fn a_seat_given_is_on_every_screen_and_whoever_comes_later_hears_of_it() {
    let network = FakeNetwork::new();
    let mut devices = vec![on(&network, 1), on(&network, 2)];
    pump(&devices, 0.0);
    devices[0].host.act(me(1).author, seat(2, "Guitar 2")).expect("allowed");
    pump(&devices, 0.0);
    assert_eq!(sits(&devices[1].host, 2).as_deref(), Some("Guitar 2"), "on their own screen");
    // A window says its presence and knows of no seat: it's kept.
    devices[1].host.set_presence(Presence::default(), 10.0);
    pump(&devices, 10.0);
    assert_eq!(sits(&devices[0].host, 2).as_deref(), Some("Guitar 2"));
    devices.push(on(&network, 3));
    pump(&devices, 20.0);
    for device in &devices {
        device.host.heartbeat(2_000.0);
    }
    pump(&devices, 2_000.0);
    assert_eq!(sits(&devices[2].host, 2).as_deref(), Some("Guitar 2"));
    // Up again, and up it stays.
    let up = SessionAction::Seat {
        person: PersonId(2),
        seat: None,
    };
    devices[2].host.act(me(3).author, up).expect("allowed");
    pump(&devices, 2_000.0);
    for device in &devices {
        device.host.heartbeat(4_000.0);
    }
    pump(&devices, 4_000.0);
    assert!(devices.iter().all(|device| sits(&device.host, 2).is_none()));
}

#[test]
fn a_second_device_of_someone_who_sits_sits_there_too() {
    let network = FakeNetwork::new();
    let first = on(&network, 1);
    first.host.act(me(1).author, seat(1, "Guitar 2")).expect("allowed");
    let document = Arc::new(FakeDocument::new(9));
    let mut tablet = me(1);
    tablet.author.device = session::DeviceId(99);
    let host = host(&document, 9, Some(tablet));
    host.attach(
        Arc::new(network.join(PeerId(9))),
        Connection::Joined {
            invite: Invite::loopback(4100),
        },
    );
    let devices = [first, Device { document, host }];
    pump(&devices, 0.0);
    devices[1].host.heartbeat(1.0);
    pump(&devices, 1.0);
    let theirs = devices[1].host.session();
    assert_eq!(theirs.devices_of(PersonId(1)).count(), 2);
    assert!(theirs.devices_of(PersonId(1)).all(|device| device.presence.seat.is_some()));
}

/// What's asked of who shares the session goes another way than the edits
/// do, and would overtake them: it waits till they're known to be there.
#[test]
fn what_waits_for_an_edit_to_be_heard_is_done_once_it_is() {
    let network = FakeNetwork::new();
    let [(sharing, host), (joined, guest)] = shared_and_joined(&network);
    let had = Arc::new(Mutex::new(Vec::new()));
    let asks = || {
        let (had, there) = (had.clone(), sharing.song(1));
        guest.once_heard(move || {
            had.lock().unwrap().push(there.state().len());
            true
        })
    };
    let beat = |now_ms: f64| {
        host.heartbeat(now_ms);
        run(&[&host, &guest]);
        guest.receive(now_ms);
    };
    beat(2_000.0);
    assert!(asks());
    assert_eq!(*had.lock().unwrap(), [1], "at once with nothing on its way");

    joined.song(1).edit(11);
    guest.announce();
    assert!(asks());
    guest.receive(2_100.0);
    assert_eq!(had.lock().unwrap().len(), 1, "not without it");
    // It gets there with the first, and that it did is said by the next.
    beat(4_000.0);
    beat(4_500.0);
    assert_eq!(*had.lock().unwrap(), [1, 2]);

    // One who never stops isn't kept waiting for good.
    guest.receive(5_000.0);
    joined.song(1).edit(12);
    guest.announce();
    assert!(asks());
    guest.receive(14_000.0);
    assert_eq!(had.lock().unwrap().len(), 2);
    guest.receive(15_000.0);
    assert_eq!(had.lock().unwrap().len(), 3);

    host.connect(ConnectionAction::Disconnect).expect("goes");
    guest.receive(15_100.0);
    joined.song(1).edit(13);
    guest.announce();
    assert!(!guest.once_heard(|| false), "said at once that nobody is there");
}
