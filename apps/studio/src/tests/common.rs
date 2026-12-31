//! What every test of the app stands on: an offline engine, the engine in
//! the session (the hub), and people's Studios, all on one in-process
//! network. Nothing sleeps and nothing touches a network: time is a number
//! the test moves, and "pumping" hands every frame on until none is left.

#![allow(dead_code)]

use std::{cell::RefCell, rc::Rc, sync::Arc};

use crate::{
    hub::Hub,
    screen::{App, Platform, Screen},
    studio::{Parts, Studio, Who},
};
use actions::{Action, Request};
use dioxus::prelude::*;
use session::{Author, DeviceId, DeviceKind, PersonId, Role};
use studio_engine::{Config, Engine, Output};
use transport::{Transport, TransportAction};

/// Whoever the engine is in the session.
pub const ENGINE: Author = Author {
    person: PersonId(0),
    device: DeviceId(1),
};

/// An engine rendering offline, with the metronome off.
pub fn engine() -> Arc<Engine> {
    let engine = crate::start_engine(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .expect("an offline engine starts");
    engine
        .transport
        .execute(TransportAction::SetMetronome { on: false })
        .expect("the metronome turns off");
    Arc::new(engine)
}

/// A person on their own device.
pub fn author(person: u64) -> Author {
    Author {
        person: PersonId(person),
        device: DeviceId(100 + person),
    }
}

/// The network a room's copies talk over.
pub enum Net {
    /// The app's own carrier: a relay on 127.0.0.1, with what's in flight
    /// counted so a test can wait for it.
    Loopback {
        relay: studio_assembly::Relay,
        traffic: studio_assembly::Traffic,
    },
    /// The in-memory fake, which can lose a share of what's sent.
    Lossy(carrier_fake::FakeNetwork),
}

impl Net {
    /// Where the session is, as an invite.
    fn invite(&self) -> carrier::Invite {
        match self {
            Net::Loopback { relay, .. } => carrier::Invite(relay.addr().to_string()),
            Net::Lossy(_) => carrier::Invite("an in-process network".into()),
        }
    }

    fn carrier(&self, peer: u64) -> carrier::CarrierRef {
        match self {
            Net::Loopback { relay, traffic } => {
                studio_assembly::join_counted(relay.addr(), peer, traffic.clone()).expect("the relay takes a peer")
            }
            Net::Lossy(network) => std::sync::Arc::new(network.join(carrier::PeerId(peer))),
        }
    }

    /// Wait (bounded, never a fixed time) until what's in flight has arrived.
    pub fn settle(&self) {
        assert!(self.settles_in(std::time::Duration::from_secs(10)), "everything in flight arrived");
    }

    fn settles_in(&self, bound: std::time::Duration) -> bool {
        match self {
            Net::Loopback { traffic, .. } => traffic.settle(bound),
            Net::Lossy(_) => true,
        }
    }

    /// Deliveries the lossy network lost.
    pub fn lost(&self) -> u64 {
        match self {
            Net::Loopback { .. } => 0,
            Net::Lossy(network) => network.lost(),
        }
    }
}

/// The engine and the people in one session.
pub struct Room {
    pub network: Net,
    pub engine: Arc<Engine>,
    pub hub: Rc<RefCell<Hub>>,
    pub studios: Vec<Rc<RefCell<Studio>>>,
    pub now_ms: f64,
    /// Something sent to a copy that had gone was never read.
    has_lost: std::cell::Cell<bool>,
}

impl Room {
    /// `engine` in a session over the app's loopback carrier, or, when
    /// `lose_one_in` isn't 0, over a network that loses one message in that many.
    pub fn new(engine: Arc<Engine>, lose_one_in: u64) -> Room {
        if lose_one_in == 0 {
            let traffic = studio_assembly::Traffic::default();
            let relay = studio_assembly::host_counted(traffic.clone()).expect("a relay on 127.0.0.1");
            Room::on(engine, Net::Loopback { relay, traffic })
        } else {
            Room::losing(engine, lose_one_in, deterministic::Seed(0x5EED))
        }
    }

    /// `engine` in a session over the in-memory network, losing one message
    /// in `one_in`, which ones chosen by `seed`.
    pub fn losing(engine: Arc<Engine>, one_in: u64, seed: deterministic::Seed) -> Room {
        // The fake's generator never starts at zero.
        Room::on(engine, Net::Lossy(carrier_fake::FakeNetwork::losing(one_in, seed.fork(1).0.max(1))))
    }

    fn on(engine: Arc<Engine>, network: Net) -> Room {
        let hub = Hub::new(engine.clone(), network.carrier(ENGINE.peer()), network.invite());
        Room {
            network,
            engine,
            hub: Rc::new(RefCell::new(hub)),
            studios: Vec::new(),
            now_ms: 0.0,
            has_lost: std::cell::Cell::new(false),
        }
    }

    /// `name` joins, as person `person` on their own device. Their Studio
    /// starts with nothing; the version exchange brings them the project.
    pub fn join(&mut self, person: u64, name: &str) -> Rc<RefCell<Studio>> {
        self.join_as(person, name, Role::Member)
    }

    pub fn join_as(&mut self, person: u64, name: &str, role: Role) -> Rc<RefCell<Studio>> {
        let author = author(person);
        let copy = studio_assembly::copy(author.peer());
        let parts = Parts {
            project: copy.project,
            shared: copy.shared,
            carrier: self.network.carrier(author.peer()),
            invite: self.network.invite(),
            transport: self.engine.transport.clone(),
        };
        let who = Who {
            author,
            name: name.into(),
            role,
            device: DeviceKind::Desktop,
        };
        let studio = Rc::new(RefCell::new(Studio::new(who, parts, self.now_ms)));
        self.studios.push(studio.clone());
        studio
    }

    /// `studio` goes with the engine to every song it opens, as the app's
    /// windows do.
    pub fn follows(&self, studio: &Rc<RefCell<Studio>>) {
        let Net::Loopback { relay, traffic } = &self.network else {
            panic!("a carrier for each song is the relay's");
        };
        let (to, traffic, invite) = (relay.addr(), traffic.clone(), self.network.invite());
        let mut hub = self.hub.borrow_mut();
        hub.add_window(studio.clone(), crate::hub::Reads::InPlace);
        hub.rejoin_with(Box::new(move |peer| {
            let carrier = studio_assembly::join_counted(to, peer, traffic.clone()).map_err(|why| why.to_string())?;
            Ok((carrier, invite.clone()))
        }));
    }

    /// Hand every frame on until nobody has anything left to take in.
    pub fn pump(&mut self) -> usize {
        let mut taken = 0;
        for _ in 0..64 {
            self.settle();
            // Someone joining is work too: it's answered with who we are.
            let work = |arrived: session_link::link::Arrived| arrived.frames + arrived.joined.len();
            let mut round = work(self.hub.borrow_mut().receive(self.now_ms));
            for studio in &self.studios {
                round += work(studio.borrow_mut().receive(self.now_ms));
            }
            self.settle();
            if round == 0 {
                return taken;
            }
            taken += round;
        }
        panic!("frames still arriving after 64 rounds");
    }

    /// Until everything in flight has arrived. What was sent to a window's
    /// copy as it went (another song followed) may never be read, so once
    /// one has followed the counts may not meet again: waits are short then.
    fn settle(&self) {
        if !self.hub.borrow().rejoined() {
            self.network.settle();
        } else if !self.has_lost.get() {
            self.has_lost.set(!self.network.settles_in(std::time::Duration::from_secs(1)));
        } else {
            self.network.settles_in(std::time::Duration::from_millis(20));
        }
    }

    /// Two seconds pass: everyone says who they are and what they have,
    /// and whoever has more answers.
    pub fn heartbeat(&mut self) {
        self.now_ms += 2_000.0;
        self.hub.borrow_mut().heartbeat(self.now_ms);
        for studio in &self.studios {
            studio.borrow_mut().heartbeat(self.now_ms);
        }
        self.pump();
    }

    /// Every frame sent, by everyone.
    pub fn sent(&self) -> u64 {
        self.hub.borrow().sent() + self.studios.iter().map(|studio| studio.borrow().sent()).sum::<u64>()
    }
}

/// Run `action` as the Studio's own person.
pub fn run(studio: &Rc<RefCell<Studio>>, action: impl Into<Action>) -> Result<Option<serde_json::Value>, actions::Refusal> {
    let by = studio.borrow().who().author;
    studio.borrow_mut().execute(Request { by, action: action.into() }, 0.0)
}

// ── a window, headless ──────────────────────────────────────────────────

thread_local! {
    static NOW_MS: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}

/// The windows' clock: it stands still until it's moved on.
pub fn now_ms() -> f64 {
    NOW_MS.with(std::cell::Cell::get)
}

/// Move the windows' clock on.
pub fn advance(ms: f64) {
    NOW_MS.with(|now| now.set(now.get() + ms));
}

/// The frame loop never runs on its own: the test ticks the window.
fn never() -> std::pin::Pin<Box<dyn std::future::Future<Output = ()>>> {
    Box::pin(std::future::pending())
}

/// What a window on `studio` is made from, opening on `screenset`.
pub fn platform(studio: Rc<RefCell<Studio>>, hub: Option<Rc<RefCell<Hub>>>, screenset: &str) -> Platform {
    Platform {
        kind: "headless",
        studio,
        hub,
        now_ms,
        next_frame: never,
        screen: Rc::new(RefCell::new(None)),
        screenset: screenset.to_owned(),
        presents: false,
        keeps_time: true,
        themes: None,
        keymaps: None,
        control: None,
        home: None,
    }
}

/// A window on `studio`, built and drawn once.
pub struct Window {
    pub dom: VirtualDom,
    pub screen: Screen,
}

impl Window {
    pub fn open(studio: Rc<RefCell<Studio>>, hub: Option<Rc<RefCell<Hub>>>) -> Window {
        Window::open_on(studio, hub, "Edit")
    }

    /// The same, opening on screenset `screenset`: its number or its name.
    pub fn open_on(studio: Rc<RefCell<Studio>>, hub: Option<Rc<RefCell<Hub>>>, screenset: &str) -> Window {
        Window::open_sized(studio, hub, screenset, None)
    }

    /// The same, its host saying the window is `size` pixels (as a headless
    /// host does); none says nothing, as the plain `open_on`.
    pub fn open_sized(studio: Rc<RefCell<Studio>>, hub: Option<Rc<RefCell<Hub>>>, screenset: &str, size: Option<(u32, u32)>) -> Window {
        Window::made(platform(studio, hub, screenset), size, |_| {})
    }

    /// A window for `platform`, its host seeing to its screen (`with`)
    /// before its body is drawn.
    pub fn hosted(platform: Platform, with: impl FnOnce(&Screen)) -> Window {
        Window::made(platform, None, with)
    }

    fn made(platform: Platform, size: Option<(u32, u32)>, with: impl FnOnce(&Screen)) -> Window {
        let slot = platform.screen.clone();
        let mut dom = VirtualDom::new(App).with_root_context(platform.clone());
        if let Some((w, h)) = size {
            dom = dom.with_root_context(crate::screen::WindowSize(w, h));
        }
        dom.in_scope(dioxus::prelude::ScopeId::ROOT, || with(&Screen::of(&platform)));
        dom.rebuild_in_place();
        let screen = slot.borrow().clone().expect("the window made its screen");
        let mut window = Window { dom, screen };
        window.settle();
        window
    }

    /// Run `f` as the window would, then draw what it changed: in its root,
    /// as a key, a press and a menu's are, for what goes on after it.
    pub fn does<T>(&mut self, f: impl FnOnce(&Screen) -> T) -> T {
        let screen = self.screen.clone();
        let out = self.dom.in_scope(dioxus::prelude::ScopeId::ROOT, || f(&screen));
        self.dom.render_immediate(&mut dioxus::dioxus_vdom::NoOpMutations);
        out
    }

    /// One screen refresh, 16.7 ms on.
    pub fn tick(&mut self) {
        advance(16.7);
        self.does(Screen::tick);
    }

    /// Draw until nothing is left to draw.
    pub fn settle(&mut self) {
        for _ in 0..4 {
            self.dom.render_immediate(&mut dioxus::dioxus_vdom::NoOpMutations);
        }
    }

    /// The window as HTML.
    pub fn html(&self) -> String {
        dioxus_ssr::render(&self.dom)
    }

    /// What the arrangement last published of what its canvas draws.
    pub fn geometry(&self) -> std::sync::Arc<tool::Geometry> {
        self.screen
            .geometry
            .borrow()
            .clone()
            .expect("the arrangement has published what it draws")
    }

    /// Whether the MIDI editor last published something of `kind` (`note`,
    /// `pointer`…) whose field `field` is `value`.
    pub fn midi_shows(&self, kind: &str, field: &str, value: &str) -> bool {
        let Some(geometry) = self.screen.midi_geometry.borrow().clone() else {
            return false;
        };
        geometry.of_kind(kind).any(|anchor| {
            anchor.fields.iter().any(|(name, have)| {
                name == field
                    && match have {
                        tool::Value::Text(text) => text == value,
                        tool::Value::Num(n) => n.to_string() == value,
                        tool::Value::Flag(flag) => flag.to_string() == value,
                    }
            })
        })
    }

    /// The names of what the arrangement draws of `kind` (`lane`, `item`,
    /// `region`), as it published them.
    pub fn named(&self, kind: &str) -> Vec<String> {
        self.geometry()
            .of_kind(kind)
            .filter_map(|anchor| {
                anchor
                    .fields
                    .iter()
                    .find(|(name, _)| name == "name")
                    .map(|(_, value)| value.clone())
            })
            .filter_map(|value| match value {
                tool::Value::Text(text) => Some(text.to_string()),
                _ => None,
            })
            .collect()
    }
}

/// `run`, in a process of its own: for a test of what is the process's (a
/// panic on any of its threads, its environment), which the tests beside it
/// change too. `test` is its name under `tests::`; what it said is said
/// here when it fails.
pub fn by_itself(test: &str, run: impl FnOnce()) {
    const ALONE: &str = "STUDIO_TEST_BY_ITSELF";
    if std::env::var(ALONE).is_ok_and(|alone| alone == test) {
        return run();
    }
    let ran = std::process::Command::new(std::env::current_exe().expect("this test program"))
        .args(["--exact", &format!("tests::{test}"), "--include-ignored", "--nocapture"])
        .env(ALONE, test)
        .output()
        .expect("it starts");
    let said = String::from_utf8_lossy(&ran.stdout);
    assert!(
        ran.status.success() && said.contains("1 passed"),
        "{test}, by itself: {}\n{said}\n{}",
        ran.status,
        String::from_utf8_lossy(&ran.stderr)
    );
}
