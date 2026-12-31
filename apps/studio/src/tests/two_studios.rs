//! Two studios, as two processes would be (each its own engine, its own
//! people), sharing one project over the loopback carrier: a relay on
//! 127.0.0.1 at a free port, real sockets. They're two instances in one
//! test process, so the test can wait on what's in flight (bounded,
//! never a fixed sleep) and look inside both.

use super::common;

use std::{cell::RefCell, rc::Rc, sync::Arc, time::Duration};

use crate::{
    hub::Hub,
    studio::{Parts, Studio, Who},
};
use actions::Action;
use item::ItemId;
use midi_editor::MidiEditorAction;
use midi_item::{MidiItem, MidiItemAction, NewNote, Note, NoteId};
use project::{Project, ProjectState};
use session::{Author, DeviceId, DeviceKind, PersonId, Role};
use studio_engine::Engine;
use track::{Track, TrackAction, TrackId};

/// One studio process: its engine in the session, and one person.
struct Process {
    engine: Arc<Engine>,
    hub: Hub,
    person: Rc<RefCell<Studio>>,
}

impl Process {
    fn start(at: std::net::SocketAddr, traffic: &studio_assembly::Traffic, seed: u64, name: &str) -> Process {
        let engine = common::engine();
        let join = |peer: u64| studio_assembly::join_counted(at, peer, traffic.clone()).expect("the relay takes a peer");
        let engine_author = Author {
            person: PersonId(0),
            device: DeviceId(seed),
        };
        let invite = carrier::Invite(at.to_string());
        let hub = Hub::new(engine.clone(), join(engine_author.peer()), invite.clone());
        let author = Author {
            person: PersonId(seed + 1),
            device: DeviceId(seed + 100),
        };
        let copy = studio_assembly::copy(author.peer());
        let parts = Parts {
            project: copy.project,
            shared: copy.shared,
            carrier: join(author.peer()),
            invite,
            transport: engine.transport.clone(),
        };
        let who = Who {
            author,
            name: name.into(),
            role: Role::Member,
            device: DeviceKind::Desktop,
        };
        Process {
            engine,
            hub,
            person: Rc::new(RefCell::new(Studio::new(who, parts, 0.0))),
        }
    }

    /// One frame: take in what arrived, answer, say what the engine was told.
    fn frame(&mut self) -> usize {
        let hub = self.hub.receive(0.0);
        let person = self.person.borrow_mut().receive(0.0);
        hub.frames + hub.joined.len() + person.frames + person.joined.len()
    }
}

/// Frames for both until a round brings nothing, waiting on the sockets between.
fn run(processes: &mut [&mut Process], traffic: &studio_assembly::Traffic) {
    for _ in 0..64 {
        assert!(traffic.settle(Duration::from_secs(10)), "everything in flight arrived");
        let work: usize = processes.iter_mut().map(|process| process.frame()).sum();
        assert!(traffic.settle(Duration::from_secs(10)), "everything in flight arrived");
        if work == 0 {
            return;
        }
    }
    panic!("frames still arriving after 64 rounds");
}

#[test]
fn two_studios_share_one_project_over_loopback() {
    let traffic = studio_assembly::Traffic::default();
    let relay = studio_assembly::host_counted(traffic.clone()).expect("a relay");
    assert!(relay.addr().ip().is_loopback());

    // The first studio opens a project; the second joins with nothing.
    let mut first = Process::start(relay.addr(), &traffic, 1 << 20, "Cody");
    let song = ProjectState::from_parts([Track::new(TrackId(1), "Drums"), Track::new(TrackId(2), "Bass")], []);
    first.engine.project.execute_all(song.building_actions()).expect("the song builds");
    let mut second = Process::start(relay.addr(), &traffic, 2 << 20, "Carter");
    run(&mut [&mut first, &mut second], &traffic);
    assert_eq!(second.person.borrow().project(), song, "the joiner has the project");
    assert_eq!(second.engine.project.state(), song, "and its engine plays it");

    // An edit in one studio is in the other's window and engine.
    common::run(
        &first.person,
        TrackAction::RenameTrack {
            id: TrackId(2),
            name: "Bass DI".into(),
        },
    )
    .expect("a rename");
    common::run(
        &second.person,
        TrackAction::AddTrack {
            track: Track::new(TrackId(3), "Keys"),
        },
    )
    .expect("a track");
    run(&mut [&mut first, &mut second], &traffic);
    for process in [&first, &second] {
        let project = process.person.borrow().project();
        assert_eq!(project.tracks.get(TrackId(2)).expect("bass").name, "Bass DI");
        assert!(project.tracks.get(TrackId(3)).is_some());
        assert_eq!(process.engine.project.state(), project, "each engine plays what its windows show");
    }
    assert_eq!(first.person.borrow().others().len(), 1, "each sees the other person");
}

