//! The harness: a real session, headless and scripted. The golden session
//! (a fresh copy of the fixture; the fixture is never written) is opened by
//! an offline engine, which joins a relay on 127.0.0.1 as everyone does;
//! each person named joins it too, a Studio with a copy of their own and a
//! window of their own (the app's whole window, every panel, in Blitz),
//! their copies kept the same by the sync protocol over those sockets.
//!
//! Every window steps one display frame at a time on one clock, and
//! everything in flight on the network arrives before the next: a script
//! run twice does the same twice. What a person does goes in through their
//! window as a person does it (a pointer moved to a place in the song, a
//! press, a drag, a wheel, a key) or as a named action, the way the command
//! line, HTTP and MCP run them ([`Harness::run`]); selections, razor areas
//! and time are actions of the timeline.
//!
//! Two ways to run ([`Mode`]): `exact`, everything made in place, frame for
//! frame (the same pictures and state every run: what a test wants), and
//! `live`, as the desktop window runs (the arrangement built, the project
//! read and pages fitted on threads: what a measurement wants).
//!
//! [`script`] reads the same steps from text: `studio-harness <script>`.

use std::{cell::RefCell, path::Path, rc::Rc, sync::Arc, time::Instant};

use actions::Request;
use dioxus::prelude::*;
use headless_window::Headless;
use project::Project as _;
use session::{Author, DeviceId, DeviceKind, PersonId, Role};
use studio_engine::{Config, Engine, Output};
use transport::{Transport as _, TransportAction};

use crate::{
    hub::Hub,
    screen::{App, Platform, Screen, WindowSize},
    studio::{Parts, Studio, Who},
};

thread_local! {
    // layout:allow(static) the harness's clock: the frame it is at, read by every window through `Platform::now_ms`
    static NOW_MS: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}

fn now_ms() -> f64 {
    NOW_MS.with(std::cell::Cell::get)
}

/// The wall clock, milliseconds: what the engine's own thread runs on, live.
fn wall_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |since| since.as_secs_f64() * 1e3)
}

/// The action `call` names, as the command line, HTTP and MCP say it.
fn action_of(call: serde_json::Value) -> Result<actions::Action, String> {
    let value: action_call::Value = serde_json::from_value(call).map_err(|why| format!("not an action: {why}"))?;
    actions::Action::from_value(value).map_err(|why| why.to_string())
}

fn never() -> std::pin::Pin<Box<dyn std::future::Future<Output = ()>>> {
    Box::pin(std::future::pending())
}

/// Whoever the engine is in the session.
const ENGINE: Author = Author {
    person: PersonId(0),
    device: DeviceId(1),
};

/// How a run makes what takes time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// Everything in place, frame for frame: the same every run.
    #[default]
    Exact,
    /// As the desktop window: on threads, landing when it's done.
    Live,
}

/// What a run is asked for.
#[derive(Debug, Clone)]
pub struct Options {
    /// Each window, pixels.
    pub size: (u32, u32),
    /// The display's refresh rate: the clock's step.
    pub hz: f64,
    pub mode: Mode,
    /// Each frame rendered on the GPU (as a window's is), or laid out and
    /// painted into a scene only. Each window renders on a GPU device of its
    /// own, as each desktop window does (its own wgpu instance).
    pub gpu: bool,
    /// The screenset each window opens on.
    pub screenset: String,
    /// Each window mounted as the desktop mounts it: inside app-shell's
    /// `AppShell` (`hosted::Hosted`), the setlist in the shell's title bar.
    #[cfg(feature = "window")]
    pub shell: bool,
    /// Home's places for the first window (its songs, setlists, recent
    /// projects): none, no Home (a session's window).
    pub home: Option<Rc<crate::launcher::Places>>,
    /// Each window takes agents in, as the running app's does: those at work
    /// are listed ([`Harness::run_by_agent`]). Such a window also follows
    /// `STUDIO_LAUNCHER_FOLLOW`'s file, its transport too, as the gallery
    /// has it: one steered with that file goes without.
    pub agents: bool,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            size: (2560, 1440),
            hz: 120.0,
            mode: Mode::Exact,
            gpu: false,
            screenset: "Session".into(),
            #[cfg(feature = "window")]
            shell: false,
            home: None,
            agents: false,
        }
    }
}

/// One frame of one window, milliseconds: the screen's tick (the session
/// taken in), what was due run, layout, the scene painted, the GPU.
#[derive(Debug, Clone, Copy, Default)]
pub struct Frame {
    pub tick: f64,
    pub work: f64,
    pub resolve: f64,
    pub encode: f64,
    pub gpu: f64,
    /// Of `encode`: what the rasterised widgets spent painting and
    /// rendering into their own textures on the window's GPU (none
    /// without a GPU, where they paint into the page).
    pub raster: f64,
}

impl Frame {
    #[must_use]
    pub fn total(&self) -> f64 {
        self.tick + self.work + self.resolve + self.encode + self.gpu
    }
}

/// A person in the session: their Studio, their window, where their
/// pointer is and what they hold.
pub struct Person {
    pub name: String,
    pub studio: Rc<RefCell<Studio>>,
    pub window: Headless,
    pub screen: Screen,
    /// Where the pointer is in the window, and whether the main button is down.
    pointer: (f32, f32),
    down: bool,
    /// The window's own GPU and its pixels, when frames are rendered: a
    /// device of its own, as a desktop window has, so its widgets'
    /// rasterisers are made on it.
    renderer: Option<(anyrender_vello::VelloImageRenderer, Vec<u8>)>,
}

/// The engine's end of the network, and the network.
struct Network {
    relay: studio_assembly::Relay,
    traffic: studio_assembly::Traffic,
    /// A wait has run out: something written will never be read.
    lost: std::cell::Cell<bool>,
}

/// How long a frame waits for what's in flight: everything sent in one
/// process arrives well within it.
const SETTLE: std::time::Duration = std::time::Duration::from_secs(10);
/// And once something is lost: what's new still arrives within it.
const SETTLE_AFTER_A_LOSS: std::time::Duration = std::time::Duration::from_millis(20);

impl Network {
    fn carrier(&self, peer: u64) -> Result<carrier::CarrierRef, String> {
        studio_assembly::join_counted(self.relay.addr(), peer, self.traffic.clone()).map_err(|why| format!("joining the relay: {why}"))
    }

