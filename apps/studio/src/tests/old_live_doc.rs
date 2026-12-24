//! Old Studio's live document, ported to the rewrite's session over the
//! loopback carrier: `6985ad98f crates/studio-core/session/live-doc/tests/sync.rs`
//! (six of its seven tests; the seventh, a shallow host, is
//! `project-document`'s `tests/old_live_doc.rs`, where a shallow copy can
//! be made) and two of `src/presence.rs`'s eight (two people seeing each
//! other, and the state throttle's flush; the rest are `session-link`'s and
//! `session`'s `tests/old_live_doc.rs`).
//!
//! Everyone is in this one process, on a loopback relay (127.0.0.1, a free
//! port, real sockets): no network, and no sleeps. What's in flight is
//! counted ([`studio_assembly::Traffic`]) and waited on, bounded.
//!
//! What changed in the meaning:
//!
//! - Old `DocSyncHost` served a document and `SyncedDoc` kept a replica of
//!   it in step (a host and its joiners, `Attached`, `Update` and `Part`
//!   frames). Now every copy is equal: each is a
//!   [`session_link::link::Link`] on a carrier, saying what it has
//!   (`say_version`) and answering what another lacks (`take_in`). "The
//!   host" is the copy that had the song first. A song's title is a
//!   track's name.
//! - Old presence was a Loro `EphemeralStore` per document
//!   (`DocPresence`), keys per person, read as a `Roster`. Now it's the
//!   session's: each device's [`session_host`] sends its person's presence
//!   as session frames, and everyone's `Session` holds everyone, this
//!   person too (so "the others" is the session less oneself).
//!
//! **Not built** (parity walk row 78; ignored, each says what): splitting
//! an update larger than one carrier message into parts (old `MAX_FRAME`,
//! 16 MiB, parts completed by the next frame: today `Link::send` hands the
//! carrier the whole update, the loopback carrier refuses anything over
//! 8 MiB, and the refusal is logged and dropped, so a big seed never
//! arrives); one host serving several documents by id (a set's songs);
//! the session's shared clock (a peer's estimate of the host's); and the
//! presence throttle.

use std::{net::SocketAddr, time::Duration};

use carrier::{Connection, Invite};
use marker::{MarkId, Marker, MarkerAction};
use project::{Project as _, ProjectAction, ProjectState};
use session::{Author, DeviceId, DeviceKind, PersonId, Pointer, Presence, Role, SessionAction, SessionHost as _};
use session_link::link::Link;
use studio_assembly::{ProjectCopy, Relay, Traffic};
use studio_engine::{Me, SessionHost};
use sync::{SharedDocument as _, Version};
use timeline::Tool;
use track::{Track, TrackAction, TrackId};

const SONG: TrackId = TrackId(1);