#[test]
fn two_people_have_two_items_open_each_with_their_own_in_front() {
    let traffic = studio_assembly::Traffic::default();
    let relay = studio_assembly::host_counted(traffic.clone()).expect("a relay");
    let mut first = Process::start(relay.addr(), &traffic, 1 << 20, "One");
    let (keys, bass) = (ItemId(1), ItemId(2));
    let song = ProjectState::from_parts(
        [Track::new(TrackId(1), "Keys"), Track::new(TrackId(2), "Bass")],
        [
            MidiItem::new().item(keys, TrackId(1), 0.0, 4.0),
            MidiItem::new().item(bass, TrackId(2), 0.0, 4.0),
        ],
    );
    first.engine.project.execute_all(song.building_actions()).expect("the song builds");
    let mut second = Process::start(relay.addr(), &traffic, 2 << 20, "Two");
    run(&mut [&mut first, &mut second], &traffic);

    // Both items in both editors, each person writing in their own.
    for (process, item, pitch) in [(&first, keys, 60), (&second, bass, 36)] {
        let front = MidiEditorAction::FocusMidiItem { item: Some(item) };
        common::run(&process.person, Action::MidiEditor(front)).expect("in front");
        let notes = vec![NewNote {
            id: NoteId(1),
            note: Note::new(0, 960, pitch, 100),
        }];
        common::run(&process.person, MidiItemAction::AddNotes { id: item, notes }).expect("a note");
    }
    run(&mut [&mut first, &mut second], &traffic);
    for (process, front) in [(&first, keys), (&second, bass)] {
        let person = process.person.borrow();
        assert_eq!(person.midi_view().items.focus, Some(front), "the other's choice moved nothing");
        let project = person.project();
        let pitch = |item| MidiItem::of(project.items.get(item).expect("the item")).expect("MIDI").notes[&NoteId(1)].pitch;
        assert_eq!((pitch(keys), pitch(bass)), (60, 36), "both notes are in both");
    }
}

// ── the songs change ────────────────────────────────────────────────────

/// A studio as it runs: its engine shares its session or joined another's,
/// and its window follows the engine from song to song.
pub(super) struct Running {
    pub(super) engine: Arc<Engine>,
    pub(super) hub: Hub,
    pub(super) person: Rc<RefCell<Studio>>,
    pub(super) now_ms: f64,
}

/// Where a studio's carriers come from, its engine's and its window's.
pub(super) type Lines = Arc<dyn carrier::Network>;

impl Running {
    /// `connect`s, sharing or joining, on `network`.
    fn start(network: &carrier_fake::FakeNetwork, person: u64, connect: carrier::ConnectionAction) -> Running {
        Running::on(Arc::new(network.clone()), common::engine(), person, connect)
    }

    /// The same for `engine`, its carriers from `lines`.
    pub(super) fn on(lines: Lines, engine: Arc<Engine>, person: u64, connect: carrier::ConnectionAction) -> Running {
        engine.set_session_network(lines.clone());
        run_on(&engine, connect);
        let invite = carrier::Invite::loopback(4100);
        let author = common::author(person);
        let join = {
            let invite = invite.clone();
            move |peer: u64| lines.connect(&invite, carrier::PeerId(peer)).expect("a carrier into the session")
        };
        let copy = studio_assembly::copy(author.peer());
        let parts = Parts {
            project: copy.project,
            shared: copy.shared,
            carrier: join(author.peer()),
            invite: invite.clone(),
            transport: engine.transport.clone(),
        };
        let who = Who {
            author,
            name: format!("Person {person}"),
            role: Role::Member,
            device: DeviceKind::Desktop,
        };
        let person = Rc::new(RefCell::new(Studio::new(who, parts, 0.0)));
        let mut hub = Hub::alone(engine.clone());
        hub.add_window(person.clone(), crate::hub::Reads::InPlace);
        hub.rejoin_with(Box::new(move |peer| Ok((join(peer), invite.clone()))));
        Running {
            engine,
            hub,
            person,
            now_ms: 0.0,
        }
    }

    /// One frame, as the window's: the engine followed, then what arrived.
    pub(super) fn frame(&mut self) -> usize {
        self.hub.follow(self.now_ms);
        let hub = self.hub.receive(self.now_ms);
        let person = self.person.borrow_mut().receive(self.now_ms);
        hub.frames + hub.joined.len() + person.frames + person.joined.len()
    }

    pub(super) fn heartbeat(&mut self) {
        self.hub.heartbeat(self.now_ms);
        self.person.borrow_mut().heartbeat(self.now_ms);
    }

    /// The person adds a track in their window.
    pub(super) fn add(&self, id: u64, name: &str) {
        common::run(
            &self.person,
            TrackAction::AddTrack {
                track: Track::new(TrackId(id), name),
            },
        )
        .expect("a track");
    }