    fn invite(&self) -> carrier::Invite {
        carrier::Invite(self.relay.addr().to_string())
    }

    /// Until everything in flight has arrived (bounded). A frame written
    /// to a window's copy that has gone (swapped for another song's) is
    /// never read, so the counts never meet again: once a wait has run
    /// out, a frame waits only a little (every frame would otherwise wait
    /// the whole bound: ten seconds a frame after a song switched back).
    fn settle(&self) {
        let _span = tracing::info_span!("harness.network").entered();
        let bound = if self.lost.get() { SETTLE_AFTER_A_LOSS } else { SETTLE };
        if !self.traffic.settle(bound) && !self.lost.replace(true) {
            tracing::warn!(
                "harness: a frame in flight was never read (a window's copy gone); frames wait {SETTLE_AFTER_A_LOSS:?} from now"
            );
        }
    }
}

/// The session and everyone in it.
pub struct Harness {
    pub engine: Arc<Engine>,
    hub: Rc<RefCell<Hub>>,
    network: Network,
    pub people: Vec<Person>,
    pub options: Options,
    /// Frames stepped so far.
    pub frame: u64,
    /// Every frame of every window: (frame, person, what it cost).
    pub frames: Vec<(u64, String, Frame)>,
    /// What the script said and found, line by line.
    pub log: Vec<String>,
    /// What the windows' thread did since the counts were last reset.
    counted: std::collections::BTreeMap<String, u64>,
}

impl Harness {
    /// The session in `folder` opened by an offline engine, shared on a
    /// relay on 127.0.0.1.
    pub fn open(folder: &Path, options: Options) -> Result<Harness, String> {
        Harness::on(options, |engine| {
            engine.open(folder).map(drop).map_err(|why| format!("{}: {why}", folder.display()))
        })
    }

    /// The same with no song open: the project the engine starts with.
    ///
    /// # Errors
    /// The engine or the relay can't be started.
    pub fn with_none(options: Options) -> Result<Harness, String> {
        Harness::on(options, |_| Ok(()))
    }

    /// The engine as `opens` leaves it, before anyone joins.
    fn on(options: Options, opens: impl FnOnce(&Engine) -> Result<(), String>) -> Result<Harness, String> {
        NOW_MS.with(|now| now.set(0.0));
        // What the windows' thread does, counted (with `crate::counts::Counting` installed).
        crate::counts::watch_this_thread();
        let engine = crate::start_engine(Config {
            output: Output::Offline,
            capacity: 8192,
            prepare_set: crate::PREPARE_SET,
            ..Config::default()
        })
        .map_err(|why| format!("the engine: {why}"))?;
        engine
            .transport
            .execute(TransportAction::SetMetronome { on: false })
            .map_err(|why| why.to_string())?;
        opens(&engine)?;
        let engine = Arc::new(engine);
        let traffic = studio_assembly::Traffic::default();
        let network = Network {
            relay: studio_assembly::host_counted(traffic.clone()).map_err(|why| format!("a relay: {why}"))?,
            traffic,
            lost: std::cell::Cell::new(false),
        };
        let hub = Rc::new(RefCell::new(Hub::new(
            engine.clone(),
            network.carrier(ENGINE.peer())?,
            network.invite(),
        )));
        // A song switched to: each window back into the session on a carrier of its own.
        {
            let (addr, traffic, invite) = (network.relay.addr(), network.traffic.clone(), network.invite());
            hub.borrow_mut().rejoin_with(Box::new(move |peer| {
                studio_assembly::join_counted(addr, peer, traffic.clone())
                    .map(|carrier| (carrier, invite.clone()))
                    .map_err(|why| format!("rejoining the relay: {why}"))
            }));
        }
        // Live, the engine takes in what arrives on a thread of its own, as
        // the desktop's does; exact, in the frames.
        if options.mode == Mode::Live {
            hub.borrow_mut().receive_apart(wall_ms);
        }
        Ok(Harness {
            engine,
            hub,
            network,
            people: Vec::new(),
            options,
            frame: 0,
            frames: Vec::new(),
            log: Vec::new(),
            counted: std::collections::BTreeMap::new(),
        })
    }

    /// `name` joins, with a copy and a window of their own, and the session
    /// arrives in it over the network.
    pub fn join(&mut self, name: &str) -> Result<(), String> {
        let screenset = self.options.screenset.clone();
        self.join_on(name, &screenset)
    }

