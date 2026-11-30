//! The app's test: the real binary starts, does its one thing, and exits.

use std::process::Command;

#[test]
fn it_starts_reports_and_exits_cleanly() {
    // Exporting off: no network in tests.
    let out = Command::new(env!("CARGO_BIN_EXE_engine"))
        .env("OTEL_SDK_DISABLED", "true")
        .env("RUST_LOG", "info")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "exit {:?}: {stderr}", out.status);
    assert!(stderr.contains("engine started") && stderr.contains("engine_start_ms"), "{stderr}");
}
