//! A big session opened as the app opens one, filmed off screen: the
//! splash drawn from the engine's load feed while the engine opens the
//! session on a thread of its own (as `studio <folder>` does), then
//! Studio's window, drawn once its copy has the whole project. The splash
//! and the window are the app's own (`loading-view`, `screen::App`); only
//! the desk they sit on is the film's.
//!
//! `studio-showcase loading <session folder>`. The clock is the wall's:
//! the film's times are the load's.

use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use actions::Request;
use carrier::ConnectionAction;
use dioxus::prelude::*;
use headless_window::{Headless, Picture};
use loading::{Opening, Progress, Stage, StageState};
use session::{Author, DeviceId, DeviceKind, PersonId, Role};
use studio_engine::{Config, Output};

use crate::{
    hub::Hub,
    screen::{App, Platform, WindowSize},
    studio::{Parts, Studio, Who},
};

/// The film's size: a desk the splash sits in the middle of, and the window.
pub const SIZE: (u32, u32) = (1280, 800);

/// A frame every this many milliseconds of the load.
const EVERY_MS: f64 = 100.0;

thread_local! {
    // layout:allow(static) the film's clock, read by the window through `Platform::now_ms`
    static STARTED: std::cell::OnceCell<Instant> = const { std::cell::OnceCell::new() };
}

fn now_ms() -> f64 {
    STARTED.with(|started| started.get_or_init(Instant::now).elapsed().as_secs_f64() * 1_000.0)
}

fn never() -> std::pin::Pin<Box<dyn std::future::Future<Output = ()>>> {
    Box::pin(std::future::pending())
}

/// What the film made, and when each thing happened (ms from the start).
pub struct Film {
    pub frames: Vec<Picture>,
    /// The splash nearest halfway through the audio: a still.
    pub mid_load: Option<Picture>,
    /// The window's first frame: a still.
    pub window: Option<Picture>,
    /// The splash first drawn (past the threshold).
    pub splash_ms: Option<f64>,
    /// The engine's open over.
    pub opened_ms: f64,
    /// The window's first frame, with the project in it.
    pub first_content_ms: f64,
    pub tracks: usize,
    pub items: usize,
    /// Each frame of the splash: when (ms from the start), the bar, the stage.
    pub timeline: Vec<(f64, f32, Stage)>,
    /// The load as it ended.
    pub progress: Option<Progress>,
}

/// Where the splash's signal is put once the desk's root has made it.
#[derive(Clone, Default)]
struct Slot(Rc<RefCell<Option<Signal<Option<Progress>>>>>);

/// The desk: the splash window in the middle, as a desktop shows it.
#[component]
fn Desk() -> Element {
    let slot: Slot = use_context();
    let progress = use_signal(|| None::<Progress>);
    slot.0.borrow_mut().replace(progress);
    let (w, h) = loading_view::WINDOW;
    rsx! {
        div { style: "position:fixed; inset:0; background:#101114; display:flex; align-items:center; justify-content:center;",
            if progress.read().is_some() {
                div { style: "position:relative; width:{w}px; height:{h}px; border-radius:10px; overflow:hidden; box-shadow:0 16px 48px rgba(0,0,0,0.6);",
                    loading_view::LoadingView { progress }
                }
            }
        }
    }
}

/// The splash, drawn as `feed` says now.
struct Splash {
    desk: Headless,
    progress: Signal<Option<Progress>>,
}

impl Splash {
    fn new() -> Result<Splash, String> {
        let slot = Slot::default();
        let vdom = VirtualDom::new(Desk).with_root_context(slot.clone());
        let mut desk = Headless::new(vdom, SIZE, now_ms());
        desk.settle(now_ms());
        let progress = (*slot.0.borrow()).ok_or("the desk didn't make its splash")?;
        Ok(Splash { desk, progress })
    }

    /// The desk as it is with `progress` on the splash (none: the empty desk).
    fn draw(&mut self, progress: Option<Progress>) -> Picture {
        let mut signal = self.progress;
        self.desk.in_runtime(|| signal.set(progress));
        let now = now_ms();
        self.desk.frame_cost(now);
        self.desk.settle(now);
        self.desk.pixels()
    }
}

