//! Opening a session in the app: its windows given the project before any
//! is shown, each reported to the load (`loading`'s Windows stage). The
//! app's start (`main.rs`'s splash) and the loading film run [`catch_up`];
//! an open inside a running window (a project from Home, a setlist's song)
//! is an [`InWindow`]: the engine's part on a thread of its own while the
//! window keeps drawing, [`OpeningOver`] laid over it as it goes.

use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

use dioxus::prelude::*;
use loading::{Opening, Progress, Report, Stage};
use project::Project as _;
use studio_engine::Engine;

use crate::{hub::Hub, studio::Studio};

/// Every window given the project the engine opened, before any is shown:
/// each reported to the load as it has it. Gives up after `within`
/// (the windows then open as they are, and take the rest in as they run).
/// `between` runs between looks (the loading film draws the splash there).
pub fn catch_up(
    studios: &[Rc<RefCell<Studio>>],
    hub: &Rc<RefCell<Hub>>,
    engine: &Engine,
    now_ms: fn() -> f64,
    within: Duration,
    mut between: impl FnMut(),
) {
    let _span = tracing::info_span!("windows.catch_up", windows = studios.len()).entered();
    let want = engine.project.state();
    let (tracks, items) = (want.tracks.len(), want.items.all().len());
    drop(want);
    engine.loading.report(Report::Stage {
        stage: Stage::Windows,
        total: studios.len() as u64,
    });
    if let Some(first) = studios.first() {
        engine.loading.report(Report::Working {
            stage: Stage::Windows,
            name: first.borrow().who().name.clone(),
        });
    }
    let deadline = Instant::now() + within;
    let mut ready = vec![false; studios.len()];
    while ready.iter().any(|ready| !ready) && Instant::now() < deadline {
        hub.borrow_mut().receive(now_ms());
        for (studio, ready) in studios.iter().zip(ready.iter_mut()).filter(|(_, ready)| !**ready) {
            studio.borrow_mut().receive(now_ms());
            if has_all(&studio.borrow(), (tracks, items)) {
                *ready = true;
                engine.loading.item_once(Stage::Windows, &studio.borrow().who().name, 0);
            }
        }
        between();
        std::thread::sleep(Duration::from_millis(5));
    }
    if ready.iter().any(|ready| !ready) {
        tracing::warn!(
            within_s = within.as_secs(),
            "the windows open before they had the whole project: they take the rest in as they run"
        );
    }
}

/// The engine's project's size: its tracks and items, what a window's copy
/// has all of once it has as many.
fn size_of(engine: &Engine) -> (usize, usize) {
    let state = engine.project.state();
    (state.tracks.len(), state.items.all().len())
}

/// Whether `studio`'s copy has as many tracks and items as `want`.
fn has_all(studio: &Studio, want: (usize, usize)) -> bool {
    let has = studio.project();
    (has.tracks.len(), has.items.all().len()) == want
}

/// How long the windows are waited for after an open, before the load is
/// called over anyway (they take the rest in as they run).
const WINDOWS_WITHIN: Duration = Duration::from_secs(60);

/// What the window does once the engine's part of an open is done, on the
/// window's thread: the windows told to follow, the project noted.
pub type Then = Box<dyn FnOnce(&mut Hub, f64) -> Result<(), String>>;

/// An open inside a running window: the engine's part on a thread of its
/// own, the rest on the window's thread when it's done, then the windows
/// caught up before the load finishes. Stepped each frame ([`Hub::step_opening`]).
pub struct InWindow {
    name: String,
    state: State,
}

enum State {
    /// The engine opening, on its own thread.
    Opening {
        thread: std::thread::JoinHandle<Result<(), String>>,
        then: Then,
    },
    /// Opened: the windows taking the project in.
    CatchingUp { want: (usize, usize), until: Instant },
}

/// Where an open is after a step.
pub enum Step {
    Going(InWindow),
    /// Over: opened and every window with the project, or why not.
    Done(Result<(), String>),
}

