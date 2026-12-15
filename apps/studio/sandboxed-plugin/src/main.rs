//! `sandboxed-plugin serve`: one plug-in, hosted for the engine on this
//! process's stdin and stdout (`plugin_sandbox::wire`), until stdin closes.
//! The engine starts one per sandboxed instance; a plug-in that crashes
//! takes only this process.

use std::process::ExitCode;

fn main() -> ExitCode {
    // First, so everything after it is traced. It writes to stderr: stdout
    // is the engine's pipe.
    let _telemetry = match telemetry::setup::init(env!("CARGO_PKG_NAME")) {
        Ok(telemetry) => telemetry,
        Err(why) => {
            eprintln!("{why}");
            return ExitCode::FAILURE;
        }
    };
    if std::env::args().nth(1).as_deref() != Some("serve") {
        eprintln!("usage: sandboxed-plugin serve (the engine runs it)");
        return ExitCode::FAILURE;
    }
    match studio_sandbox_assembly::serve() {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("sandboxed-plugin: {why}");
            ExitCode::FAILURE
        }
    }
}
