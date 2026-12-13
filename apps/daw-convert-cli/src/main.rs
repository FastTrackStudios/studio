//! `daw-convert`: another DAW's project to a REAPER project. See the library for the command.

use std::process::ExitCode;

use daw_convert_cli::{CliError, parse, run};

fn main() -> ExitCode {
    // First, so everything after it is traced.
    let _telemetry = match telemetry::setup::init(env!("CARGO_PKG_NAME")) {
        Ok(telemetry) => telemetry,
        Err(why) => {
            eprintln!("{why}");
            return ExitCode::FAILURE;
        }
    };
    match parse(std::env::args().skip(1)).and_then(|command| run(&command)) {
        Ok(message) => {
            println!("{message}");
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("daw-convert: {why}");
            // Usage errors exit 2, a conversion that failed exits 1.
            ExitCode::from(if matches!(why, CliError::Usage(_)) { 2 } else { 1 })
        }
    }
}
