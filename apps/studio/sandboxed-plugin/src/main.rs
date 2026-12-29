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
    #[cfg(unix)]
    if let Err(why) = watch_parent(&args) {
        eprintln!("sandboxed-plugin: {why}");
        return ExitCode::FAILURE;
    }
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

/// A plug-in can block even the first read of the engine's pipe, or hang
/// in a destructor. Check the original parent independently and bypass
/// foreign exit handlers. The launcher supplies its pid in case it died
/// before exec. On Linux the scan supervisor watches stdin itself and
/// needs to stay alive long enough to reap the reader and its bridges.
#[cfg(unix)]
fn watch_parent(args: &[String]) -> std::io::Result<()> {
    use rustix::process::{Signal, getpid, getppid, kill_process};
    if cfg!(target_os = "linux") && args.first().is_some_and(|mode| mode == "scan") {
        return Ok(());
    }
    let Ok(parent) = std::env::var("FTS_SANDBOX_PARENT") else {
        return Ok(());
    };
    let parent = parent.parse::<i32>().map_err(std::io::Error::other)?;
    std::thread::Builder::new().name("sandbox parent".into()).spawn(move || {
        while getppid().is_some_and(|pid| pid.as_raw_nonzero().get() == parent) {
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
        let _ = kill_process(getpid(), Signal::KILL);
    })?;
    Ok(())
}
