//! Studio: a window with the transport, the arrangement and the mixer.
//!
//! ```text
//! studio [<session folder | song.rpp>] [--people 2] [--offline] [--headless]
//! studio <a song old Studio saved> --import-to <new session folder> [...]
//! studio --join 127.0.0.1:<port> [--people 2] [--offline] [--headless]
//! … [--screenset <n|name>] 3 Session (what one person opens on), 4 Mix,
//!                         5 Edit, or Collaborate (the thin track panel;
//!                         what two or more people open on)
//! ```
//!
//! Every studio hosts its session on a free port of 127.0.0.1 and says
//! which; another studio on this machine joins it with `--join`, and its
//! windows edit the same project (its engine is in the session too, and
//! plays what everyone sees).
//!
//! A folder that isn't there is made a new session; a `.rpp` is imported
//! into a new, unsaved one. A song old Studio saved opens only by
//! importing it, a choice: `--import-to` names the new session folder it
//! is made into (the old song is left as it is); without it, Studio says
//! so and opens nothing. `--people 2` opens a second window, a second
//! person on the same project (their own undo, their pointer in the other
//! window). `--offline` renders nowhere instead of the sound card.
//! `--headless` (and any build without the `window` feature) draws the
//! window off screen for two seconds and prints what it showed.

#[cfg(feature = "window")]
mod native;