    /// `name` joins, as [`Harness::join`], their window on `screenset`
    /// (the stage desk's windows: each its own).
    pub fn join_on(&mut self, name: &str, screenset: &str) -> Result<(), String> {
        let n = self.people.len() as u64 + 1;
        let author = Author {
            person: PersonId(n),
            device: DeviceId(100 + n),
        };
        let copy = match self.options.mode {
            Mode::Exact => studio_assembly::copy(author.peer()),
            Mode::Live => studio_assembly::copy_reading_apart(author.peer()),
        };
        let parts = Parts {
            project: copy.project,
            shared: copy.shared,
            carrier: self.network.carrier(author.peer())?,
            invite: self.network.invite(),
            transport: self.engine.transport.clone(),
        };
        let who = Who {
            author,
            name: name.to_owned(),
            role: Role::Member,
            device: DeviceKind::Desktop,
        };
        let studio = Rc::new(RefCell::new(Studio::new(who, parts, now_ms())));
        self.hub.borrow_mut().add_window(
            studio.clone(),
            match self.options.mode {
                Mode::Exact => crate::hub::Reads::InPlace,
                Mode::Live => crate::hub::Reads::Apart,
            },
        );
        let platform = Platform {
            // The desktop's window makes the arrangement on threads; a
            // headless one in place.
            kind: if self.options.mode == Mode::Live { "desktop" } else { "headless" },
            studio: studio.clone(),
            hub: Some(self.hub.clone()),
            now_ms,
            next_frame: never,
            screen: Rc::new(RefCell::new(None)),
            screenset: screenset.to_owned(),
            presents: false,
            keeps_time: true,
            themes: None,
            keymaps: None,
            // Its own, asked by nobody: the agents at work are listed from it.
            control: self.options.agents.then(|| crate::control::Slot {
                inbox: crate::control::Inbox::default(),
                window: 0,
            }),
            home: self.options.home.clone().filter(|_| self.people.is_empty()),
        };
        let slot = platform.screen.clone();
        #[cfg(feature = "window")]
        let root = if self.options.shell {
            VirtualDom::new_with_props(
                crate::hosted::Hosted,
                crate::hosted::HostedProps {
                    platform: platform.clone(),
                    title: format!("Studio — {name}"),
                    window: app_shell::WindowId::main(),
                },
            )
        } else {
            VirtualDom::new(App)
        };
        #[cfg(not(feature = "window"))]
        let root = VirtualDom::new(App);
        let mut vdom = root
            .with_root_context(platform)
            .with_root_context(WindowSize(self.options.size.0, self.options.size.1));
        if self.options.mode == Mode::Exact {
            vdom = vdom.with_root_context(arrangement_canvas::FitInPlace);
        }
        let window = Headless::new(vdom, self.options.size, now_ms());
        let screen = slot.borrow().clone().ok_or("the window didn't build its screen")?;
        // Its document, as the desktop window hands over its own: `session point`'s.
        screen.window_pointer.attach(window.document());
        let renderer = self.options.gpu.then(|| {
            (
                <anyrender_vello::VelloImageRenderer as anyrender::ImageRenderer>::new(self.options.size.0, self.options.size.1),
                Vec::new(),
            )
        });
        self.people.push(Person {
            name: name.to_owned(),
            studio,
            window,
            screen,
            pointer: (0.0, 0.0),
            down: false,
            renderer,
        });
        self.log.push(format!("{name} joined"));
        // Until the session has arrived and the window has drawn it. On
        // Home (`options.home`) the arrangement may not be on screen at all
        // (a split app lands on the Overview): the session is enough, and
        // the test waits for what it looks for.
        let drawn_needed = self.options.home.is_none();
        for _ in 0..20_000 {
            self.frames(1);
            let engine_items = self.engine.project.state().items.all().len();
            let person = self.people.last().expect("just joined");
            let latest = person.studio.borrow().latest();
            let drawn = !drawn_needed || person.screen.geometry.borrow().is_some();
            if engine_items > 0 && latest.current && latest.project.items.all().len() == engine_items && drawn {
                break;
            }
        }
        self.frames(10);
        Ok(())
    }

    /// Songs and setlists kept in `songs` and `setlists`, and setlist `id`
    /// opened (shown in the setlist bar, its first song loaded): the
    /// windows follow, the frames run until each shows the song.
    ///
    /// # Errors
    /// The folders can't be used, or the setlist can't be opened.
    pub fn setlist(&mut self, songs: &str, setlists: &str, id: &str) -> Result<(), String> {
        // `$SETLIST_DATA/Songs`: a folder named from the environment.
        let expand = |path: &str| match path.strip_prefix('$').and_then(|rest| rest.split_once('/')) {
            Some((name, rest)) => std::env::var(name)
                .map(|base| format!("{base}/{rest}"))
                .map_err(|_| format!("${name} isn't set")),
            None => Ok(path.to_owned()),
        };
        let (songs, setlists) = (expand(songs)?, expand(setlists)?);
        let (songs, setlists) = (songs.as_str(), setlists.as_str());
        let env = |name: &str| match name {
            studio_config::ENV_SONGS => Some(songs.to_owned()),
            studio_config::ENV_SETLISTS => Some(setlists.to_owned()),
            _ => None,
        };
        let data = Path::new(songs).parent().map(Path::to_path_buf);
        let platform = studio_config::Platform {
            config_dir: None,
            data_dir: data,
            home_dir: None,
        };
        let config = studio_config::load(&env, &platform, &|_| Ok(None)).map_err(|why| why.to_string())?;
        self.engine.open_library(&config);
        let action = setlist::PerformAction::OpenSetlist {
            setlist: setlist::SetlistId(id.to_owned()),
            from: None,
        };
        self.hub.borrow_mut().perform(action, now_ms())?;
        self.settle_on_the_engines()
    }

    /// Frames until nothing is opening and every window holds what the
    /// engine does (a song switched to has arrived), at most a few thousand.
    pub fn settle_on_the_engines(&mut self) -> Result<(), String> {
        for _ in 0..20_000 {
            self.frames(1);
            // Until it's in, the song before it is still what both hold.
            if self.hub.borrow().opening_in_window() {
                std::thread::park_timeout(std::time::Duration::from_millis(1));
                continue;
            }
            let engine = self.engine.project.state();
            let all = self.people.iter().all(|person| {
                let latest = person.studio.borrow().latest();
                latest.current
                    && latest.project.items.all().len() == engine.items.all().len()
                    && latest.project.tracks.all().len() == engine.tracks.all().len()
            });
            if all {
                self.frames(10);
                return Ok(());
            }
        }
        Err("the windows never caught up with the engine's song".into())
    }

    fn person(&mut self, name: &str) -> Result<&mut Person, String> {
        self.people
            .iter_mut()
            .find(|person| person.name.eq_ignore_ascii_case(name))
            .ok_or_else(|| format!("no one called {name} is here"))
    }

    /// `n` display frames: the clock on a frame, every window ticked (the
    /// session taken in, the screen updated), everything in flight
    /// arrived, every window drawn, each timed.
    pub fn frames(&mut self, n: u32) {
        let step = 1000.0 / self.options.hz;
        for _ in 0..n {
            // Live, frames come at the display's pace: what's done on other
            // threads (a build, a read) has the time it has on a desktop.
            let began = Instant::now();
            self.frame += 1;
            let _span = tracing::info_span!("harness.frame", n = self.frame).entered();
            NOW_MS.with(|now| now.set(now.get() + step));
            let now = now_ms();
            let mut ticks = Vec::with_capacity(self.people.len());
            for person in &mut self.people {
                let _span = tracing::info_span!("harness.tick", person = person.name.as_str()).entered();
                let started = Instant::now();
                let screen = person.screen.clone();
                person.window.in_runtime(|| screen.tick());
                ticks.push(started.elapsed().as_secs_f64() * 1e3);
            }
            self.network.settle();
            for (person, tick) in self.people.iter_mut().zip(ticks) {
                let _span = tracing::info_span!("harness.draw", person = person.name.as_str()).entered();
                let frame = draw(person, now, tick);
                self.frames.push((self.frame, person.name.clone(), frame));
            }
            if self.options.mode == Mode::Live
                && let Some(rest) = std::time::Duration::from_secs_f64(step / 1e3).checked_sub(began.elapsed())
            {
                std::thread::sleep(rest);
            }
        }
    }

