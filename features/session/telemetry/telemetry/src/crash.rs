//! Crash reports: what a panic leaves behind.
//!
//! [`install_hook`] (called by [`crate::setup::init`]) wraps the panic hook:
//!
//! 1. the report is written to a file in the install's `crashes/` folder
//!    (always, even when telemetry is off: it never leaves the machine), at
//!    most [`KEPT`] files, the oldest dropped;
//! 2. when telemetry is exporting and the person hasn't turned it off, one
//!    `crash` span goes out with the same fields, status ERROR (so the
//!    collector's sampling always keeps it), and is flushed before the
//!    process goes on dying;
//! 3. the hook that was there before runs (the message on stderr).
//!
//! The report names the app, its version and commit, the OS and architecture
//! and the random install id: not the machine, the account or a path with a
//! username ([`crate::privacy::scrub`] runs over every free-text field), and
//! not a song: the message goes without its quoted text and its paths
//! ([`crate::privacy::scrub_message`]).

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::privacy::{self, Consent};

/// How many crash files an install keeps.
pub const KEPT: usize = 20;

/// The longest a backtrace is kept in a report, in bytes.
const BACKTRACE_MAX: usize = 16 * 1024;

/// Who crashed.
#[derive(Clone, Debug)]
pub struct Context {
    pub app: &'static str,
    pub version: &'static str,
    pub commit: &'static str,
    pub os: &'static str,
    pub arch: &'static str,
    pub install_id: String,
}

/// What the telemetry exporter sets once it is exporting: sends what's queued.
// layout:allow(static) the panic hook is the process's one, so what it flushes is too: the exporter `init` made
static FLUSH: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

/// Called by `setup::init` when spans are going somewhere.
pub(crate) fn set_flush(flush: impl Fn() + Send + Sync + 'static) {
    let _ = FLUSH.set(Box::new(flush)); // a second `init` keeps the first: both flush the same queue
}

/// The report, as text: one `field: value` per line, then the backtrace.
/// Every free-text field is scrubbed (`home` is this machine's home folder).
pub fn report(context: &Context, message: &str, location: Option<&str>, backtrace: &str, home: Option<&str>) -> String {
    let mut trace = privacy::scrub(backtrace, home);
    if trace.len() > BACKTRACE_MAX {
        let mut cut = BACKTRACE_MAX;
        while !trace.is_char_boundary(cut) {
            cut -= 1;
        }
        trace.truncate(cut);
        trace.push_str("\n… (cut)");
    }
    format!(
        "app: {}\nversion: {}\ncommit: {}\nos: {}\narch: {}\ninstall: {}\nmessage: {}\nlocation: {}\nbacktrace:\n{}\n",
        context.app,
        context.version,
        context.commit,
        context.os,
        context.arch,
        context.install_id,
        privacy::scrub_message(message, home).replace('\n', " "),
        location.map_or_else(|| "unknown".to_string(), |at| privacy::scrub(at, home)),
        trace,
    )
}

/// Write `text` as a new crash file under `dir/crashes/`, then drop the oldest
/// beyond [`KEPT`]. Returns the file.
pub fn write_local(dir: &Path, app: &str, text: &str) -> std::io::Result<PathBuf> {
    // layout:allow(static) two crashes in one millisecond of one process must not share a file name
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let folder = dir.join("crashes");
    std::fs::create_dir_all(&folder)?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis());
    let file = folder.join(format!(
        "{now:016}-{:04}-{app}.txt",
        COUNTER.fetch_add(1, Ordering::Relaxed) % 10_000
    ));
    std::fs::write(&file, text)?;
    let mut files: Vec<PathBuf> = std::fs::read_dir(&folder)?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .collect();
    files.sort(); // the names start with the time
    for old in files.iter().take(files.len().saturating_sub(KEPT)) {
        let _ = std::fs::remove_file(old); // a file already gone is the goal
    }
    Ok(file)
}

/// Wrap the panic hook (see the module). `dir` is the install's config folder;
/// none: no file is written, and the consent file can't be read (so a crash is
/// sent unless `FTS_TELEMETRY` etc. stopped export in the first place).
pub fn install_hook(context: Context, dir: Option<PathBuf>) {
    // layout:allow(static) a panic hook is the process's one: this stops a panic while reporting from reporting again
    static BUSY: AtomicBool = AtomicBool::new(false);
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // A panic while reporting a panic would abort: report once at a time, and not again.
        if !BUSY.swap(true, Ordering::SeqCst) {
            let message = info
                .payload()
                .downcast_ref::<&str>()
                .map(|text| (*text).to_string())
                .or_else(|| info.payload().downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "(no message)".to_string());
            let location = info.location().map(|at| format!("{}:{}", at.file(), at.line()));
            let backtrace = std::backtrace::Backtrace::force_capture().to_string();
            let home = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")).ok();
            let text = report(&context, &message, location.as_deref(), &backtrace, home.as_deref());
            if let Some(dir) = &dir {
                let _ = write_local(dir, context.app, &text); // best effort: the disk may be why it crashed
            }
            let allowed = dir.as_deref().map_or(Consent::Unasked, Consent::read).allows_export();
            if let (true, Some(flush)) = (allowed, FLUSH.get()) {
                send(&context, &text);
                flush();
            }
            BUSY.store(false, Ordering::SeqCst);
        }
        previous(info);
    }));
}

