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
