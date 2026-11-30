//! Studio: a window with the transport, the arrangement and the mixer.
//!
//! ```text
//! studio [<session folder | song.rpp>] [--people 2] [--offline] [--headless]
//! ```
//!
//! A folder that isn't there is made a new session; a `.rpp` is imported
//! into a new, unsaved one. `--people 2` opens a second window, a second
//! person on the same project (their own undo, their pointer in the other
//! window). `--offline` renders nowhere instead of the sound card.
//! `--headless` (and any build without the `window` feature) draws the
//! window off screen for two seconds and prints what it showed.

#[cfg(feature = "window")]
mod native;

use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    process::ExitCode,
    rc::Rc,
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

use session::{Author, DeviceId, DeviceKind, PersonId, Role};
use studio::{
    hub::Hub,
    screen::Platform,
    studio::{Parts, Studio, Who},
};
use studio_engine::{Config, Engine, Open, Output};

/// Whoever the engine is in the session.
const ENGINE: Author = Author {
    person: PersonId(0),
    device: DeviceId(1),
};

/// The names the windows open as, in order.
const PEOPLE: [&str; 4] = ["You", "Guest", "Third", "Fourth"];

// layout:allow(static) the app's clock starts once, when the program does
static STARTED: OnceLock<Instant> = OnceLock::new();

struct Options {
    path: Option<PathBuf>,
    people: usize,
    output: Output,
    headless: bool,
}

impl Options {
    fn parse(args: &[String]) -> Result<Options, String> {
        let mut options = Options {
            path: None,
            people: 1,
            output: Output::SoundCard,
            headless: !cfg!(feature = "window"),
        };
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--people" => {
                    let people = args.next().and_then(|n| n.parse().ok()).filter(|n| (1..=PEOPLE.len()).contains(n));
                    options.people = people.ok_or(format!("--people takes 1 to {}", PEOPLE.len()))?;
                }
                "--offline" => options.output = Output::Offline,
                "--headless" => options.headless = true,
                flag if flag.starts_with("--") => return Err(format!("{flag}? studio [<session folder | song.rpp>] [--people 2] [--offline] [--headless]")),
                "" => {}
                path => options.path = Some(PathBuf::from(path)),
            }
        }
        Ok(options)
    }
}

fn main() -> ExitCode {
    STARTED.get_or_init(Instant::now);
    // First, so everything after it is traced.
    let _telemetry = match telemetry::setup::init(env!("CARGO_PKG_NAME")) {
        Ok(telemetry) => telemetry,
        Err(why) => {
            eprintln!("{why}");
            return ExitCode::FAILURE;
        }
    };
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("studio: {why}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<(), String> {
    let options = Options::parse(args)?;
    let engine = Arc::new(start(options.output)?);
    if let Some(path) = &options.path {
        open(&engine, path)?;
    }
    let network = studio_assembly::network(0);
    let copy = studio_assembly::copy(ENGINE.peer());
    let hub = Rc::new(RefCell::new(Hub::new(
        engine.clone(),
        copy.project,
        copy.shared,
        studio_assembly::join(&network, ENGINE.peer()),
    )));
    let platforms: Vec<Platform> = (0..options.people)
        .map(|n| {
            let author = Author {
                person: PersonId(n as u64 + 1),
                device: DeviceId(100 + n as u64),
            };
            let copy = studio_assembly::copy(author.peer());
            let parts = Parts {
                project: copy.project,
                shared: copy.shared,
                carrier: studio_assembly::join(&network, author.peer()),
                transport: engine.transport.clone(),
            };
            let who = Who {
                author,
                name: PEOPLE[n].into(),
                role: Role::Member,
                device: DeviceKind::Desktop,
            };
            Platform {
                kind: if options.headless { "headless" } else { "desktop" },
                studio: Rc::new(RefCell::new(Studio::new(who, parts, now_ms()))),
                // Each window's frame loop takes in what arrived for the engine too.
                hub: Some(hub.clone()),
                now_ms,
                // Headless, the frames are ticked by hand (`headless`), not by a timer.
                next_frame: if options.headless { never } else { next_frame },
                screen: Rc::new(RefCell::new(None)),
            }
        })
        .collect();
    if options.headless {
        return headless(&platforms, &engine);
    }
    #[cfg(feature = "window")]
    native::run(platforms);
    Ok(())
}

/// The engine, on the sound card or offline. Without a sound card it runs
/// offline, and says so.
fn start(output: Output) -> Result<Engine, String> {
    let started = studio_engine::start(Config {
        output,
        ..Config::default()
    });
    match (started, output) {
        (Ok(engine), _) => Ok(engine),
        (Err(why), Output::SoundCard) => {
            eprintln!("studio: no sound card ({why}); rendering offline instead");
            start(Output::Offline)
        }
        (Err(why), Output::Offline) => Err(why.to_string()),
    }
}

/// Open `path`: a session folder (made if it isn't there), or a file the
/// engine imports.
fn open(engine: &Engine, path: &Path) -> Result<(), String> {
    if !path.exists() && path.extension().is_none() {
        engine.new_session(path).map_err(|why| why.to_string())?;
        eprintln!("studio: a new session in {}", path.display());
        return Ok(());
    }
    match engine.open(path).map_err(|why| why.to_string())? {
        Open::Session(how, actions) => eprintln!("studio: opened {} ({how:?}, {actions} actions from its text)", path.display()),
        Open::Imported(not_carried) => {
            eprintln!("studio: imported {} ({} things it holds aren't carried yet)", path.display(), not_carried.len());
        }
    }
    Ok(())
}

/// Draw each window off screen for two seconds of real frames, and print
/// what it showed and how it performed.
fn headless(platforms: &[Platform], engine: &Engine) -> Result<(), String> {
    use dioxus::prelude::*;
    for platform in platforms {
        let mut dom = VirtualDom::new(studio::screen::App).with_root_context(platform.clone());
        dom.rebuild_in_place();
        let screen = platform.screen.borrow().clone().ok_or("the window didn't build")?;
        let mut perf = None;
        for _ in 0..125 {
            std::thread::sleep(Duration::from_micros(16_667));
            dom.in_runtime(|| screen.tick());
            dom.render_immediate(&mut dioxus::dioxus_vdom::NoOpMutations);
            perf = dom.in_runtime(|| screen.perf.peek().clone()).or(perf);
        }
        let studio = platform.studio.borrow();
        let project = studio.project();
        println!(
            "{}: {} tracks, {} items, {} regions; {} others here; {}",
            studio.who().name,
            project.tracks.len(),
            project.items.all().len(),
            project.marks.regions().len(),
            studio.others().len(),
            perf.map_or_else(|| "no report".to_owned(), |perf| perf.line())
        );
    }
    println!("engine: {}, {:?}", engine.device_name(), engine.device_status());
    Ok(())
}

fn now_ms() -> f64 {
    STARTED.get_or_init(Instant::now).elapsed().as_secs_f64() * 1_000.0
}

fn never() -> std::pin::Pin<Box<dyn std::future::Future<Output = ()>>> {
    Box::pin(std::future::pending())
}

/// Blitz doesn't say when it refreshes, so the window ticks at 60 Hz.
fn next_frame() -> std::pin::Pin<Box<dyn std::future::Future<Output = ()>>> {
    Box::pin(futures_timer::Delay::new(Duration::from_micros(16_667)))
}