/// Opening `folder` as the app opens one, filmed. `output`: the engine's
/// (`Null` plays as the app does with no sound card, streaming long files).
pub fn film(folder: &Path, output: Output) -> Result<Film, String> {
    let started = now_ms();
    let name = folder
        .file_name()
        .map_or_else(|| "Session".to_owned(), |name| name.to_string_lossy().into_owned());
    let engine = Arc::new(
        crate::start_engine(Config {
            output,
            capacity: 8192,
            ..Config::default()
        })
        .map_err(|why| format!("the engine: {why}"))?,
    );
    // The app's start: the load begun, the open on its way.
    engine.loading.begin(&name, Opening::Session);
    let opening = {
        let (engine, folder) = (engine.clone(), PathBuf::from(folder));
        std::thread::Builder::new()
            .name("open".into())
            .spawn(move || engine.open(&folder).map(|_| ()).map_err(|why| why.to_string()))
            .map_err(|why| why.to_string())?
    };
    let mut splash = Splash::new()?;
    let mut film = Film {
        frames: Vec::new(),
        mid_load: None,
        window: None,
        splash_ms: None,
        opened_ms: 0.0,
        first_content_ms: 0.0,
        timeline: Vec::new(),
        tracks: 0,
        items: 0,
        progress: None,
    };
    let mut nearest = f32::MAX;
    let mut frame = |film: &mut Film, splash: &mut Splash, last: &mut f64| {
        let now = now_ms();
        if now - *last < EVERY_MS {
            return;
        }
        let progress = engine.loading.progress();
        // Nothing until the threshold: a quick load shows no splash.
        let shows = now - started >= loading::SPLASH_AFTER_MS;
        if shows && film.splash_ms.is_none() {
            film.splash_ms = Some(now - started);
        }
        if let Some(progress) = &progress {
            film.timeline.push((now - started, progress.fraction(), progress.current_stage()));
        }
        // Kept in real time: a stretch with no look (one long step) holds
        // the frame before it for as long as it took.
        if let Some(held) = film.frames.last().cloned() {
            let missed = ((now - *last) / EVERY_MS) as usize;
            film.frames.extend(std::iter::repeat_n(held, missed.saturating_sub(1)));
        }
        *last = now;
        let picture = splash.draw(progress.clone().filter(|_| shows));
        // The still: the frame nearest halfway through the audio.
        if let Some(media) = progress
            .filter(|_| shows)
            .map(|progress| progress.stage(Stage::Media).clone())
            .filter(|media| media.state == StageState::Working && media.total > 0)
        {
            let off = (media.done as f32 / media.total as f32 - 0.5).abs();
            if off < nearest {
                nearest = off;
                film.mid_load = Some(picture.clone());
            }
        }
        film.frames.push(picture);
    };
    let mut last = now_ms() - EVERY_MS;
    while !opening.is_finished() {
        frame(&mut film, &mut splash, &mut last);
        std::thread::sleep(Duration::from_millis(5));
    }
    opening.join().map_err(|_| "the open panicked")??;
    film.opened_ms = now_ms() - started;
    // The window: its copy joined, caught up while the splash shows, then drawn.
    let network = studio_assembly::local_network()?;
    engine.set_session_network(network.network());
    let status = engine
        .run(Request {
            by: Author::LOCAL,
            action: ConnectionAction::Share.into(),
        })
        .map_err(|why| format!("the session: {why}"))?;
    let invite = carrier::Invite(
        status
            .as_ref()
            .and_then(|status| status["invite"].as_str())
            .ok_or("sharing gave no invite")?
            .to_owned(),
    );
    let hub = Rc::new(RefCell::new(Hub::alone(engine.clone())));
    let author = Author {
        person: PersonId(1),
        device: DeviceId(101),
    };
    let copy = studio_assembly::copy(author.peer());
    let parts = Parts {
        project: copy.project,
        shared: copy.shared,
        carrier: network
            .network()
            .connect(&invite, carrier::PeerId(author.peer()))
            .map_err(|why| format!("joining: {why}"))?,
        invite,
        transport: engine.transport.clone(),
    };
    let who = Who {
        author,
        name: "You".into(),
        role: Role::Member,
        device: DeviceKind::Desktop,
    };
    let studio = Rc::new(RefCell::new(Studio::new(who, parts, now_ms())));
    crate::opening::catch_up(
        std::slice::from_ref(&studio),
        &hub,
        &engine,
        now_ms,
        Duration::from_secs(120),
        || frame(&mut film, &mut splash, &mut last),
    );
    engine.loading.finish();
    film.progress = engine.loading.progress();
    let platform = Platform {
        kind: "headless",
        studio: studio.clone(),
        hub: Some(hub.clone()),
        now_ms,
        next_frame: never,
        screen: Rc::new(RefCell::new(None)),
        screenset: "Session".into(),
        presents: false,
        keeps_time: true,
        themes: None,
        keymaps: None,
        control: None,
        home: None,
    };
    let slot = platform.screen.clone();
    let vdom = VirtualDom::new(App)
        .with_root_context(platform)
        .with_root_context(WindowSize(SIZE.0, SIZE.1));
    let mut window = Headless::new(vdom, SIZE, now_ms());
    let screen = slot.borrow().clone().ok_or("the window didn't build its screen")?;
    // Its first frame, as the window draws it (the canvases learn their size).
    window.frame_cost(now_ms());
    window.settle(now_ms());
    film.first_content_ms = now_ms() - started;
    // The splash stays up until then.
    if let Some(held) = film.frames.last().cloned() {
        film.frames
            .extend(std::iter::repeat_n(held, ((now_ms() - last) / EVERY_MS) as usize));
    }
    let project = studio.borrow().project();
    (film.tracks, film.items) = (project.tracks.len(), project.items.all().len());
    // A second of the window, as it settles (the splash gone).
    for _ in 0..10 {
        window.in_runtime(|| screen.tick());
        window.frame_cost(now_ms());
        window.settle(now_ms());
        let picture = window.pixels();
        film.window.get_or_insert_with(|| picture.clone());
        film.frames.push(picture);
    }
    let _ = engine.run(Request {
        by: Author::LOCAL,
        action: ConnectionAction::Disconnect.into(),
    });
    Ok(film)
}

impl Film {
    /// What happened when, as a line.
    pub fn line(&self) -> String {
        let problems = self.progress.as_ref().map_or(0, Progress::problem_count);
        format!(
            "{} tracks, {} items: splash at {}, the engine's open over at {:.0} ms, the window's first frame (the project in it) at {:.0} ms; {problems} problems; {} frames",
            self.tracks,
            self.items,
            self.splash_ms
                .map_or_else(|| "never (quicker than the threshold)".to_owned(), |ms| format!("{ms:.0} ms")),
            self.opened_ms,
            self.first_content_ms,
            self.frames.len()
        )
    }
}