/// The crash as one span: all the context on it, status ERROR.
fn send(context: &Context, text: &str) {
    let span = tracing::error_span!(
        "crash",
        otel.status_code = "ERROR",
        fts.crash = true,
        crash.app = context.app,
        crash.version = context.version,
        crash.commit = context.commit,
        crash.os = context.os,
        crash.arch = context.arch,
        fts.install_id = %context.install_id,
        crash.report = %text,
    );
    span.in_scope(|| tracing::error!("panic"));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context() -> Context {
        Context {
            app: "signal",
            version: "26.12.3",
            commit: "abc123",
            os: "macos",
            arch: "aarch64",
            install_id: "0123456789abcdef0123456789abcdef".into(),
        }
    }

    #[test]
    fn the_report_names_the_install_and_hides_the_person() {
        let text = report(
            &context(),
            "couldn't open /Users/ada/Music/Song.session for ada@example.com\nsecond line",
            Some("/Users/ada/dev/studio/src/lib.rs:42"),
            "  0: studio::open\n             at /Users/ada/dev/studio/src/lib.rs:42\n  1: std::rt::lang_start",
            Some("/Users/ada"),
        );
        for line in [
            "app: signal",
            "version: 26.12.3",
            "commit: abc123",
            "os: macos",
            "arch: aarch64",
            "install: 0123456789abcdef0123456789abcdef",
            "location: ~/dev/studio/src/lib.rs:42",
        ] {
            assert!(text.contains(line), "{line}\n{text}");
        }
        assert!(text.contains("message: couldn't open <path> second line"), "{text}");
        assert!(!text.contains("ada"), "no username anywhere:\n{text}");
        assert!(text.contains("studio::open"), "the frames stay");
    }

    #[test]
    fn a_huge_backtrace_is_cut() {
        let text = report(&context(), "x", None, &"é".repeat(BACKTRACE_MAX), None);
        assert!(
            text.len() < BACKTRACE_MAX + 400 && text.ends_with("(cut)\n"),
            "cut on a character boundary, {} bytes",
            text.len()
        );
        assert!(text.contains("location: unknown"));
    }

    /// A real panic, in a child process (a hook is process-wide): the hook
    /// leaves one file, with the install and the message, and no address.
    #[test]
    fn a_real_panic_leaves_a_scrubbed_file() {
        if let Ok(dir) = std::env::var("TELEMETRY_CRASH_CHILD_DIR") {
            install_hook(context(), Some(PathBuf::from(dir)));
            panic!("boom for ada@example.com");
        }
        let _alone = crate::SPAWN_AND_SOCKETS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let dir = std::env::temp_dir().join(format!("telemetry-crash-child-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "crash::tests::a_real_panic_leaves_a_scrubbed_file", "--test-threads=1"])
            .env("TELEMETRY_CRASH_CHILD_DIR", &dir)
            .output()
            .unwrap();
        assert!(!child.status.success(), "the child panicked on purpose");
        let files: Vec<_> = std::fs::read_dir(dir.join("crashes"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        assert_eq!(files.len(), 1, "{files:?}");
        let text = std::fs::read_to_string(&files[0]).unwrap();
        assert!(text.contains("app: signal") && text.contains("message: boom for <email>"), "{text}");
        assert!(text.contains("location: ") && text.contains("crash.rs"), "{text}");
        assert!(!text.contains("ada@example.com"), "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn crash_files_are_kept_to_a_few() {
        let dir = std::env::temp_dir().join(format!("telemetry-crash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut last = PathBuf::new();
        for n in 0..KEPT + 5 {
            last = write_local(&dir, "signal", &format!("crash {n}\n")).unwrap();
        }
        let kept = std::fs::read_dir(dir.join("crashes")).unwrap().count();
        assert_eq!(kept, KEPT, "the oldest are dropped");
        assert_eq!(
            std::fs::read_to_string(&last).unwrap(),
            format!("crash {}\n", KEPT + 4),
            "the newest is kept"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