    // ── what a person does through their window ──────────────────────────

    /// Where `seconds` on `track` (by name) is in `name`'s window: the
    /// arrangement's own geometry, as it's drawn now.
    pub fn place(&mut self, name: &str, seconds: f64, track: &str) -> Result<(f32, f32), String> {
        let id = self.track(name, track)?;
        let person = self.person(name)?;
        let geometry = person.screen.geometry.borrow().clone().ok_or("the arrangement isn't drawn")?;
        let lane = geometry
            .get(&format!("lane:{}", id.0))
            .ok_or_else(|| format!("{track}'s lane isn't drawn (in a shut folder?)"))?;
        let x = geometry
            .to_px(tool::Along::X, "seconds", seconds)
            .ok_or("the arrangement has no time across")?;
        let (left, top, _, _) = person.window.find("[data-lanes=origin]").ok_or("the lanes aren't on screen")?;
        let visible = geometry.visible;
        let at = (
            left + (x - visible.x) as f32,
            top + (lane.rect.y + lane.rect.h / 2.0 - visible.y) as f32,
        );
        let size = self.options.size;
        if at.0 < 0.0 || at.1 < 0.0 || at.0 >= size.0 as f32 || at.1 >= size.1 as f32 {
            return Err(format!("{seconds} s on {track} isn't on screen (scroll-to it, or scroll the rows)"));
        }
        Ok(at)
    }

    /// `name`'s pointer to `at` in their window, the main button held or not.
    pub fn point_at(&mut self, name: &str, at: (f32, f32)) -> Result<(), String> {
        let person = self.person(name)?;
        person.pointer = at;
        let down = person.down;
        person.window.move_to(at, down, now_ms());
        Ok(())
    }

    /// `name`'s pointer to `seconds` on `track`.
    pub fn point(&mut self, name: &str, seconds: f64, track: &str) -> Result<(), String> {
        let at = self.place(name, seconds, track)?;
        self.point_at(name, at)
    }

    /// A finger put on `name`'s screen at `from`, taken along by `by` over
    /// `steps` frames and lifted: a tap when it goes nowhere.
    pub fn swipe(&mut self, name: &str, from: (f32, f32), by: (f32, f32), steps: u16) -> Result<(), String> {
        self.person(name)?.window.finger_down(1, from, now_ms());
        for step in 1..=steps {
            let part = f32::from(step) / f32::from(steps);
            let at = (from.0 + by.0 * part, from.1 + by.1 * part);
            self.person(name)?.window.finger_moved(1, at, now_ms());
            self.frames(1);
        }
        self.person(name)?.window.finger_up(1, now_ms());
        self.frames(1);
        Ok(())
    }

    /// The main button pressed where `name`'s pointer is.
    pub fn press(&mut self, name: &str) -> Result<(), String> {
        let person = self.person(name)?;
        person.down = true;
        let at = person.pointer;
        person.window.down(at, now_ms());
        Ok(())
    }

    /// And let go.
    pub fn release(&mut self, name: &str) -> Result<(), String> {
        let person = self.person(name)?;
        person.down = false;
        let at = person.pointer;
        person.window.up(at, now_ms());
        Ok(())
    }

    /// A press at `from`, the pointer carried to `to` over `frames` frames
    /// (one move a frame, as a hand moves it), and let go there.
    pub fn drag(&mut self, name: &str, from: (f64, &str), to: (f64, &str), frames: u32) -> Result<(), String> {
        let (a, b) = (self.place(name, from.0, from.1)?, self.place(name, to.0, to.1)?);
        self.point_at(name, a)?;
        self.press(name)?;
        let steps = frames.max(1);
        for n in 1..=steps {
            let k = n as f32 / steps as f32;
            self.point_at(name, (a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k))?;
            self.frames(1);
        }
        self.release(name)
    }

    /// The wheel turned `lines` where `name`'s pointer is, `held` keys down.
    pub fn wheel(&mut self, name: &str, lines: f64, held: blitz_traits::events::Modifiers) -> Result<(), String> {
        let person = self.person(name)?;
        let at = person.pointer;
        person.window.hold(held);
        person.window.wheel(at, lines, now_ms());
        person.window.hold(blitz_traits::events::Modifiers::empty());
        Ok(())
    }

    /// A key pressed and let go in `name`'s window, `held` keys down.
    pub fn key(&mut self, name: &str, key: &str, held: blitz_traits::events::Modifiers) -> Result<(), String> {
        let person = self.person(name)?;
        person.window.hold(held);
        person.window.key(key, now_ms());
        person.window.hold(blitz_traits::events::Modifiers::empty());
        Ok(())
    }

    /// A second arrangement pane in `name`'s window: a panel of the first
    /// one's kind split off to its right, half each (a window's own
    /// arranging, which the app's screensets don't offer). Its id.
    pub fn split_arrangement(&mut self, name: &str) -> Result<dock_model::dockspace::InstanceId, String> {
        use dock_model::dockspace::{Panel, Place, Share, Side, Zone};
        let person = self.person(name)?;
        let dock = person.screen.dock().ok_or("the window's dock isn't built yet")?;
        person.window.in_runtime(|| {
            dock.edit(|space| {
                let first = space
                    .of_kind("arrangement")
                    .next()
                    .map(|panel| panel.id)
                    .ok_or("no arrangement in the window")?;
                let (_, stack) = space.locate(first).ok_or("the arrangement isn't placed")?;
                space
                    .add(
                        Panel::new("arrangement"),
                        Place::Stack(stack, Zone::Split(Side::Right, Share::Ratio(0.5))),
                    )
                    .map_err(|why| format!("a second arrangement: {why:?}"))
            })
        })
    }

