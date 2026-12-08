//! One view, joined to a running Studio's session as one more person.
//!
//! ```text
//! studio                                   # prints: the session is at 127.0.0.1:<port>
//! view-bench-join <arrangement | mixer | progress | transport> --join 127.0.0.1:<port> [--name <who>]
//! ```
//!
//! The view under work is driven by the real session: the project as the
//! engine holds it, everyone's edits as they make them, their selections in
//! their colours; its own edits go to everyone, and the engine plays them.
//! It links no engine: a copy of the project and the loopback carrier,
//! named by `studio-assembly`, as `studio --join` has them.

mod joined;

use std::{cell::RefCell, net::SocketAddr, process::ExitCode, rc::Rc, sync::OnceLock, time::Instant};

use session::{Author, DeviceId, PersonId};
use view_shell::{Host, View};

// layout:allow(static) the app's clock starts once, when the program does
static STARTED: OnceLock<Instant> = OnceLock::new();

const USAGE: &str = "view-bench-join <arrangement | mixer | progress | transport> --join 127.0.0.1:<port> [--name <who>]";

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
            eprintln!("view-bench-join: {why}");
            ExitCode::FAILURE
        }
    }
}

struct Options {
    view: View,
    at: SocketAddr,
    name: String,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let (mut view, mut at, mut name) = (None, None, "Bench".to_owned());
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--join" => {
                at = Some(
                    args.next()
                        .and_then(|at| at.parse().ok())
                        .ok_or("--join takes the address studio printed, 127.0.0.1:<port>")?,
                )
            }
            "--name" => name = args.next().cloned().ok_or("--name takes a name")?,
            flag if flag.starts_with("--") => return Err(format!("{flag}? {USAGE}")),
            other => view = Some(View::parse(other).ok_or(format!("no view called {other}: {USAGE}"))?),
        }
    }
    Ok(Options {
        view: view.ok_or(USAGE)?,
        at: at.ok_or(USAGE)?,
        name,
    })
}

fn run(args: &[String]) -> Result<(), String> {
    let options = parse(args)?;
    let seed = seed();
    let author = Author {
        person: PersonId(seed),
        device: DeviceId(seed.wrapping_add(1)),
    };
    let copy = studio_assembly::copy(author.peer());
    let carrier =
        studio_assembly::join(options.at, author.peer()).map_err(|why| format!("joining the session at {}: {why}", options.at))?;
    let joined = joined::Joined::new(author, options.name.clone(), copy.project, copy.shared, carrier, now_ms());
    let title = format!("{} · joined {}", options.view.name(), options.at);
    let host = Host::new(Rc::new(RefCell::new(joined)), options.view, now_ms, view_shell::never);
    view_shell::window::open(host, &title);
    Ok(())
}

/// A number no other person in the session has: the process id and the
/// clock, through the standard library's random hash keys.
fn seed() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u32(std::process::id());
    hasher.finish() >> 8
}

fn now_ms() -> f64 {
    STARTED.get_or_init(Instant::now).elapsed().as_secs_f64() * 1_000.0
}
