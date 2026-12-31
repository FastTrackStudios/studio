//! Copies of a project that edit at random over a network that misbehaves on
//! purpose: loses, repeats, delays (so reorders), splits in two, and has
//! copies leave, come back and join late. At the end every copy is the same,
//! with everything anyone did in it. Time is a number and all chance is the
//! seed's: `SEED=<n>` repeats a case, `ITERATIONS=<n>` tries more.

use std::sync::Arc;

use carrier::{Carrier as _, PeerId, SMALLEST_MAX_MESSAGE};
use carrier_fake::{FakeNetwork, Faults};
use deterministic::{Rng, Seed};
use item::{Item, ItemAction, ItemId};
use mixer::{MixerAction, StripId};
use project::{ProjectAction, ProjectState};
use session_link::link::Link;
use sync::{SharedDocument, Version};
use track::{Track, TrackAction, TrackId};

use crate::ProjectDocument;

/// A frame of the simulation.
const FRAME_MS: u64 = 50;
/// How often each copy says what it has, as the app's do.
const HEARTBEAT_MS: u64 = 2_000;

struct Copy {
    peer: u64,
    document: Arc<ProjectDocument>,
    /// None while it's away.
    link: Option<Link>,
}

impl Copy {
    fn state(&self) -> ProjectState {
        ProjectDocument::state(&self.document)
    }
}

/// Whether each has all of the other. (Their versions' bytes needn't be the
/// same: a version names its authors in no order.)
fn is_same(one: &ProjectDocument, other: &ProjectDocument) -> bool {
    one.includes(&SharedDocument::version(other).0) && other.includes(&SharedDocument::version(one).0)
}

struct Room {
    network: FakeNetwork,
    copies: Vec<Copy>,
    rng: Rng,
    now_ms: u64,
    /// The next thing made has this number: every one another.
    next: u64,
    /// Links made, each a peer of its own.
    joined: u64,
}

impl Room {
    fn new(faults: Faults, seed: Seed, copies: u64) -> Room {
        let mut room = Room {
            network: FakeNetwork::faulty(faults, seed.0),
            copies: Vec::new(),
            rng: seed.rng(),
            now_ms: 0,
            next: 100,
            joined: 0,
        };
        room.joins();
        let song = ProjectState::from_parts([Track::new(TrackId(1), "One"), Track::new(TrackId(2), "Two")], []);
        room.run(0, &song.building_actions()).expect("the song");
        for _ in 1..copies {
            room.joins();
        }
        room.settles();
        room
    }

    /// Somebody new, with nothing.
    fn joins(&mut self) -> usize {
        let peer = self.copies.len() as u64 + 1;
        self.copies.push(Copy {
            peer,
            document: Arc::new(ProjectDocument::new(peer)),
            link: None,
        });
        self.returns(self.copies.len() - 1);
        self.copies.len() - 1
    }

    fn returns(&mut self, who: usize) {
        self.joined += 1;
        let copy = &mut self.copies[who];
        // A line is a peer of its own, as in the app.
        let carrier = self.network.join(PeerId(copy.peer | self.joined << 16));
        let mut link = Link::new(copy.document.clone(), Arc::new(carrier));
        link.say_version();
        copy.link = Some(link);
    }

    fn leaves(&mut self, who: usize) {
        self.copies[who].link = None;
    }

    fn peer(&self, who: usize) -> PeerId {
        self.copies[who].link.as_ref().expect("it's there").carrier.me()
    }

    fn run(&mut self, who: usize, actions: &[ProjectAction]) -> Result<(), project::ProjectError> {
        let copy = &mut self.copies[who];
        let before = SharedDocument::version(&*copy.document);
        ProjectDocument::execute_all(&copy.document, actions)?;
        if let Some(link) = &mut copy.link {
            link.send_since(before);
        }
        Ok(())
    }

