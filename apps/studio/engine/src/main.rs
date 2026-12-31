//! The engine process, and the command line that talks to it.
//!
//! ```text
//! engine [serve] [--addr 127.0.0.1:7410] [--output card|offline] [--block 256] [--dmx on] [--midi] [--token-file <file>]
//! engine play | record | stop | seek <seconds> | status | stats   (stop ends a recording, its takes in)
//! engine new <folder>                               a new session folder, opened
//! engine open <folder>                               a session folder: its history, and its
//!                                                    `.session` text imported on top if edited
//! engine open <song.rpp|song.json>                  a REAPER project or a description, imported as
//!                                                    one step; prints what the file holds that isn't carried
//! engine save                                        the session's text, <folder>/<name>.session
//! engine import <file.session>                       session text, its differences as one undo step
//! engine render [--seconds <n>] --out <file.wav>    the next n seconds, or the whole song (offline only)
//! engine do <action> [field=value…]                   any action, e.g. `do set_tempo bpm=90`,
//!                                                    `do add_track 'track={"id":1,"name":"Kick"}'`
//! engine actions                                     every action: name, contract, effect, permission
//! ```
//!
//! `serve` runs the engine and serves it over HTTP (routes in `http.rs`) and
//! MCP (`POST /mcp`). Every other command is a client of a running engine,
//! at `STUDIO_ENGINE` (default `http://127.0.0.1:7410`). Every front end
//! sends the same `actions::Request` to the one `run`.

mod cli;
mod http;

use std::{process::ExitCode, time::Instant};

/// Where the engine listens unless told otherwise: free on the machines it
/// was chosen on, and not 8191 or 4000 (the demo).
pub const DEFAULT_ADDR: &str = "127.0.0.1:7410";

fn main() -> ExitCode {
    // An app is where reading the computer's clock is allowed: everything
    // below it is handed a `time::Clock`.
    let began = Instant::now();
    // First, so everything after it is traced.
    let _telemetry = match telemetry::setup::init(env!("CARGO_PKG_NAME")) {
        Ok(telemetry) => telemetry,
        Err(why) => {
            eprintln!("{why}");
            return ExitCode::FAILURE;
        }
    };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let outcome = match args.first().map(String::as_str) {
        None | Some("serve") => http::serve(http::Options::parse(args.get(1..).unwrap_or_default()), began),
        Some(_) => cli::run(&args),
    };
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("engine: {why}");
            ExitCode::FAILURE
        }
    }
}
