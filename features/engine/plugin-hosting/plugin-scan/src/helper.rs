//! The helper's side: how it says what a bundle held, and how it ends what
//! reading it started.

#[cfg(target_os = "linux")]
use std::{
    io::{self, Read},
    path::Path,
    process::{Command, ExitStatus, Stdio},
};

use plugin_host::ScanReport;

use crate::PREFIX;

/// The one line the helper prints for a bundle it read: [`PREFIX`], then
/// the report as JSON. Anything else it (or a plug-in) prints is skipped.
#[must_use]
pub fn line(report: &ScanReport) -> String {
    format!("{PREFIX}{}", serde_json::to_string(report).expect("a report is plain data"))
}

/// Read `bundle` in a process of its own (`<program> read <format>
/// <bundle>`, whose output is this one's), until it ends or `asker` closes,
/// and end what the plug-in started that would outlive it. How it ended.
/// (Linux only: it's Windows plug-ins' bridges that outlive a reading.)
///
/// # Errors
///
/// The reading didn't start.
#[cfg(target_os = "linux")]
pub fn read_apart(program: &Path, format: &str, bundle: &Path, asker: impl Read + Send + 'static) -> io::Result<ExitStatus> {
    crate::bridges::overseen(
        Command::new(program)
            .env("FTS_SANDBOX_PARENT", std::process::id().to_string())
            .arg("read")
            .arg(format)
            .arg(bundle)
            .stdin(Stdio::null()),
        asker,
    )
}