    /// One edit of `who`'s, as anyone makes them.
    fn edits(&mut self, who: usize) {
        let state = self.copies[who].state();
        let tracks: Vec<TrackId> = state.tracks.all().iter().map(|track| track.id).collect();
        let items: Vec<ItemId> = state.items.all().iter().map(|item| item.id).collect();
        if tracks.is_empty() {
            return;
        }
        let track = tracks[self.rng.below(tracks.len() as u64) as usize];
        let number = self.next;
        self.next += 1;
        let action: ProjectAction = match self.rng.below(8) {
            0 | 1 => TrackAction::AddTrack {
                track: Track::new(TrackId(number), format!("Track {number}")),
            }
            .into(),
            2 if tracks.len() > 2 && number.is_multiple_of(2) => TrackAction::RemoveTrack { id: track }.into(),
            3 | 4 => ItemAction::AddItem {
                item: Item::new(ItemId(number), track, "midi", self.rng.below(32) as f64, 4.0),
            }
            .into(),
            5 if !items.is_empty() => ItemAction::MoveItem {
                id: items[self.rng.below(items.len() as u64) as usize],
                track,
                position: self.rng.below(32) as f64,
            }
            .into(),
            6 => TrackAction::RenameTrack {
                id: track,
                name: format!("Name {number}"),
            }
            .into(),
            _ => MixerAction::SetVolume {
                id: StripId::Track(track),
                gain: self.rng.below(100) as f64 / 100.0,
            }
            .into(),
        };
        // One that's refused (a folder with something in it) is no edit.
        let _: Result<(), _> = self.run(who, std::slice::from_ref(&action));
    }

    /// A frame of the clock: everyone takes in what came, and says now and
    /// then what they have.
    fn frame(&mut self) {
        self.network.step(FRAME_MS);
        self.now_ms += FRAME_MS;
        for copy in &mut self.copies {
            let Some(link) = &mut copy.link else { continue };
            link.take_in();
            if (self.now_ms + copy.peer * 100).is_multiple_of(HEARTBEAT_MS) {
                link.say_version();
            }
        }
    }

    /// `ms` in which somebody edits every quarter of a second.
    fn works(&mut self, ms: u64) {
        for frame in 0..ms / FRAME_MS {
            if frame % 5 == 0 {
                let who = self.rng.below(self.copies.len() as u64) as usize;
                self.edits(who);
            }
            self.frame();
        }
    }

    /// Whether every copy has all that every other has.
    fn is_agreed(&self) -> bool {
        self.copies.windows(2).all(|two| is_same(&two[0].document, &two[1].document))
    }

    /// Everyone there, and time until all have the same.
    fn settles(&mut self) {
        for frame in 0.. {
            assert!(frame < 1_200, "nothing to agree on is left within a minute");
            self.frame();
            if self.is_agreed() {
                break;
            }
        }
        let first = self.copies[0].state();
        for copy in &self.copies {
            // One history, so nothing anyone did is missing in any.
            assert_eq!(copy.state(), first, "copy {}", copy.peer);
        }
        let mut ids: Vec<_> = first.tracks.all().iter().map(|track| track.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), first.tracks.len(), "no track is there twice");
    }
}

deterministic::test! {
    iterations = 4;
    fn one_message_in_five_is_lost(seed) {
        let mut room = Room::new(Faults { lose_one_in: 5, ..Faults::default() }, seed, 4);
        room.works(10_000);
        room.settles();
        assert!(room.network.lost() > 0);
    }
}

deterministic::test! {
    iterations = 4;
    fn every_message_comes_twice(seed) {
        let mut room = Room::new(Faults { twice_one_in: 1, ..Faults::default() }, seed, 4);
        room.works(10_000);
        room.settles();
    }
}

deterministic::test! {
    iterations = 4;
    fn messages_overtake_each_other_within_two_seconds(seed) {
        let mut room = Room::new(Faults { delay_ms: (0, 2_000), ..Faults::default() }, seed, 4);
        room.works(10_000);
        room.settles();
    }
}

deterministic::test! {
    iterations = 4;
    fn two_halves_apart_come_together(seed) {
        let mut room = Room::new(Faults { delay_ms: (5, 80), ..Faults::default() }, seed, 4);
        let peers: Vec<PeerId> = (0..4).map(|who| room.peer(who)).collect();
        room.network.partition(&peers[..2], &peers[2..]);
        room.works(10_000);
        assert!(!room.is_agreed(), "they really were apart");
        room.network.heal_all();
        room.settles();
    }
}

deterministic::test! {
    iterations = 4;
    fn one_away_for_a_minute_edits_and_comes_back(seed) {
        let mut room = Room::new(Faults { lose_one_in: 10, delay_ms: (5, 80), ..Faults::default() }, seed, 3);
        room.leaves(2);
        room.works(60_000);
        room.returns(2);
        room.settles();
    }
}

deterministic::test! {
    iterations = 4;
    fn a_latecomer_gets_everything(seed) {
        let mut room = Room::new(Faults { lose_one_in: 5, delay_ms: (5, 200), ..Faults::default() }, seed, 3);
        room.works(10_000);
        room.joins();
        room.works(2_000);
        room.settles();
    }
}

