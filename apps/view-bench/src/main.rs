//! One view in a window, fast to build, with no engine.
//!
//! ```text
//! view-bench <arrangement | mixer | progress | transport | video | signal>
//!            [--fixture <empty | one-track | song | stress | guitar | vocal | synth>]   (song unless given)
//!            [--session <folder | file.session | file.rpp>]
//!            [--windowed]   (the whole screen unless given)
//!            [--headless [--frames <n>]]
//! ```
//!
//! What it shows is in memory (a `view-fixtures` desk): every edit is
//! applied with the contracts' own rules, undo included. `--session` reads
//! a session folder's `.session` text, or a REAPER project, into it. To
//! drive the view from a running Studio, `view-bench-join`.

mod opening;

use std::{cell::RefCell, process::ExitCode, rc::Rc, sync::OnceLock, time::Instant};

use view_shell::Host;

// layout:allow(static) the app's clock starts once, when the program does
static STARTED: OnceLock<Instant> = OnceLock::new();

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
            eprintln!("view-bench: {why}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<(), String> {
    let options = opening::Options::parse(args)?;
    let desk = opening::desk(&options.from, &|path| std::fs::read_to_string(path), &|folder| list(folder))?;
    let title = format!("{} · {}", options.view.name(), options.from.label());
    let host = Host {
        windowed: options.windowed,
        ..Host::new(Rc::new(RefCell::new(desk)), options.view, now_ms, view_shell::never)
    };
    if options.headless {
        let report = view_shell::headless(host, options.frames, &|| {
            std::thread::sleep(std::time::Duration::from_micros(16_667))
        });
        println!("{report}");
        return Ok(());
    }
    window(host, &title)
}

#[cfg(feature = "window")]
fn window(host: Host, title: &str) -> Result<(), String> {
    view_shell::window::open(host, title);
    Ok(())
}

#[cfg(not(feature = "window"))]
fn window(_: Host, _: &str) -> Result<(), String> {
    Err("built without the window: --headless, or build with the `window` feature".into())
}

fn list(folder: &std::path::Path) -> std::io::Result<Vec<std::path::PathBuf>> {
    std::fs::read_dir(folder)?.map(|entry| entry.map(|entry| entry.path())).collect()
}

fn now_ms() -> f64 {
    STARTED.get_or_init(Instant::now).elapsed().as_secs_f64() * 1_000.0
}