use std::{
    cell::RefCell,
    net::SocketAddr,
    path::{Path, PathBuf},
    process::ExitCode,
    rc::Rc,
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

use account::Accounts as _;
use actions::Request;
use carrier::{ConnectionAction, Invite};
use session::{Author, DeviceId, DeviceKind, Role};
use studio::{
    hub::Hub,
    screen::Platform,
    studio::{Parts, Studio, Who},
};
use studio_engine::{Config, Engine, Open, Output};

/// The names the windows open as, in order.
const PEOPLE: [&str; 4] = ["You", "Guest", "Third", "Fourth"];

// layout:allow(static) the app's clock starts once, when the program does
static STARTED: OnceLock<Instant> = OnceLock::new();

struct Options {
    path: Option<PathBuf>,
    /// Join the session hosted at this address instead of hosting one.
    join: Option<SocketAddr>,
    people: usize,
    screenset: Option<String>,
    output: Output,
    headless: bool,
    /// Where a song old Studio saved is imported to, if it's one.
    import_to: Option<PathBuf>,
}

impl Options {
    fn parse(args: &[String]) -> Result<Options, String> {
        let mut options = Options {
            path: None,
            join: None,
            people: 1,
            screenset: None,
            output: Output::SoundCard,
            headless: !cfg!(feature = "window"),
            import_to: None,
        };
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--people" => {
                    let people = args.next().and_then(|n| n.parse().ok()).filter(|n| (1..=PEOPLE.len()).contains(n));
                    options.people = people.ok_or(format!("--people takes 1 to {}", PEOPLE.len()))?;
                }
                "--offline" => options.output = Output::Offline,
                "--screenset" => {
                    options.screenset = Some(args.next().cloned().ok_or("--screenset takes a screenset's number or name (3 Session, 4 Mix, 5 Edit, Collaborate)")?);
                }
                "--join" => {
                    let at = args.next().and_then(|at| at.parse().ok());
                    options.join = Some(at.ok_or("--join takes the address another studio said, 127.0.0.1:<port>")?);
                }
                "--headless" => options.headless = true,
                "--import-to" => {
                    let to = args.next().map(PathBuf::from);
                    options.import_to = Some(to.ok_or("--import-to takes the new session folder an old Studio song is imported into")?);
                }
                flag if flag.starts_with("--") => {
                    return Err(format!("{flag}? studio [<session folder | song.rpp>] [--import-to <folder>] [--people 2] [--offline] [--headless]"));
                }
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
    match run(&args, &|name| std::env::var(name).ok()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("studio: {why}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String], env: &dyn Fn(&str) -> Option<String>) -> Result<(), String> {
    let options = Options::parse(args)?;
    let engine = Arc::new(start(options.output)?);
    // The configuration, read once: where the songs and setlists are, who one is.
    let (config, accounts) = studio::library::open(&engine, env, &studio::library::platform(), &studio::library::read_file)
        .map_err(|why| format!("the configuration: {why}"))?;
    eprintln!("studio: songs in {}, setlists in {}", config.songs.display(), config.setlists.display());
    // The MIDI ports open, and the surfaces and the transport link ticked,
    // for as long as the app runs.
    let _devices = studio::devices::start(&engine);
    // This process's own numbers: nobody else's person, device or engine
    // is the same, in this session or one it joins.
    let seed = process_seed();
    // The engine shares its session (a relay on 127.0.0.1), or joins the
    // one asked for: its own `connection.*` actions, as any client's.
    engine.set_session_network(studio_assembly::network());
    let connect = match options.join {
        Some(at) => ConnectionAction::Connect { invite: Invite(at.to_string()) },
        None => {
            if let Some(path) = &options.path {
                open(&engine, path, options.import_to.as_deref())?;
            }
            ConnectionAction::Share
        }
    };
    let status = engine
        .run(Request {
            by: Author::LOCAL,
            action: connect.into(),
        })
        .map_err(|why| format!("the session: {why}"))?;
    let at: SocketAddr = match options.join {
        Some(at) => at,
        None => {
            let invite = status.as_ref().and_then(|status| status["invite"].as_str()).ok_or("sharing gave no invite")?;
            let at = invite.parse().map_err(|_| format!("the invite {invite} isn't an address"))?;
            println!("studio: the session is at {at}; another studio joins with `studio --join {at}`");
            at
        }
    };
    let carrier = |peer: u64| studio_assembly::join(at, peer).map_err(|why| format!("joining the session at {at}: {why}"));
    let hub = Rc::new(RefCell::new(Hub::alone(engine.clone())));
    let me = accounts.state();
    let platforms = (0..options.people)
        .map(|n| {
            // The first window is me, as the account says; the others stand in.
            let (person, name) = studio::library::window(&me, n, seed, PEOPLE[n]);
            let author = Author {
                person,
                device: DeviceId(seed.wrapping_add(100 + n as u64)),
            };
            let copy = studio_assembly::copy(author.peer());
            let parts = Parts {
                project: copy.project,
                shared: copy.shared,
                carrier: carrier(author.peer())?,
                invite: Invite(at.to_string()),
                transport: engine.transport.clone(),
            };
            let who = Who {
                author,
                name: if options.join.is_some() { format!("{name} (joined)") } else { name },
                role: Role::Member,
                device: DeviceKind::Desktop,
            };
            Ok(Platform {
                kind: if options.headless { "headless" } else { "desktop" },
                studio: {
                    let mut studio = Studio::new(who, parts, now_ms());
                    // The record button records through this process's engine.
                    studio.set_recorder(engine.clone());
                    Rc::new(RefCell::new(studio))
                },
                // Each window's frame loop takes in what arrived for the engine too.
                hub: Some(hub.clone()),
                now_ms,
                // Headless, the frames are ticked by hand (`headless`), not by a timer.
                next_frame: if options.headless { never } else { next_frame },
                screen: Rc::new(RefCell::new(None)),
                // The main window's host counts what it presents (`native.rs`).
                presents: false,
                themes: Some(config.themes.clone()),
                // Several people: the set with the thin track panel, more timeline.
                screenset: options.screenset.clone().unwrap_or_else(|| {
                    (if options.people > 1 || options.join.is_some() { studio::studio::COLLABORATE } else { "Session" }).to_owned()
                }),
            })
        })
        .collect::<Result<Vec<Platform>, String>>()?;
    if options.headless {
        return headless(&platforms, &engine);
    }
    #[cfg(feature = "window")]
    native::run(platforms);
    // The relay lives as long as the engine's host shares it: the session
    // ends with the process.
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
/// engine imports; a song old Studio saved, imported into `import_to` when
/// it's given, and refused (the import offered) when it isn't.
fn open(engine: &Engine, path: &Path, import_to: Option<&Path>) -> Result<(), String> {
    if let Some(to) = import_to {
        let report = engine.import_old_session(path, to).map_err(|why| why.to_string())?;
        eprintln!(
            "studio: imported {} ({}) into {}: {} actions; {} things it holds aren't carried yet",
            path.display(),
            report.format,
            report.folder,
            report.actions,
            report.not_carried.len()
        );
        for note in &report.not_carried {
            eprintln!("studio:   {}: {}", note.place, note.said);
        }
        return Ok(());
    }
    if !path.exists() && path.extension().is_none() {
        engine.new_session(path).map_err(|why| why.to_string())?;
        eprintln!("studio: a new session in {}", path.display());
        return Ok(());
    }
    match engine.open(path) {
        Ok(Open::Session(how, actions)) => eprintln!("studio: opened {} ({how:?}, {actions} actions from its text)", path.display()),
        Ok(Open::Imported(not_carried)) => {
            eprintln!("studio: imported {} ({} things it holds aren't carried yet)", path.display(), not_carried.len());
        }
        Err(why @ studio_engine::OpenError::OldSession { .. }) => {
            return Err(format!("{why}; or run Studio again with `--import-to <new session folder>`"));
        }
        Err(why) => return Err(why.to_string()),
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

/// A number no other studio on this machine has now: the process id and
/// the clock, through the standard library's random hash keys.
fn process_seed() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u32(std::process::id());
    hasher.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_nanos()));
    // Room for a few people above it.
    hasher.finish() >> 8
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