deterministic::test! {
    iterations = 4;
    fn a_latecomer_during_a_partition_gets_both_halves(seed) {
        let mut room = Room::new(Faults { delay_ms: (5, 80), ..Faults::default() }, seed, 4);
        let peers: Vec<PeerId> = (0..4).map(|who| room.peer(who)).collect();
        room.network.partition(&peers[..2], &peers[2..]);
        room.works(5_000);
        let late = room.joins();
        room.network.partition(&[room.peer(late)], &peers[2..]);
        room.works(5_000);
        room.network.heal_all();
        room.settles();
    }
}

deterministic::test! {
    iterations = 4;
    fn whoever_began_leaves_and_returns(seed) {
        let mut room = Room::new(Faults { lose_one_in: 10, ..Faults::default() }, seed, 3);
        room.leaves(0);
        room.works(10_000);
        room.returns(0);
        room.settles();
    }
}

deterministic::test! {
    iterations = 24;
    /// Two to eight copies, and every fault at its own time.
    fn whatever_goes_wrong_they_agree_in_the_end(seed) {
        let mut rng = seed.rng();
        let copies = 2 + rng.below(7);
        let faults = Faults {
            lose_one_in: [0, 3, 8][rng.below(3) as usize],
            twice_one_in: [0, 2, 6][rng.below(3) as usize],
            delay_ms: (0, rng.below(1_500)),
        };
        let mut room = Room::new(faults, seed, copies);
        for _ in 0..12 {
            let who = rng.below(room.copies.len() as u64) as usize;
            match (rng.below(5), room.copies[who].link.is_some()) {
                (0, true) => room.leaves(who),
                (0 | 1, false) => room.returns(who),
                (1, true) => room.network.cut(room.peer(who)),
                (2, _) => room.network.heal_all(),
                (3, _) if room.copies.len() < 8 => _ = room.joins(),
                _ => {}
            }
            room.works(rng.below(3_000));
        }
        room.network.heal_all();
        for who in 0..room.copies.len() {
            if room.copies[who].link.is_none() {
                room.returns(who);
            }
        }
        room.settles();
    }
}
/// A song longer than a carrier takes at once, over a line that loses: it
/// comes in parts, and those that are lost are sent again.
#[test]
fn a_long_song_gets_through_a_line_that_loses() {
    let network = FakeNetwork::faulty(
        Faults {
            lose_one_in: 2,
            delay_ms: (5, 200),
            ..Faults::default()
        },
        3,
    );
    let copy = |peer: u64| {
        let document = Arc::new(ProjectDocument::new(peer));
        (Link::new(document.clone(), Arc::new(network.join(PeerId(peer)))), document)
    };
    let ((mut home, song), (mut late, copy)) = (copy(1), copy(2));
    // Letters that don't pack: names as long as that are what's quick to make.
    let mut rng = Seed(9).rng();
    let track = |n: u64, rng: &mut Rng| {
        let name: String = (0..50_000).map(|_| format!("{:016x}", rng.below(u64::MAX))).collect();
        ProjectAction::from(TrackAction::AddTrack {
            track: Track::new(TrackId(n), name),
        })
    };
    let tracks: Vec<ProjectAction> = (1..=30).map(|n| track(n, &mut rng)).collect();
    song.execute_all(&tracks).expect("the song");
    let all = song.updates_since(Version::NOTHING).unwrap().unwrap().0.len();
    assert!(all > SMALLEST_MAX_MESSAGE, "{all} bytes go at once");
    for frame in 0.. {
        assert!(frame < 2_400, "it's there within two minutes");
        network.step(FRAME_MS);
        if frame % 40 == 0 {
            home.say_version();
            late.say_version();
        }
        home.take_in();
        late.take_in();
        if is_same(&copy, &song) {
            break;
        }
    }
    assert!(copy.state() == song.state());
    assert!(network.lost() > 0);
}

/// `just soak-sync`: sixteen copies for an hour of their time.
#[test]
#[ignore = "a soak: 40 minutes (just soak-sync)"]
fn an_hour_of_sixteen_copies() {
    let faults = Faults {
        lose_one_in: 10,
        twice_one_in: 10,
        delay_ms: (5, 400),
    };
    let mut room = Room::new(faults, Seed(1), 16);
    for minute in 0..60 {
        let who = minute as usize % 16;
        room.leaves(who);
        room.works(30_000);
        room.returns(who);
        room.works(30_000);
    }
    room.settles();
    eprintln!(
        "soak: {} messages lost, {} edits, {} tracks",
        room.network.lost(),
        room.next - 100,
        room.copies[0].state().tracks.len()
    );
}
