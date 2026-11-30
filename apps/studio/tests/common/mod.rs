//! What every test of the app stands on: an offline engine, the engine in
//! the session (the hub), and people's Studios, all on one in-process
//! network. Nothing sleeps and nothing touches a network: time is a number
//! the test moves, and "pumping" hands every frame on until none is left.

#![allow(dead_code)]

use std::{cell::RefCell, rc::Rc, sync::Arc};

use actions::{Action, Request};
use dioxus::prelude::*;
use session::{Author, DeviceId, DeviceKind, PersonId, Role};
use studio::{
    hub::Hub,
    screen::{App, Platform, Screen},
    studio::{Parts, Studio, Who},
};
use studio_assembly::Network;
use studio_engine::{Config, Engine, Output};
use transport::{Transport, TransportAction};

/// Whoever the engine is in the session.
pub const ENGINE: Author = Author {
    person: PersonId(0),
    device: DeviceId(1),
};

/// An engine rendering offline, with the metronome off.
pub fn engine() -> Arc<Engine> {
    let engine = studio_engine::start(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .expect("an offline engine starts");
    engine.transport.execute(TransportAction::SetMetronome { on: false }).expect("the metronome turns off");
    Arc::new(engine)
}


/// A person on their own device.
pub fn author(person: u64) -> Author {
    Author {
        person: PersonId(person),
        device: DeviceId(100 + person),
    }
}

/// The engine and the people in one session.
pub struct Room {
    pub network: Network,
    pub engine: Arc<Engine>,
    pub hub: Rc<RefCell<Hub>>,
    pub studios: Vec<Rc<RefCell<Studio>>>,
    pub now_ms: f64,
}

impl Room {
    /// `engine` in a session over a network that loses one message in
    /// `lose_one_in` (0: none).
    pub fn new(engine: Arc<Engine>, lose_one_in: u64) -> Room {
        let network = studio_assembly::network(lose_one_in);
        let copy = studio_assembly::copy(ENGINE.peer());
        let carrier = studio_assembly::join(&network, ENGINE.peer());
        let hub = Hub::new(engine.clone(), copy.project, copy.shared, carrier);
        Room {
            network,
            engine,
            hub: Rc::new(RefCell::new(hub)),
            studios: Vec::new(),
            now_ms: 0.0,
        }
    }

    /// `name` joins, as person `person` on their own device. Their Studio
    /// starts with nothing; the version exchange brings them the project.
    pub fn join(&mut self, person: u64, name: &str) -> Rc<RefCell<Studio>> {
        let author = author(person);
        let copy = studio_assembly::copy(author.peer());
        let parts = Parts {
            project: copy.project,
            shared: copy.shared,
            carrier: studio_assembly::join(&self.network, author.peer()),
            transport: self.engine.transport.clone(),
        };
        let who = Who {
            author,
            name: name.into(),
            role: Role::Member,
            device: DeviceKind::Desktop,
        };
        let studio = Rc::new(RefCell::new(Studio::new(who, parts, self.now_ms)));
        self.studios.push(studio.clone());
        studio
    }

    /// Hand every frame on until nobody has anything left to take in.
    pub fn pump(&mut self) -> usize {
        let mut taken = 0;
        for _ in 0..64 {
            let mut round = self.hub.borrow_mut().receive().frames;
            for studio in &self.studios {
                round += studio.borrow_mut().receive(self.now_ms).frames;
            }
            if round == 0 {
                return taken;
            }
            taken += round;
        }
        panic!("frames still arriving after 64 rounds");
    }

    /// Two seconds pass: everyone says who they are and what they have,
    /// and whoever has more answers.
    pub fn heartbeat(&mut self) {
        self.now_ms += 2_000.0;
        self.hub.borrow_mut().heartbeat();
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

fn now_ms() -> f64 {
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

/// A window on `studio`, built and drawn once.
pub struct Window {
    pub dom: VirtualDom,
    pub screen: Screen,
}

impl Window {
    pub fn open(studio: Rc<RefCell<Studio>>, hub: Option<Rc<RefCell<Hub>>>) -> Window {
        let platform = Platform {
            kind: "headless",
            studio,
            hub,
            now_ms,
            next_frame: never,
            screen: Rc::new(RefCell::new(None)),
        };
        let slot = platform.screen.clone();
        let mut dom = VirtualDom::new(App).with_root_context(platform);
        dom.rebuild_in_place();
        let screen = slot.borrow().clone().expect("the window made its screen");
        let mut window = Window { dom, screen };
        window.settle();
        window
    }

    /// Run `f` as the window would, then draw what it changed.
    pub fn does<T>(&mut self, f: impl FnOnce(&Screen) -> T) -> T {
        let screen = self.screen.clone();
        let out = self.dom.in_runtime(|| f(&screen));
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
}
