//! `kf`: parse, render and convert Keyflow charts, from the command line.
//! A thin binary over the `kf` library's command tree.

use std::process::ExitCode;

fn main() -> ExitCode {
    // First, so everything after it is traced. Logs go to stderr: stdout
    // carries command output (reports, paths).
    let _telemetry = match telemetry::setup::init(env!("CARGO_PKG_NAME")) {
        Ok(telemetry) => telemetry,
        Err(why) => {
            eprintln!("{why}");
            return ExitCode::FAILURE;
        }
    };
    kf::cli_main(std::env::args())
}