    /// How many arrangement panes `name`'s window shows.
    pub fn arrangements(&mut self, name: &str) -> Result<usize, String> {
        let person = self.person(name)?;
        let dock = person.screen.dock().ok_or("the window's dock isn't built yet")?;
        Ok(person.window.in_runtime(|| dock.space().of_kind("arrangement").count()))
    }

    // ── as the command line, HTTP and MCP do ─────────────────────────────

    /// A named action as `name`, given as its JSON (`{"action": "...", ...}`),
    /// run through their window as any of its panels runs one.
    pub fn run(&mut self, name: &str, call: serde_json::Value) -> Result<(), String> {
        let action = action_of(call)?;
        let person = self.person(name)?;
        let screen = person.screen.clone();
        person.window.in_runtime(|| screen.run_action(action));
        Ok(())
    }

    /// The same, run by the agent called `agent` in `name`'s window.
    pub fn run_by_agent(&mut self, name: &str, agent: &str, call: serde_json::Value) -> Result<(), String> {
        let action = action_of(call)?;
        let person = self.person(name)?;
        let (screen, studio) = (person.screen.clone(), person.studio.clone());
        person.window.in_runtime(|| {
            studio.borrow_mut().agent = Some(agent.into());
            screen.from(crate::studio::Source::Socket, || screen.run_action(action.clone()));
            screen.agent_did(agent, &action);
            studio.borrow_mut().agent = None;
        });
        Ok(())
    }

    /// A timeline action as `name` (a selection, a razor area, time).
    pub fn timeline(&mut self, name: &str, action: timeline::TimelineAction) -> Result<(), String> {
        let person = self.person(name)?;
        let by = person.studio.borrow().who().author;
        let now = now_ms();
        person
            .studio
            .borrow_mut()
            .execute(Request { by, action: action.into() }, now)
            .map(drop)
            .map_err(|why| why.to_string())
    }

    /// The track called `name`'s id, as `who`'s copy has it: the first of
    /// that name, or by folders it's in before it (`Snare/Top`,
    /// `Clean/L/Main`; each somewhere above it, in order) when names repeat.
    pub fn track(&mut self, who: &str, name: &str) -> Result<track::TrackId, String> {
        let person = self.person(who)?;
        let project = person.studio.borrow().project();
        let tracks = project.tracks.all();
        let parent = |id: track::TrackId| tracks.iter().find(|track| track.id == id).and_then(|track| track.parent);
        let name_of = |id: track::TrackId| tracks.iter().find(|track| track.id == id).map_or("", |track| track.name.as_str());
        let path: Vec<&str> = name.split('/').collect();
        let (own, folders) = path.split_last().ok_or("no track named")?;
        tracks
            .iter()
            .filter(|track| track.name.eq_ignore_ascii_case(own))
            .find(|track| {
                // Each folder named somewhere above it, in order.
                let mut at = track.parent;
                folders.iter().rev().all(|folder| {
                    loop {
                        let Some(id) = at else { break false };
                        at = parent(id);
                        if name_of(id).eq_ignore_ascii_case(folder) {
                            break true;
                        }
                    }
                })
            })
            .map(|track| track.id)
            .ok_or_else(|| format!("no track called {name}"))
    }

    /// Play or stop the engine.
    pub fn transport(&mut self, action: TransportAction) -> Result<(), String> {
        self.engine.transport.execute(action).map_err(|why| why.to_string())
    }

    // ── what's there ─────────────────────────────────────────────────────

    /// What the windows' thread did since the counts were last reset: each
    /// span closed there by name, a component's render by its own.
    pub fn counted(&mut self) -> std::collections::BTreeMap<String, u64> {
        for (name, n) in crate::counts::take() {
            *self.counted.entry(name).or_default() += n;
        }
        self.counted.clone()
    }

    /// Everyone's copy the same as the engine's, after up to `rounds`
    /// heartbeats (each two seconds of the clock): the full state synced.
    /// The first difference, if one stays.
    pub fn sync(&mut self, rounds: u32) -> Result<(), String> {
        for _ in 0..rounds {
            if self.differences().is_empty() {
                return Ok(());
            }
            // Two seconds on: everyone says what they have; whoever has more sends it.
            self.frames((2.0 * self.options.hz) as u32);
        }
        match self.differences().first() {
            None => Ok(()),
            Some(difference) => Err(difference.clone()),
        }
    }

    /// Where each person's copy differs from the engine's.
    #[must_use]
    pub fn differences(&self) -> Vec<String> {
        let engine = self.engine.project.state();
        self.people
            .iter()
            .filter_map(|person| {
                let theirs = person.studio.borrow().state();
                (theirs != engine).then(|| {
                    format!(
                        "{}'s copy differs from the engine's: {} tracks and {} items against {} and {}",
                        person.name,
                        theirs.tracks.len(),
                        theirs.items.all().len(),
                        engine.tracks.len(),
                        engine.items.all().len()
                    )
                })
            })
            .collect()
    }

    /// `name`'s window as pictured now (settled, every part drawn), written
    /// to `to` (PNG).
    pub fn shot(&mut self, name: &str, to: &Path) -> Result<(), String> {
        let person = self.person(name)?;
        let picture = person.window.pixels();
        headless_window::write_png(to, &picture).map_err(|why| format!("{}: {why}", to.display()))
    }

    /// The frames as a table: each person's mean, p99 and worst, and their
    /// parts; a frame over the display's budget counted long.
    #[must_use]
    pub fn table(&self) -> String {
        use std::fmt::Write as _;
        let budget = 1000.0 / self.options.hz;
        let mut out = String::new();
        let _ = writeln!(
            out,
            "| person | frames | mean ms | p99 ms | worst ms | long | tick | work | resolve | encode | gpu |"
        );
        let _ = writeln!(out, "|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|");
        for person in &self.people {
            let frames: Vec<&Frame> = self
                .frames
                .iter()
                .filter(|(_, who, _)| *who == person.name)
                .map(|(_, _, frame)| frame)
                .collect();
            let mut totals: Vec<f64> = frames.iter().map(|frame| frame.total()).collect();
            totals.sort_by(f64::total_cmp);
            let mean = |f: fn(&Frame) -> f64| frames.iter().map(|frame| f(frame)).sum::<f64>() / frames.len().max(1) as f64;
            let p99 = totals
                .get(((totals.len() as f64 - 1.0) * 0.99).round().max(0.0) as usize)
                .copied()
                .unwrap_or(0.0);
            let _ = writeln!(
                out,
                "| {} | {} | {:.2} | {p99:.2} | {:.2} | {} | {:.2} | {:.2} | {:.2} | {:.2} | {:.2} |",
                person.name,
                frames.len(),
                mean(Frame::total),
                totals.last().copied().unwrap_or(0.0),
                totals.iter().filter(|total| **total > budget).count(),
                mean(|f| f.tick),
                mean(|f| f.work),
                mean(|f| f.resolve),
                mean(|f| f.encode),
                mean(|f| f.gpu)
            );
        }
        out
    }

