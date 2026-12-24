//! `sandboxed-plugin serve [--offline]`: one plug-in, hosted for the engine on this
//! process's stdin and stdout (`plugin_sandbox::wire`), until stdin closes.
//! The engine starts one per sandboxed instance; a plug-in that crashes
//! takes only this process.
//!
//! `sandboxed-plugin scan <format> <bundle>`: read one bundle and print
//! what it holds as the scan's one line (`plugin_scan`). It does so through
//! `sandboxed-plugin read <format> <bundle>`, so that what a plug-in starts
//! ends with its reading.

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
    let args: Vec<String> = std::env::args().skip(1).collect();
    let ran = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["serve"] => studio_sandbox_assembly::serve(false),
        ["serve", "--offline"] => studio_sandbox_assembly::serve(true),
        ["scan", format, bundle] => studio_sandbox_assembly::scan(format, std::path::Path::new(bundle)),
        ["read", format, bundle] => studio_sandbox_assembly::read_one(format, std::path::Path::new(bundle)),
        _ => {
            eprintln!("usage: sandboxed-plugin serve [--offline] | sandboxed-plugin scan <format> <bundle> (the engine runs it)");
            return ExitCode::FAILURE;
        }
    };
    match ran {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("sandboxed-plugin: {why}");
            ExitCode::FAILURE
        }
    }
}