    pub(super) fn tracks(&self) -> [Vec<String>; 2] {
        [self.person.borrow().project(), self.engine.project.state()]
            .map(|project| project.tracks.all().iter().map(|track| track.name.clone()).collect())
    }
}

pub(super) fn run_on(engine: &Engine, action: impl Into<actions::Action>) {
    engine
        .run(actions::Request {
            by: Author::LOCAL,
            action: action.into(),
        })
        .expect("the engine does it");
}

/// Frames for everyone until nothing arrives, then two heartbeats' worth.
pub(super) fn settle(studios: &mut [&mut Running]) {
    for _ in 0..3 {
        for round in 0.. {
            assert!(round < 64, "frames still arriving after 64 rounds");
            if studios.iter_mut().map(|studio| studio.frame()).sum::<usize>() == 0 {
                break;
            }
        }
        for studio in studios.iter_mut() {
            studio.heartbeat();
        }
    }
}

/// Saving a song for the first time gives it a folder, not another
/// document: the window keeps its copy and its undo. The same folder read
/// again is another document: the window follows, and an edit it had just
/// made is in the song.
#[test]
fn a_window_stays_through_a_first_save_and_follows_a_song_read_again() {
    let folder = tempfile::tempdir().expect("a folder");
    let song = folder.path().join("Song");
    let network = carrier_fake::FakeNetwork::new();
    let mut studio = Running::start(&network, 1, carrier::ConnectionAction::Share);
    settle(&mut [&mut studio]);
    studio.add(1, "Drums");
    settle(&mut [&mut studio]);
    run_on(
        &studio.engine,
        project_file::ProjectFileAction::SaveSession {
            to: Some(song.display().to_string()),
        },
    );
    settle(&mut [&mut studio]);
    assert!(!studio.hub.rejoined(), "the same song, saved");
    studio.add(2, "Bass");
    settle(&mut [&mut studio]);
    assert_eq!(studio.tracks()[1], ["Drums", "Bass"], "the window is still heard");

    studio.engine.open(&song).expect("opens again");
    studio.add(3, "Keys");
    settle(&mut [&mut studio]);
    assert!(studio.hub.rejoined(), "another document: followed");
    for tracks in studio.tracks() {
        assert_eq!(tracks, ["Drums", "Bass", "Keys"]);
    }

    // The same in a batch still open: what it holds is in the song too, and
    // the batch doesn't go on in the next.
    let begin = |name: &str| history::HistoryAction::BeginHistoryStep {
        name: name.into(),
        timeout_s: None,
    };
    common::run(&studio.person, begin("Batch")).expect("a step");
    studio.add(4, "Vocal");
    studio.engine.open(&song).expect("opens again");
    settle(&mut [&mut studio]);
    for tracks in studio.tracks() {
        assert_eq!(tracks, ["Drums", "Bass", "Keys", "Vocal"]);
    }
    common::run(&studio.person, begin("Another")).expect("no step is open in this song");
}

/// The host opens another song: the studio joined to it follows, window and
/// engine, and the edit its person made just before is in the song it was
/// made in, there when the host goes back.
#[test]
fn a_joined_studio_follows_the_host_to_another_song_and_loses_no_edit() {
    let folder = tempfile::tempdir().expect("a folder");
    let (a, b) = (folder.path().join("A"), folder.path().join("B"));
    let network = carrier_fake::FakeNetwork::new();
    let mut host = Running::start(&network, 1, carrier::ConnectionAction::Share);
    host.engine.new_session(&a).expect("a song");
    settle(&mut [&mut host]);
    host.add(1, "A1");
    settle(&mut [&mut host]);
    let mut guest = Running::start(
        &network,
        2,
        carrier::ConnectionAction::Connect {
            invite: carrier::Invite::loopback(4100),
        },
    );
    settle(&mut [&mut host, &mut guest]);
    for tracks in guest.tracks() {
        assert_eq!(tracks, ["A1"], "joined");
    }

    host.engine.new_session(&b).expect("another song");
    guest.add(2, "late");
    settle(&mut [&mut host, &mut guest]);
    host.add(1, "B1");
    settle(&mut [&mut host, &mut guest]);
    for tracks in host.tracks().into_iter().chain(guest.tracks()) {
        assert_eq!(tracks, ["B1"], "everyone is on the next song, alone in it");
    }
    guest.add(2, "B2");
    settle(&mut [&mut host, &mut guest]);
    assert_eq!(host.tracks()[1], ["B1", "B2"], "and the guest's edits reach it");

    host.engine.open(&a).expect("back");
    settle(&mut [&mut host, &mut guest]);
    for tracks in host.tracks().into_iter().chain(guest.tracks()) {
        assert_eq!(tracks, ["A1", "late"]);
    }
}