    /// What each person's copy holds now, a line each: what a run is
    /// compared by (the same script, the same lines).
    #[must_use]
    pub fn state(&self) -> String {
        use std::hash::{Hash as _, Hasher as _};
        self.people
            .iter()
            .map(|person| {
                let project = person.studio.borrow().state();
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                format!("{project:?}").hash(&mut hasher);
                let timeline = person.studio.borrow().timeline().presence.clone();
                format!(
                    "{}: {} tracks, {} items, project {:016x}; selected {} items, {} tracks, {} razor areas, time {:?}",
                    person.name,
                    project.tracks.len(),
                    project.items.all().len(),
                    hasher.finish(),
                    timeline.items.len(),
                    timeline.tracks.len(),
                    timeline.razor.len(),
                    timeline.time_selection.map(|range| (range.start, range.end))
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = self.engine.transport.execute(TransportAction::Stop);
    }
}

/// `person`'s window drawn for a frame, its tick having taken `tick` ms.
fn draw(person: &mut Person, now: f64, tick: f64) -> Frame {
    let ms = |d: std::time::Duration| d.as_secs_f64() * 1e3;
    let (work, resolve) = person.window.prepare(now);
    let Some((renderer, pixels)) = person.renderer.as_mut() else {
        // The scene painted, not rendered.
        let started = Instant::now();
        let mut scene = anyrender::NullScenePainter;
        person.window.paint_into(&mut scene);
        return Frame {
            tick,
            work: ms(work),
            resolve: ms(resolve),
            encode: ms(started.elapsed()),
            gpu: 0.0,
            raster: 0.0,
        };
    };
    let mut encode = std::time::Duration::ZERO;
    // What another window's widgets rendered isn't this one's.
    let _ = fts_audio_ui::widget::take_widget_nanos();
    let started = Instant::now();
    anyrender::ImageRenderer::render_to_vec(
        renderer,
        |painter| {
            let at = Instant::now();
            person.window.paint_into(painter);
            encode = at.elapsed();
        },
        pixels,
    );
    let gpu = started.elapsed().saturating_sub(encode);
    let raster = fts_audio_ui::widget::take_widget_nanos() as f64 / 1e6;
    Frame {
        tick,
        work: ms(work),
        resolve: ms(resolve),
        encode: ms(encode),
        gpu: ms(gpu),
        raster,
    }
}

/// A run's steps as text, one a line (`#` starts a comment), each for the
/// person named last with `as` (or before a colon: `Ana: press`):
///
/// ```text
/// join Cody Ana Sam             people joining, each with a window of their own
/// as Ana                        who the lines after are for
/// frames 30                     display frames go by
/// point 12.5 Kick/In            the pointer to 12.5 s on the track In in Kick
///                               (a track by name, its folders' before it when
///                               names repeat; "Hi Hat" quoted)
/// press / release / click       the main button
/// tap [data-clips-here]         what that is on, by its selector, pressed in the middle
/// drag 12.5 Kick 14 Kick 10     pressed there, carried there over 10 frames, let go
/// wheel -1 ctrl                 the wheel, keys held (ctrl, alt, shift)
/// key s                         a key pressed and let go, keys held after it
/// do {"action": "mixer.set_volume", "id": {"track": 3}, "gain": 0.5}
/// agent Mix {"action": "track.rename_track", "id": 3, "name": "Bass"}
///                               the same, run by the agent called Mix in this person's window
/// select-time 4 8               time 4 to 8 s selected
/// razor Kick 4 8                a razor area on Kick, 4 to 8 s
/// select-items Kick 0 30        the items on Kick within 0 to 30 s selected
/// marquee Kick Snare 0 30       the items on Kick to Snare within 0 to 30 s
/// select-tracks Kick Bass       those tracks selected
/// tracks                        every track with items, and how many, in the log
/// fold Keys open                a folder opened (or shut) in this person's view
/// scroll-to 280                 this person's view scrolled to 280 s
/// zoom 160                      this person's view at 160 pixels a second
/// rows 0.8                      the rows drawn 0.8 times the look's height
/// height Harp 120               a track 120 px tall (at a rows' zoom of 1), saved
/// show 285 "Violin 1"           scrolled across and down so that place is on screen
/// hold ctrl                     keys held for the moves and presses after (hold: none)
/// key-down Control / key-up Control   a key pressed and held, let go
/// expect-cursor Crosshair       the cursor the window shows where the pointer is
/// items "Violin 1"              a track's items, where each starts and ends, in the log
/// play / stop                   the engine's transport
/// sync 10                       everyone's copy the engine's, within 10 heartbeats
/// expect items 25491            this person's copy holds that many items
/// expect selected 6             this person has that many items selected
/// shot ana.png                  this person's window, pictured
/// setlist <songs> <setlists> <id>   songs and setlists kept there, setlist <id> opened (the windows follow)
/// settle                        frames until every window holds the engine's song (after a switch)
/// state run.txt                 what each copy holds, written (compare runs by it)
/// reset-counts                  what the windows' thread does counted from here
/// counts                        what it did since, in the log (each span by name;
///                               a component's render as render:Name)
/// expect-at-most render:MixerPanel 1   no more than that since the reset
/// ```
///
/// # Errors
/// The first line that couldn't be done, with its number.
pub fn script(harness: &mut Harness, text: &str, base: &Path) -> Result<(), String> {
    let mut who = String::new();
    for (number, line) in text.lines().enumerate() {
        let line = line.split_once('#').map_or(line, |(code, _)| code).trim();
        if line.is_empty() {
            continue;
        }
        let (person, step) = match line.split_once(':') {
            Some((person, step)) if !person.contains(' ') && !person.contains('{') => (person.trim().to_owned(), step.trim()),
            _ => (who.clone(), line),
        };
        let _span = tracing::info_span!("harness.step", line = number + 1, step).entered();
        harness
            .log
            .push(format!("{}: {step}", if person.is_empty() { "-" } else { &person }));
        if let Some(name) = step.strip_prefix("as ") {
            who = name.trim().to_owned();
            continue;
        }
        one(harness, &person, step, base).map_err(|why| format!("line {}: {step}: {why}", number + 1))?;
    }
    Ok(())
}

/// `step`'s words, a quoted one ("Hi Hat") as one.
fn split(step: &str) -> Vec<String> {
    let (mut words, mut word, mut quoted) = (Vec::new(), String::new(), false);
    for c in step.chars() {
        match c {
            '"' if !step.trim_start().starts_with("do ") => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
            }
            c => word.push(c),
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    words
}

/// The keys named among `words` (ctrl, alt, shift, meta), held.
fn held(words: &[&str]) -> blitz_traits::events::Modifiers {
    use blitz_traits::events::Modifiers;
    let mut held = Modifiers::empty();
    for word in words {
        match *word {
            "ctrl" => held |= Modifiers::CONTROL,
            "alt" => held |= Modifiers::ALT,
            "shift" => held |= Modifiers::SHIFT,
            "meta" => held |= Modifiers::META,
            _ => {}
        }
    }
    held
}

fn number(word: Option<&&str>, what: &str) -> Result<f64, String> {
    word.ok_or_else(|| format!("{what} missing"))?
        .parse()
        .map_err(|_| format!("{what} isn't a number"))
}

fn word<'a>(words: &[&'a str], at: usize, what: &str) -> Result<&'a str, String> {
    words.get(at).copied().ok_or_else(|| format!("{what} missing"))
}

/// The items on tracks `from` to `to` (in the project's order) within
/// `start` to `end` seconds, as `who` has them.
fn items_within(harness: &mut Harness, who: &str, (from, to): (&str, &str), (start, end): (f64, f64)) -> Result<Vec<item::ItemId>, String> {
    let (first, last) = (harness.track(who, from)?, harness.track(who, to)?);
    let person = harness.person(who)?;
    let project = person.studio.borrow().project();
    let order: Vec<track::TrackId> = project.tracks.all().iter().map(|track| track.id).collect();
    let (a, b) = (
        order.iter().position(|id| *id == first).unwrap_or(0),
        order.iter().position(|id| *id == last).unwrap_or(0),
    );
    let tracks = &order[a.min(b)..=a.max(b)];
    Ok(project
        .items
        .all()
        .iter()
        .filter(|item| tracks.contains(&item.track) && item.position < end && item.position + item.length > start)
        .map(|item| item.id)
        .collect())
}

/// One step of a script, for `who`.
fn one(harness: &mut Harness, who: &str, step: &str, base: &Path) -> Result<(), String> {
    use timeline::{Pick, Range, RazorArea, TimelineAction};
    let words = split(step);
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let rest = |n: usize| words.get(n..).unwrap_or_default();
    match words.first().copied().unwrap_or_default() {
        "join" => {
            for name in rest(1) {
                harness.join(name)?;
            }
            Ok(())
        }
        "frames" => {
            harness.frames(number(words.get(1), "how many")? as u32);
            Ok(())
        }
        "point" => harness.point(who, number(words.get(1), "seconds")?, word(&words, 2, "the track")?),
        "press" => harness.press(who),
        "release" => harness.release(who),
        "click" => {
            harness.press(who)?;
            harness.release(who)
        }
        "tap" => {
            let selector = step.strip_prefix("tap").unwrap_or_default().trim();
            let at = harness.person(who)?.window.middle(selector);
            harness.point_at(who, at.ok_or_else(|| format!("{selector} isn't on screen"))?)?;
            harness.press(who)?;
            harness.release(who)
        }
        "drag" => {
            let from = (number(words.get(1), "from")?, word(&words, 2, "from's track")?);
            let to = (number(words.get(3), "to")?, word(&words, 4, "to's track")?);
            let frames = words.get(5).map_or(Ok(10.0), |_| number(words.get(5), "frames"))?;
            harness.drag(who, from, to, frames as u32)
        }
        "wheel" => harness.wheel(who, number(words.get(1), "lines")?, held(rest(2))),
        "key" => harness.key(who, word(&words, 1, "the key")?, held(rest(2))),
        "do" => {
            let json = step.strip_prefix("do").unwrap_or_default().trim();
            harness.run(who, serde_json::from_str(json).map_err(|why| format!("not JSON: {why}"))?)
        }
        "agent" => {
            let agent = word(&words, 1, "the agent's name")?;
            let json = step.split_once(agent).map_or("", |(_, json)| json.trim());
            harness.run_by_agent(who, agent, serde_json::from_str(json).map_err(|why| format!("not JSON: {why}"))?)
        }
        "select-time" => {
            let range = Range {
                start: number(words.get(1), "start")?,
                end: number(words.get(2), "end")?,
            };
            harness.timeline(who, TimelineAction::SetTimeSelection { range: Some(range) })
        }
        "razor" => {
            let track = harness.track(who, word(&words, 1, "the track")?)?;
            let range = Range {
                start: number(words.get(2), "start")?,
                end: number(words.get(3), "end")?,
            };
            harness.timeline(
                who,
                TimelineAction::SetRazor {
                    areas: vec![RazorArea { track, range }],
                    how: Pick::Only,
                },
            )
        }
        "select-items" => {
            let track = word(&words, 1, "the track")?;
            let items = items_within(
                harness,
                who,
                (track, track),
                (number(words.get(2), "start")?, number(words.get(3), "end")?),
            )?;
            harness.timeline(who, TimelineAction::SelectItems { items, how: Pick::Only })
        }
        "marquee" => {
            let tracks = (word(&words, 1, "the first track")?, word(&words, 2, "the last track")?);
            let items = items_within(harness, who, tracks, (number(words.get(3), "start")?, number(words.get(4), "end")?))?;
            harness.timeline(who, TimelineAction::SelectItems { items, how: Pick::Only })
        }
        "select-tracks" => {
            let tracks = rest(1).iter().map(|name| harness.track(who, name)).collect::<Result<Vec<_>, _>>()?;
            harness.timeline(who, TimelineAction::SelectTracks { tracks, how: Pick::Only })
        }
        "reset-counts" => {
            let _ = crate::counts::take();
            harness.counted.clear();
            Ok(())
        }
        "counts" => {
            // Everything counted since the last reset, most first.
            let counted = harness.counted();
            let mut lines: Vec<(&String, &u64)> = counted.iter().collect();
            lines.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
            let lines: Vec<String> = lines.into_iter().map(|(name, n)| format!("  {n:>6} {name}")).collect();
            harness.log.extend(lines);
            Ok(())
        }
        "expect-at-most" => {
            let name = word(&words, 1, "what")?;
            let most = number(words.get(2), "how many")? as u64;
            let have = harness.counted().get(name).copied().unwrap_or(0);
            (have <= most)
                .then_some(())
                .ok_or_else(|| format!("{name} {have} times, at most {most}"))
        }
        "tracks" => {
            // Every track with items, and how many: what a script names.
            let person = harness.person(who)?;
            let project = person.studio.borrow().project();
            let lines: Vec<String> = project
                .tracks
                .all()
                .iter()
                .filter_map(|track| {
                    let items = project.items.on(track.id).count();
                    (items > 0).then(|| format!("  {} ({items} items)", track.name))
                })
                .collect();
            harness.log.extend(lines);
            Ok(())
        }
        "items" => {
            // A track's items: where each starts and ends, and its name.
            let track = harness.track(who, word(&words, 1, "the track")?)?;
            let person = harness.person(who)?;
            let project = person.studio.borrow().project();
            let lines: Vec<String> = project
                .items
                .on(track)
                .map(|item| {
                    format!(
                        "  {:.3} to {:.3}: {}",
                        item.position,
                        item.position + item.length,
                        timeline_view_model::item_name(item)
                    )
                })
                .collect();
            harness.log.extend(lines);
            Ok(())
        }
        "scroll-to" => harness.timeline(
            who,
            TimelineAction::ScrollTo {
                at: number(words.get(1), "seconds")?,
            },
        ),
        "zoom" => harness.timeline(
            who,
            TimelineAction::SetZoom {
                zoom: number(words.get(1), "pixels a second")?,
            },
        ),
        "rows" => harness.timeline(
            who,
            TimelineAction::SetRows {
                rows: number(words.get(1), "the rows' zoom")?,
            },
        ),
        "height" => {
            let track = harness.track(who, word(&words, 1, "the track")?)?;
            let height = number(words.get(2), "the height")?;
            // Saved with the song, as REAPER's track height is.
            harness.run(
                who,
                serde_json::json!({"action": "track.set_height", "id": track.0, "height": height.round() as u32}),
            )
        }
        "hold" => {
            // Keys held for the pointer's moves and presses after this.
            let held = held(rest(1));
            let person = harness.person(who)?;
            person.window.hold(held);
            Ok(())
        }
        "key-down" | "key-up" => {
            let key = word(&words, 1, "the key")?;
            let person = harness.person(who)?;
            if words[0] == "key-down" {
                person.window.key_down(key, now_ms());
            } else {
                person.window.key_up(key, now_ms());
            }
            Ok(())
        }
        "expect-cursor" => {
            let want = word(&words, 1, "the cursor")?;
            let person = harness.person(who)?;
            let have = person.window.cursor();
            (have.eq_ignore_ascii_case(want))
                .then_some(())
                .ok_or_else(|| format!("the cursor is {have}, not {want}"))
        }
        "show" => {
            // The view scrolled across to a little before the time and down
            // to the track's row, both: what a person scrolls to before
            // working there.
            let seconds = number(words.get(1), "seconds")?;
            let id = harness.track(who, word(&words, 2, "the track")?)?;
            let top = {
                let person = harness.person(who)?;
                let geometry = person.screen.geometry.borrow().clone().ok_or("the arrangement isn't drawn")?;
                geometry
                    .get(&format!("lane:{}", id.0))
                    .map(|lane| lane.rect.y)
                    .ok_or("its lane isn't drawn (in a shut folder?)")?
            };
            harness.timeline(
                who,
                TimelineAction::ScrollTo {
                    at: (seconds - 2.0).max(0.0),
                },
            )?;
            harness.timeline(
                who,
                TimelineAction::ScrollTracks {
                    top: (top - 40.0).max(0.0),
                },
            )?;
            harness.frames(5);
            Ok(())
        }
        "fold" => {
            let track = harness.track(who, word(&words, 1, "the folder")?)?;
            let folded = match word(&words, 2, "open or shut")? {
                "shut" => true,
                "open" => false,
                other => return Err(format!("open or shut, not {other}")),
            };
            harness.timeline(who, TimelineAction::FoldTrack { track, folded })
        }
        "play" => harness.transport(TransportAction::Play),
        "stop" => harness.transport(TransportAction::Stop),
        "sync" => harness.sync(words.get(1).map_or(Ok(10.0), |_| number(words.get(1), "rounds"))? as u32),
        "expect" => {
            let want = number(words.get(2), "the number")? as usize;
            let person = harness.person(who)?;
            let studio = person.studio.borrow();
            let have = match word(&words, 1, "what")? {
                "items" => studio.state().items.all().len(),
                "tracks" => studio.state().tracks.len(),
                "selected" => studio.timeline().presence.items.len(),
                other => return Err(format!("can't expect {other}")),
            };
            (have == want).then_some(()).ok_or_else(|| format!("{have}, not {want}"))
        }
        "shot" => harness.shot(who, &base.join(word(&words, 1, "the file")?)),
        "setlist" => harness.setlist(
            word(&words, 1, "the songs' folder")?,
            word(&words, 2, "the setlists' folder")?,
            word(&words, 3, "the setlist's id")?,
        ),
        "settle" => harness.settle_on_the_engines(),
        "state" => {
            let to = base.join(word(&words, 1, "the file")?);
            std::fs::write(&to, harness.state()).map_err(|why| format!("{}: {why}", to.display()))
        }
        other => Err(format!("no step called {other}")),
    }
}
