//! The plan's check for recording: a take recorded in one studio appears in
//! the other's. Two studios as two processes would be (each its own engine
//! and person) on one in-memory network (`carrier-fake`): what's sent is in
//! the receiver's inbox at once, so the test hands frames on until none is
//! left, never waiting on sockets or a clock (`two_studios.rs` covers the
//! real loopback carrier). The first's engine records with no sound card
//! (its inputs hear its own output, a known latency late). The second
//! joins the first's song: it opens no session of its own (a song of its
//! own is another document, whose frames the first's would drop, never
//! merge).

use super::common;

use std::{cell::RefCell, rc::Rc, sync::Arc};

use carrier_fake::FakeNetwork;

use crate::{
    hub::Hub,
    studio::{Parts, Studio, Who},
};
use mixer::{Input, MixerAction};
use project::{Project, ProjectAction};
use recording::RecorderAction;
use session::{Author, DeviceId, DeviceKind, PersonId, Role};
use studio_engine::{Config, Engine, Output};
use track::{Track, TrackAction, TrackId};
use transport::{Transport, TransportAction};

struct Process {
    engine: Arc<Engine>,
    hub: Hub,
    person: Rc<RefCell<Studio>>,
}

impl Process {
    fn start(network: &FakeNetwork, seed: u64, name: &str, folder: Option<&std::path::Path>) -> Process {
        let engine = crate::start_engine(Config {
            output: Output::Offline,
            loopback: Some(audio_device::Latency {
                input_frames: 100,
                output_frames: 300,
            }),
            ..Config::default()
        })
        .expect("an offline engine starts");
        if let Some(folder) = folder {
            engine.new_session(folder).expect("a session");
        }
        engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
        let engine = Arc::new(engine);
        let join = |peer: u64| -> carrier::CarrierRef { Arc::new(network.join(carrier::PeerId(peer))) };
        let engine_author = Author {
            person: PersonId(0),
            device: DeviceId(seed),
        };
        let invite = carrier::Invite("an in-process network".into());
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

/// Hand every frame on until nobody has anything left to take in.
fn run(processes: &mut [&mut Process]) {
    for _ in 0..64 {
        let work: usize = processes.iter_mut().map(|process| process.frame()).sum();
        if work == 0 {
            return;
        }
    }
    panic!("frames still arriving after 64 rounds");
}

#[test]
fn a_take_recorded_in_one_studio_appears_in_the_other() {
    let network = FakeNetwork::new();
    let here = tempfile::tempdir().unwrap();
    let mut first = Process::start(&network, 1 << 20, "Cody", Some(here.path()));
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
                port: None,
            }),
            ProjectAction::Mixer(MixerAction::SetRecordArm {
                id: TrackId(1),
                armed: true,
            }),
        ])
        .expect("an armed track");
    let mut second = Process::start(&network, 2 << 20, "Carter", None);
    run(&mut [&mut first, &mut second]);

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
    run(&mut [&mut first, &mut second]);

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
            "and engine"
        );
    }
}
