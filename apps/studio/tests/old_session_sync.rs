//! Old Studio's relay held by the lock, ported to two people's session
//! hosts over the loopback carrier: `6985ad98f
//! crates/studio-core/session/session-sync/src/relay/tests.rs`, its two
//! tests with a running relay. The four document-level ones are
//! `project-document`'s `tests/old_session_sync.rs`.
//!
//! Everyone is in this one process, on a loopback relay (127.0.0.1, a free
//! port, real sockets): no network and no sleeps (the old waited with
//! `tokio::time::sleep`, and once 300 ms to show nothing came). What's in
//! flight is counted and waited on, bounded; "nothing came" is a round in
//! which every frame in flight arrived and changed nothing.
//!
//! What changed in the meaning: old `Relay` kept a song's document and a
//! live set's copy of it in step on one device, passing what either lacked
//! whenever either changed, and passing nothing while the device was
//! locked (a `watch` of the lock). Now every device's copy is kept in step
//! by its session host (`session-host`, `session-link`) and the lock is the
//! host's (`sync`'s `Hold`: locked, what arrives waits and what's made
//! here stays here; unlocking hands both over). So "the song" and "the
//! live set" are two people's copies, and the device that locks is the
//! song's. The old hosted set kept a third copy, the set's own, on the
//! hosting device (`SetHost::add_relayed`), which took the peer's edit
//! while the song didn't; there's no set copy now (the host's copy is the
//! one the peer reaches), so that line is ported as the host holding the
//! peer's edit back.

use std::{net::SocketAddr, time::Duration};

use carrier::{Connection, Invite};
use effect_chains::old::{EffectId, FxAction, Slot};
use effect_chains::{BlockId, Owner};
use mixer::MixerAction;
use project::{Project as _, ProjectAction, ProjectState};
use session::{Author, DeviceId, DeviceKind, PersonId, Role, SessionHost as _};
use studio_assembly::{ProjectCopy, Relay, Traffic};
use studio_engine::{Me, SessionHost};
use sync::SyncAction;
use track::{Track, TrackAction, TrackId};

const VERB: TrackId = TrackId(1);

struct Room {
    relay: Relay,
    traffic: Traffic,
}

impl Room {
    fn new() -> Room {
        let traffic = Traffic::default();
        let relay = studio_assembly::host_counted(traffic.clone()).expect("a relay");
        assert!(relay.addr().ip().is_loopback());
        Room { relay, traffic }
    }

    fn addr(&self) -> SocketAddr {
        self.relay.addr()
    }

    fn settle(&self) {
        assert!(self.traffic.settle(Duration::from_secs(20)), "everything in flight arrived");
    }

    /// A person on their own device: their copy and their session host.
    fn person(&self, n: u64, name: &str) -> Person {
        let author = Author {
            person: PersonId(n),
            device: DeviceId(100 + n),
        };
        let copy = studio_assembly::copy(author.peer());
        let me = Me {
            author,
            name: name.into(),
            role: Role::Member,
            device: DeviceKind::Desktop,
        };
        let host = studio_engine::window_host(copy.shared.clone(), me, 0.0, studio_assembly::network());
        let carrier = studio_assembly::join_counted(self.addr(), author.peer(), self.traffic.clone()).expect("the relay takes a peer");
        host.attach(
            carrier,
            Connection::Joined {
                invite: Invite::loopback(self.addr().port()),
            },
        );
        Person { copy, host }
    }

    /// Every host takes in what arrived, until a round brings nothing.
    fn pump(&self, people: &[&Person]) {
        for _ in 0..64 {
            self.settle();
            let work: usize = people
                .iter()
                .map(|person| {
                    let arrived = person.host.receive(0.0);
                    arrived.frames + arrived.joined.len()
                })
                .sum();
            self.settle();
            if work == 0 {
                return;
            }
        }
        panic!("frames still arriving after 64 rounds");
    }
}

struct Person {
    copy: ProjectCopy,
    host: SessionHost,
}

impl Person {
    /// Run `actions` here and let the host send what they changed.
    fn edit(&self, actions: Vec<ProjectAction>) {
        self.copy.project.execute_all(actions).expect("the edit");
        self.host.announce();
    }

