//! The plan's check for recording: a take recorded in one studio appears in
//! the other's. Two studios as two processes would be (each its own engine
//! and person) over the loopback carrier, as `two_studios.rs` does; the
//! first's engine records with no sound card (its inputs hear its own
//! output, a known latency late).

mod common;

use std::{cell::RefCell, rc::Rc, sync::Arc, time::Duration};

use mixer::{Input, MixerAction};
use project::{Project, ProjectAction};
use recording::RecorderAction;
use session::{Author, DeviceId, DeviceKind, PersonId, Role};
use studio::{
    hub::Hub,
    studio::{Parts, Studio, Who},
};
use studio_engine::{Config, Engine, Output};
use track::{Track, TrackAction, TrackId};
use transport::{Transport, TransportAction};

struct Process {
    engine: Arc<Engine>,
    hub: Hub,
    person: Rc<RefCell<Studio>>,
}

impl Process {
    fn start(
        at: std::net::SocketAddr,
        traffic: &studio_assembly::Traffic,
        seed: u64,
        name: &str,
        folder: Option<&std::path::Path>,
    ) -> Process {
        let engine = studio_engine::start(Config {
            output: Output::Offline,
            loopback: Some(audio_device::Latency {
                input_frames: 100,
                output_frames: 300,
            }),
            ..Config::default()
        })
        .expect("an offline engine starts");
        // A song of its own, or none: an engine with a song open takes in no
        // other song (`41a308459`); one with none takes the song it joins.
        if let Some(folder) = folder {
            engine.new_session(folder).expect("a session");
        }
        engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
        let engine = Arc::new(engine);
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

    fn frame(&mut self) -> usize {
        let hub = self.hub.receive(0.0);
        let person = self.person.borrow_mut().receive(0.0);
        hub.frames + hub.joined.len() + person.frames + person.joined.len()
    }
}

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
fn a_take_recorded_in_one_studio_appears_in_the_other() {
    let traffic = studio_assembly::Traffic::default();
    let relay = studio_assembly::host_counted(traffic.clone()).expect("a relay");
    let here = tempfile::tempdir().unwrap();
    let mut first = Process::start(relay.addr(), &traffic, 1 << 20, "Cody", Some(here.path()));
    first
        .engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Mic"),
            }
            .into(),
            ProjectAction::Mixer(MixerAction::SetInput {
                id: TrackId(1),
                input: Some(Input::Audio { channel: 0 }),
            }),
            ProjectAction::Mixer(MixerAction::SetRecordArm {
                id: TrackId(1),
                armed: true,
            }),
        ])
        .expect("an armed track");
    let mut second = Process::start(relay.addr(), &traffic, 2 << 20, "Carter", None);
    run(&mut [&mut first, &mut second], &traffic);

    first
        .engine
        .run_recorder(RecorderAction::StartRecording, common::ENGINE)
        .expect("recording starts");
    first.engine.render_wav(24_000).expect("a second of it");
    first
        .engine
        .run_recorder(RecorderAction::StopRecording, common::ENGINE)
        .expect("and stops");
    // The engine's own edit goes out as the hub announces it (as it does
    // for an edit from the command line or MCP).
    first.hub.announce();
    run(&mut [&mut first, &mut second], &traffic);

    let take = first
        .engine
        .project
        .state()
        .items
        .on(TrackId(1))
        .next()
        .cloned()
        .expect("the take, here");
    for process in [&first, &second] {
        let project = process.person.borrow().project();
        assert_eq!(
            project.items.on(TrackId(1)).next(),
            Some(&take),
            "the take in {}'s window",
            process.person.borrow().who().name
        );
        assert_eq!(
            process.engine.project.state().items.on(TrackId(1)).next(),
            Some(&take),
            "and {}'s engine",
            process.person.borrow().who().name
        );
    }
}