impl InWindow {
    /// `work` begun on a thread of its own as a load of `name` (the engine
    /// reports into the load begun here; the app finishes it).
    ///
    /// # Errors
    ///
    /// No thread to open on.
    pub fn start(
        engine: &std::sync::Arc<Engine>,
        name: &str,
        opening: Opening,
        work: impl FnOnce(&Engine) -> Result<(), String> + Send + 'static,
        then: Then,
    ) -> Result<InWindow, String> {
        engine.loading.begin(name, opening);
        let engine = engine.clone();
        let thread = std::thread::Builder::new()
            .name("open".into())
            .spawn(move || work(&engine))
            .map_err(|why| format!("no thread to open on: {why}"))?;
        Ok(InWindow {
            name: name.to_owned(),
            state: State::Opening { thread, then },
        })
    }

    /// What's being opened.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Whether the engine is still opening it: the windows don't follow
    /// a session half open.
    pub fn engine_working(&self) -> bool {
        matches!(self.state, State::Opening { .. })
    }

    /// One look, from a frame of a window: the open done on its thread
    /// finished on this one, or the windows looked at.
    pub fn step(self, hub: &mut Hub, now_ms: f64) -> Step {
        let engine = hub.engine().clone();
        let over = |result: Result<(), String>| {
            engine.loading.finish();
            Step::Done(result)
        };
        match self.state {
            State::Opening { thread, then } => {
                if !thread.is_finished() {
                    return Step::Going(InWindow {
                        name: self.name,
                        state: State::Opening { thread, then },
                    });
                }
                let opened = thread.join().unwrap_or_else(|_| Err(format!("opening {} stopped", self.name)));
                if let Err(why) = opened.and_then(|()| then(hub, now_ms)) {
                    return over(Err(why));
                }
                let windows = hub.following_studios();
                engine.loading.report(Report::Stage {
                    stage: Stage::Windows,
                    total: windows.len() as u64,
                });
                if let Some(first) = windows.first().and_then(|studio| studio.try_borrow().ok()) {
                    engine.loading.report(Report::Working {
                        stage: Stage::Windows,
                        name: first.who().name.clone(),
                    });
                }
                Step::Going(InWindow {
                    name: self.name,
                    state: State::CatchingUp {
                        want: size_of(&engine),
                        until: Instant::now() + WINDOWS_WITHIN,
                    },
                })
            }
            State::CatchingUp { want, until } => {
                let mut ready = true;
                for studio in hub.following_studios() {
                    match studio.try_borrow() {
                        Ok(studio) if has_all(&studio, want) => engine.loading.item_once(Stage::Windows, &studio.who().name, 0),
                        _ => ready = false,
                    }
                }
                if ready || Instant::now() >= until {
                    return over(Ok(()));
                }
                Step::Going(InWindow {
                    name: self.name,
                    state: State::CatchingUp { want, until },
                })
            }
        }
    }
}

/// The load of an open inside this window, laid over it while it runs
/// (past the splash's threshold): `loading_view::LoadingOver`. Nothing
/// otherwise, the app's own start included (its load is over before any
/// window shows).
#[component]
pub fn OpeningOver() -> Element {
    let platform: crate::screen::Platform = use_context();
    let mut progress = use_signal(|| None::<Progress>);
    let next_frame = platform.next_frame;
    use_future(move || {
        let hub = platform.hub.clone();
        async move {
            let Some(hub) = hub else { return };
            loop {
                next_frame().await;
                let Ok(hub) = hub.try_borrow() else { continue };
                if !hub.opening_in_window() && progress.peek().is_none() {
                    continue;
                }
                let feed = &hub.engine().loading;
                let shown = hub
                    .opening_in_window()
                    .then(|| feed.progress())
                    .flatten()
                    .filter(|load| loading::splash_shows(load, feed.now_ms()));
                if *progress.peek() != shown {
                    progress.set(shown);
                }
            }
        }
    });
    let product = crate::launch::product();
    rsx! { loading_view::LoadingOver { progress, app: product.name(), brief: product == crate::launch::Product::Ignition } }
}