    fn state(&self) -> ProjectState {
        self.copy.project.state()
    }

    fn volume(&self) -> f64 {
        self.state().mixer.strip(VERB).gain
    }

    fn effects(&self) -> usize {
        self.state()
            .effects
            .chain(Owner::Track(VERB))
            .and_then(|chain| effect_chains::slots::slots_of(chain).ok())
            .map_or(0, |slots| slots.len())
    }

    fn track_name(&self) -> String {
        self.state().tracks.get(VERB).map(|track| track.name.clone()).unwrap_or_default()
    }
}

fn set_volume(gain: f64) -> Vec<ProjectAction> {
    vec![MixerAction::SetVolume { id: VERB.into(), gain }.into()]
}

/// Old `seeded()`: the song (a Verb track at 0.8 with ReaVerb, then made
/// louder, 0.9) in the first person's copy, and the second seeded from it.
fn seeded(room: &Room) -> (Person, Person) {
    let song = room.person(1, "Song");
    song.edit(
        [
            ProjectState::from_parts([Track::new(VERB, "Verb")], []).building_actions(),
            vec![
                FxAction::AddEffect {
                    chain: Owner::Track(VERB),
                    slot: Slot::new(BlockId(1), EffectId::new("vst:ReaVerb"), "ReaVerb"),
                    at: None,
                }
                .into(),
            ],
            set_volume(0.8),
        ]
        .concat(),
    );
    song.edit(set_volume(0.9));
    let live = room.person(2, "Live");
    room.pump(&[&song, &live]);
    assert_eq!(live.state(), song.state(), "seeded");
    (song, live)
}

/// The relay passes what either side writes, and while locked passes
/// nothing until it is unlocked.
#[test]
fn a_relay_keeps_both_in_step_and_holds_while_locked() {
    let room = Room::new();
    let (song, live) = seeded(&room);

    live.edit(set_volume(0.1));
    room.pump(&[&song, &live]);
    assert_eq!(song.volume(), 0.1);

    song.host.sync(SyncAction::Lock).expect("locks");
    song.edit(set_volume(0.2));
    room.pump(&[&song, &live]);
    assert_eq!(song.host.held(), (true, 1, 0), "held while locked");
    assert_eq!(live.volume(), 0.1, "held while locked");

    song.host.sync(SyncAction::Unlock).expect("unlocks");
    room.pump(&[&song, &live]);
    assert_eq!(live.volume(), 0.2);
    assert_eq!(song.host.held(), (false, 0, 0));
    assert_eq!(live.effects(), 1);
}

/// A set this device hosts holds a peer's edits back from the song while
/// the device is locked, and the song's edits back from the peer, then
/// passes both ways when it is unlocked: the song's edit reaching the peer.
#[test]
fn a_hosted_set_holds_both_ways_while_locked() {
    let room = Room::new();
    let (song, peer) = seeded(&room);
    song.host.sync(SyncAction::Lock).expect("locked");

    // Locked: the peer's edit reaches the device, not the song …
    peer.edit(set_volume(0.1));
    room.pump(&[&song, &peer]);
    // … and the song's edit stays here.
    song.edit(vec![
        TrackAction::RenameTrack {
            id: VERB,
            name: "Hall".into(),
        }
        .into(),
    ]);
    room.pump(&[&song, &peer]);
    assert_eq!(song.host.held(), (true, 1, 1), "one held each way");
    assert_eq!(song.volume(), 0.9, "the peer's edit held");
    assert_eq!(peer.track_name(), "Verb", "this device's edit held");

    // Unlocked: both ways, the song's edit reaching the peer.
    song.host.sync(SyncAction::Unlock).expect("unlocks");
    room.pump(&[&song, &peer]);
    assert_eq!(song.volume(), 0.1);
    assert_eq!(peer.track_name(), "Hall");
    assert_eq!(song.host.held(), (false, 0, 0));
    assert_eq!(peer.effects(), 1);
    assert_eq!(peer.state(), song.state());
}
