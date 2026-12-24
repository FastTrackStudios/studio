//! The scan's helper: `clap-scan list <bundle>` prints what a `.clap`
//! bundle holds (no instance made); `clap-scan probe <bundle> <id>` makes
//! one instance of `id` and prints its descriptor. Both as JSON, then exit.
//! A plug-in that crashes takes this process with it, and only it: the host
//! that ran it reads the exit and carries on. Exit 3 is "ran, and refused".
//!
//! It prints nothing else and sends no telemetry: it's a disposable child
//! of the engine, run once per plug-in.

use std::{path::PathBuf, process::ExitCode};

use clap_host::scan::{REFUSED, helper};

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let answer = match arguments.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["list", bundle] => {
            helper::list(&PathBuf::from(bundle)).and_then(|listed| serde_json::to_string(&listed).map_err(|why| why.to_string()))
        }
        ["probe", bundle, id] => helper::probe(&PathBuf::from(bundle), id)
            .and_then(|descriptor| serde_json::to_string(&descriptor).map_err(|why| why.to_string())),
        _ => Err("usage: clap-scan list <bundle> | clap-scan probe <bundle> <id>".into()),
    };
    match answer {
        Ok(json) => {
            println!("{json}");
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("{why}");
            ExitCode::from(REFUSED as u8)
        }
    }
}