/// A session's meeting place, and what's in flight on it.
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

    /// A copy of the project on the carrier as `peer`, on the relay (its
    /// hello taken in) before it's handed back: a word sent before the
    /// relay knows a peer reaches nobody (a joiner left unseeded, 1 run in
    /// 5).
    fn copy(&self, peer: u64) -> Copy {
        let copy = studio_assembly::copy(peer);
        let carrier = studio_assembly::join_counted(self.addr(), peer, self.traffic.clone()).expect("the relay takes a peer");
        self.settle();
        Copy {
            link: Link::new(copy.shared.clone(), carrier),
            copy,
        }
    }

    /// Everyone takes in what arrived, until a round brings nothing.
    fn pump(&self, copies: &mut [&mut Copy]) {
        for _ in 0..64 {
            self.settle();
            let work: usize = copies
                .iter_mut()
                .map(|copy| {
                    let arrived = copy.link.take_in();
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
        Person { author, _copy: copy, host }
    }

    /// Every host takes in what arrived, until a round brings nothing.
    fn pump_hosts(&self, people: &[&Person], now_ms: f64) {
        for _ in 0..64 {
            self.settle();
            let work: usize = people
                .iter()
                .map(|person| {
                    let arrived = person.host.receive(now_ms);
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

/// A copy of the project and its link to the others.
struct Copy {
    copy: ProjectCopy,
    link: Link,
}

impl Copy {
    /// Run `actions` here and send everyone what they changed.
    fn edit(&mut self, actions: Vec<ProjectAction>) {
        let before = self.copy.shared.version();
        self.copy.project.execute_all(actions).expect("the edit");
        self.link.send_since(before);
    }

    fn state(&self) -> ProjectState {
        self.copy.project.state()
    }

    fn title(&self) -> Option<String> {
        self.state().tracks.get(SONG).map(|track| track.name.clone())
    }
}

struct Person {
    author: Author,
    /// Their copy of the project (the host holds it too).
    _copy: ProjectCopy,
    host: SessionHost,
}

impl Person {
    fn presence(&self, presence: Presence, now_ms: f64) {
        self.host.set_presence(presence, now_ms);
    }

    /// Everyone else here, by name, as this person's session has them.
    fn others(&self) -> Vec<String> {
        let session = self.host.session();
        session
            .people()
            .iter()
            .filter(|person| person.id != self.author.person)
            .map(|person| person.name.clone())
            .collect()
    }

    /// What `other` is doing, as this person's session has it.
    fn sees(&self, other: Author) -> Option<Presence> {
        self.host.session().device(other).map(|device| device.presence.clone())
    }
}

fn song(title: &str) -> Vec<ProjectAction> {
    ProjectState::from_parts([Track::new(SONG, title)], []).building_actions()
}

fn rename(title: &str) -> Vec<ProjectAction> {
    vec![
        TrackAction::RenameTrack {
            id: SONG,
            name: title.into(),
        }
        .into(),
    ]
}

/// Twenty markers with a 1 MiB name each, made of letters that don't
/// compress: a song of 20 MiB, more than the carrier's 8 MiB message.
fn big_song() -> Vec<ProjectAction> {
    let mut seed = 0x5EED_u64;
    let mut letters = |n: usize| -> String {
        (0..n)
            .map(|_| {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                char::from(b'a' + (seed >> 59) as u8 % 26)
            })
            .collect()
    };
    let mut actions = song("Long song");
    for n in 0..20 {
        actions.push(
            MarkerAction::AddMarker {
                marker: Marker::new(MarkId(n + 1), n as f64, letters(1 << 20)),
            }
            .into(),
        );
    }
    actions
}

#[test]
fn two_joiners_and_the_host_end_up_with_one_doc() {
    let room = Room::new();
    let mut host = room.copy(1);
    host.copy.project.execute_all(song("Before")).expect("the song");
    let (mut a, mut b) = (room.copy(2), room.copy(3));
    a.link.say_version();
    b.link.say_version();
    room.pump(&mut [&mut host, &mut a, &mut b]);
    assert_eq!(
        (a.title().as_deref(), b.title().as_deref()),
        (Some("Before"), Some("Before")),
        "both joiners are seeded"
    );

    a.edit(rename("From A"));
    room.pump(&mut [&mut host, &mut a, &mut b]);
    assert_eq!(
        (b.title().as_deref(), host.title().as_deref()),
        (Some("From A"), Some("From A")),
        "A's edit reaches B and the host"
    );

    host.edit(vec![
        MarkerAction::AddMarker {
            marker: Marker::new(MarkId(1), 0.0, "key: E"),
        }
        .into(),
    ]);
    room.pump(&mut [&mut host, &mut a, &mut b]);
    for joiner in [&a, &b] {
        assert_eq!(joiner.state().marks.markers().len(), 1, "the host's own edit reaches both");
    }
    assert_eq!(a.state(), host.state());
    assert_eq!(b.state(), host.state());
}

/// Old: a host whose frames are a fifth of its seed sends it in pieces
/// ahead of the attach; the joiner has every note, the same document, and
/// is shallow (seeded with the state, not the history). Here the seed is
/// over the carrier's largest message instead (there's no frame size to
/// set), and "shallow" isn't asserted: a newcomer is now answered with the
/// updates it lacks, history and all, and a copy doesn't say whether it's
/// shallow.
#[test]
#[ignore = "not built: an update larger than one carrier message (8 MiB) sent in parts and taken in whole; today it is refused by the carrier and dropped"]
fn a_seed_over_a_frame_comes_in_pieces_and_imports_whole() {
    let room = Room::new();
    let mut host = room.copy(1);
    host.copy.project.execute_all(big_song()).expect("the song");
    let seed = host
        .copy
        .shared
        .updates_since(Version::NOTHING)
        .expect("a version")
        .expect("the seed");
    assert!(
        seed.0.len() > loopback_carrier_max(),
        "the seed is {} bytes, over one message",
        seed.0.len()
    );
    let mut joiner = room.copy(2);
    joiner.link.say_version();
    room.pump(&mut [&mut host, &mut joiner]);
    assert_eq!(joiner.state().marks.markers().len(), 20, "the joiner has every marker");
    assert_eq!(joiner.state(), host.state());
}

/// The loopback carrier's largest message (the carrier contract's smallest).
fn loopback_carrier_max() -> usize {
    carrier::SMALLEST_MAX_MESSAGE
}

#[test]
fn a_replica_that_edited_while_away_sends_it_on_reconnect() {
    let room = Room::new();
    let mut host = room.copy(1);
    host.copy.project.execute_all(song("Start")).expect("the song");
    let mut replica = room.copy(2);
    replica.link.say_version();
    room.pump(&mut [&mut host, &mut replica]);
    assert_eq!(replica.title().as_deref(), Some("Start"), "seeded");

    // Away: the carrier dropped, an edit the host has not seen, and a new
    // link over the same copy (what was being sent did not survive), as
    // after a restart.
    let Copy { copy, link } = replica;
    drop(link);
    room.settle();
    copy.project.execute_all(rename("Offline")).expect("an edit while away");
    let carrier = studio_assembly::join_counted(room.addr(), 3, room.traffic.clone()).expect("back");
    let mut again = Copy {
        link: Link::new(copy.shared.clone(), carrier),
        copy,
    };
    // Back on the relay (its hello taken in) before anyone speaks to it.
    room.settle();
    // Each says what it has; whoever has more answers.
    again.link.say_version();
    host.link.say_version();
    room.pump(&mut [&mut host, &mut again]);
    assert_eq!(host.title().as_deref(), Some("Offline"), "the offline edit reaches the host");
}

/// Old: `Hosts` (a set's) serves each song's document under its id (a
/// UUID): a joiner of `DOC` gets "Set opener", and an id it doesn't have
/// is an empty document. Today a session is one project on one carrier;
/// nothing serves several documents by id (parity walk row 78: "Set host:
/// a document per song plus one presence").
#[test]
#[ignore = "not built: one host serving several documents by id (a set's songs), an unknown id an empty document"]
fn hosts_serve_each_doc_under_its_id_and_an_unknown_one_empty() {
    unimplemented!("a set host: add(id, document), a joiner of an id gets that document, an unknown id an empty one");
}

/// Old: two peers on a presence host whose clock reads 1e9 ms; each sets
/// `<name>/state`; each sees both; a peer estimates the host's clock to
/// within 1e6 ms; a key one withdraws (`bo/state`) goes from everyone and
/// from the host. Here each person's presence goes to the other, and one
/// leaving is gone from the other; the clock has nothing to read yet, so
/// the body stops there (moved last: the old asserted it before the
/// withdrawal).
#[test]
#[ignore = "not built: the session's shared clock (a peer's estimate of the host's clock, what a playhead is stamped in)"]
fn presence_goes_both_ways_and_a_peer_reads_the_hosts_clock() {
    let room = Room::new();
    let ada = room.person(1, "ada");
    let bo = room.person(2, "bo");
    room.pump_hosts(&[&ada, &bo], 0.0);
    let cursor = |at: f64| {
        let mut presence = Presence::default();
        presence.timeline.edit_cursor = at;
        presence
    };
    ada.presence(cursor(1.0), 10.0);
    bo.presence(cursor(2.0), 10.0);
    room.pump_hosts(&[&ada, &bo], 10.0);
    assert_eq!(ada.sees(bo.author), Some(cursor(2.0)), "each sees the other");
    assert_eq!(bo.sees(ada.author), Some(cursor(1.0)), "each sees the other");

    bo.host.act(bo.author, SessionAction::Leave).expect("bo leaves");
    room.pump_hosts(&[&ada, &bo], 20.0);
    assert_eq!(ada.others(), Vec::<String>::new(), "a withdrawn presence goes everywhere");

    unimplemented!("a peer's estimate of the host's clock: within 1e6 ms of 1e9");
}

/// Old: the set's document is empty and a second joiner is attached; a
/// peer's song (2,000 notes, folded shallow) seeds it up the peer's own
/// connection in 512-byte pieces, and the host and the other joiner get
/// all of it. Here the song is over the carrier's largest message (there's
/// no frame size to set), and not shallow (a shallow copy isn't made in
/// the app; `project-document`'s `tests/old_live_doc.rs` has the shallow
/// case).
#[test]
#[ignore = "not built: an update larger than one carrier message (8 MiB) sent in parts and taken in whole; today it is refused by the carrier and dropped"]
fn a_peer_seeds_an_empty_set_with_its_song_in_pieces_both_ways() {
    let room = Room::new();
    let mut host = room.copy(1);
    let mut other = room.copy(2);
    other.link.say_version();
    room.pump(&mut [&mut host, &mut other]);

    let mut peer = room.copy(3);
    peer.copy.project.execute_all(big_song()).expect("the peer's song");
    peer.link.send_since(Version::NOTHING);
    room.pump(&mut [&mut host, &mut other, &mut peer]);
    assert_eq!(host.state().marks.markers().len(), 20, "the host has the song");
    assert_eq!(other.state(), peer.state(), "the other joiner has the song");
}

fn arrangement_pointer(seconds: f64, track: TrackId) -> Pointer {
    Pointer {
        seconds,
        track: Some(track),
        tool: Tool::Pointer,
        down: 0.5,
    }
}

/// Old: Ann points at 3 s on Kick in the arrangement and selects Kick; Bob
/// points in the chart. Bob's roster has Ann, not himself; her pointer is
/// drawn in his arrangement at her time and track, in her colour, and her
/// selection is washed there. Ann draws no pointer of Bob's in her
/// arrangement (his is in the chart). Bob leaves: gone from Ann's roster.
/// Now a pointer is in the arrangement's units or none, so Bob's "in the
/// chart" is no pointer here; drawing in pixels is the view's.
#[test]
fn here_and_a_roster_see_each_other() {
    let room = Room::new();
    let ann = room.person(1, "Ann");
    let bob = room.person(2, "Bob");
    room.pump_hosts(&[&ann, &bob], 0.0);

    let mut hers = Presence {
        pointer: Some(arrangement_pointer(3.0, TrackId(1))),
        ..Presence::default()
    };
    hers.timeline.tracks = vec![TrackId(1)];
    ann.presence(hers.clone(), 0.0);
    bob.presence(Presence::default(), 0.0);
    room.pump_hosts(&[&ann, &bob], 0.0);

    assert_eq!(bob.others(), ["Ann"], "Bob sees Ann, not himself");
    let seen = bob.sees(ann.author).expect("Ann's presence");
    assert_eq!(seen.pointer, Some(arrangement_pointer(3.0, TrackId(1))), "at her time and track");
    assert_eq!(seen.timeline.tracks, [TrackId(1)], "her selection is washed in the arrangement");
    let session = bob.host.session();
    let her = session.person(ann.author.person).expect("Ann");
    // In her colour: by her place among the people here (`Session::hue_of`;
    // it was her id modulo 360, 1, which put person 361 in the same colour),
    // and the same on her own screen.
    assert_eq!(her.name, "Ann");
    assert_eq!(
        session.hue_of(her.id),
        ann.host.session().hue_of(her.id),
        "her colour, the same on every screen"
    );
    assert_ne!(session.hue_of(her.id), session.hue_of(bob.author.person), "not Bob's");

    assert_eq!(
        ann.sees(bob.author).expect("Bob").pointer,
        None,
        "no pointer of Bob's in her arrangement"
    );

    bob.host.act(bob.author, SessionAction::Leave).expect("Bob leaves");
    room.pump_hosts(&[&ann, &bob], 600.0);
    assert!(ann.others().is_empty(), "Bob is gone from Ann's roster");
}

/// Old: Ann's state changes twice inside the 150 ms throttle (`looking_at`
/// "a" at 0, "b" at 10 ms); what went out is "a"; after `flush` at 151 ms
/// it's "b". Here the change is her edit cursor, and what went out is
/// what Bob sees.
#[test]
#[ignore = "not built: a presence throttle (a state at most every 150 ms, the last held and sent on flush); today every set_presence goes out at once"]
fn a_state_change_inside_the_throttle_goes_out_on_flush() {
    let room = Room::new();
    let ann = room.person(1, "Ann");
    let bob = room.person(2, "Bob");
    room.pump_hosts(&[&ann, &bob], 0.0);
    let cursor = |at: f64| {
        let mut presence = Presence::default();
        presence.timeline.edit_cursor = at;
        presence
    };
    ann.presence(cursor(1.0), 0.0);
    ann.presence(cursor(2.0), 10.0);
    room.pump_hosts(&[&ann, &bob], 10.0);
    assert_eq!(
        bob.sees(ann.author).map(|p| p.timeline.edit_cursor),
        Some(1.0),
        "the second is held"
    );
    unimplemented!("flush at 151 ms: Bob then sees 2.0");
}
