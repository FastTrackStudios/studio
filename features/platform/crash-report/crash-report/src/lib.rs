//! Crashes that reach us without the owner doing anything.
//!
//! A panic is written, as it happens, to `crash-<time>.txt` in the app's
//! Documents (the Files app shows it: On My iPhone › Studio): the message,
//! where it was raised, the thread, the build and a backtrace. A panic in
//! an event handler aborts the app (it can't unwind through UIKit), so
//! nothing is sent then; on the next launch each unsent file goes out as
//! a `studio-ios.crash` span when a collector answers ([`report`]), and is
//! renamed `crash-<time>.sent.txt` so it goes once.
//!
//! Where telemetry goes from a phone ([`collector_from_bundle`]): the
//! `StudioOtlpEndpoint` key in the app's Info.plist, which
//! `scripts/bundle/ios.sh` writes when built with `OTLP_ENDPOINT`. Unset,
//! nothing is exported, as before.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use telemetry::privacy::{self, InForce};

const PREFIX: &str = "crash-";
const UNSENT: &str = ".txt";
const SENT: &str = ".sent.txt";
/// A crash from while its person had telemetry off: never sent, also not if
/// they turn it on later.
const KEPT: &str = ".kept.txt";

/// Write every panic to `folder` before the default hook runs (which
/// prints it to stderr, where a phone keeps nothing).
pub fn catch_panics(folder: PathBuf) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let report = describe(info, &std::backtrace::Backtrace::force_capture().to_string());
        // Nowhere to say a failure: the app is going down.
        let _ = write_new(&folder, &stamp(std::time::SystemTime::now()), &report);
        previous(info);
    }));
}

/// `report` in a file of its own: one panic often brings on another within
/// the second, and the first is the one that says why.
fn write_new(folder: &Path, stamp: &str, report: &str) -> std::io::Result<()> {
    let mut nth = 1;
    let mut file = loop {
        let path = folder.join(format!("{PREFIX}{stamp}-{nth}{UNSENT}"));
        match std::fs::File::create_new(path) {
            Err(why) if why.kind() == std::io::ErrorKind::AlreadyExists && nth < 9 => nth += 1,
            made => break made?,
        }
    };
    std::io::Write::write_all(&mut file, report.as_bytes())
}

/// The panic, as the file has it: one `key: value` per line, the
/// backtrace last.
fn describe(info: &std::panic::PanicHookInfo<'_>, backtrace: &str) -> String {
    let message = info
        .payload()
        .downcast_ref::<&str>()
        .map(|text| (*text).to_owned())
        .or_else(|| info.payload().downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "(not a string)".to_owned());
    let location = info
        .location()
        .map_or_else(|| "unknown".to_owned(), |at| format!("{}:{}:{}", at.file(), at.line(), at.column()));
    let thread = std::thread::current().name().unwrap_or("unnamed").to_owned();
    let mut out = String::new();
    let _ = writeln!(out, "message: {message}");
    let _ = writeln!(out, "location: {location}");
    let _ = writeln!(out, "thread: {thread}");
    let _ = writeln!(out, "build: {}", build());
    let _ = writeln!(out, "version: {}", env!("CARGO_PKG_VERSION"));
    let _ = writeln!(out, "backtrace:\n{backtrace}");
    out
}

/// `YYYYMMDD-HHMMSS` in UTC: the files sort by when they were written.
pub fn stamp(at: std::time::SystemTime) -> String {
    let seconds = at.duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs());
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    // Howard Hinnant's civil_from_days.
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}{month:02}{day:02}-{:02}{:02}{:02}",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// The crash files in `folder` not sent yet, oldest first.
fn unsent(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(PREFIX) && name.ends_with(UNSENT) && !name.ends_with(SENT) && !name.ends_with(KEPT))
        })
        .collect();
    found.sort();
    found
}

/// `key: value` from the file's head ("" when it isn't there).
fn field<'a>(report: &'a str, key: &str) -> &'a str {
    report
        .lines()
        .find_map(|line| line.strip_prefix(key).and_then(|rest| rest.strip_prefix(": ")))
        .unwrap_or("")
}

/// Each crash left in `folder` by an earlier launch, sent as a span when
/// `exporting`, and renamed so it's sent once. Returns how many went. The
/// file has the panic's own words; what is sent has no song, path or person
/// in it ([`privacy::scrub_message`]).
pub fn report(folder: &Path, exporting: bool) -> usize {
    let allowed = match InForce::here() {
        InForce::Choice(consent) => consent.allows_export(),
        InForce::Environment(_) => false,
    };
    report_when(folder, exporting, allowed)
}

fn report_when(folder: &Path, exporting: bool, allowed: bool) -> usize {
    let files = unsent(folder);
    if files.is_empty() {
        return 0;
    }
    if !allowed {
        for path in files {
            let file = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
            if let Err(why) = std::fs::rename(&path, path.with_file_name(file.replace(UNSENT, KEPT))) {
                tracing::warn!(error = %why, "studio-ios: a crash report couldn't be marked as not to be sent");
            }
        }
        return 0;
    }
    if !exporting {
        tracing::warn!(count = files.len(), folder = %folder.display(), "studio-ios: crash reports kept for later: no collector answers");
        return 0;
    }
    let mut sent = 0;
    for path in files {
        let Ok(report) = std::fs::read_to_string(&path) else { continue };
        let file = path.file_name().and_then(|name| name.to_str()).unwrap_or_default().to_owned();
        let home = std::env::var("HOME").ok();
        let said = |text: &str| privacy::scrub_message(text, home.as_deref());
        let backtrace = report.split_once("backtrace:\n").map_or("", |(_, rest)| rest);
        let (message, location) = (said(field(&report, "message")), said(field(&report, "location")));
        let span = tracing::error_span!(
            "studio-ios.crash",
            crash.file = %file,
            crash.message = message,
            crash.location = location,
            crash.thread = field(&report, "thread"),
            crash.build = field(&report, "build"),
            crash.backtrace = said(backtrace),
        );
        span.in_scope(|| tracing::error!(location, file = %file, "studio-ios: crashed on an earlier launch: {message}"));
        drop(span);
        let renamed = path.with_file_name(file.replace(UNSENT, SENT));
        if let Err(why) = std::fs::rename(&path, &renamed) {
            tracing::warn!(error = %why, file = %file, "studio-ios: crash report sent but not marked; it goes again next launch");
        }
        sent += 1;
    }
    sent
}

/// The build number (CFBundleVersion) on a phone; the crate's version off one.
pub fn build() -> String {
    bundle_value("CFBundleVersion").unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned())
}

/// The collector the app was built to send to (`StudioOtlpEndpoint` in
/// Info.plist), made the exporters' endpoint unless the launch names one;
/// and the build and device in each span's resource. Before any thread
/// starts: it sets the environment.
pub fn collector_from_bundle() {
    let Some(endpoint) = bundle_value("StudioOtlpEndpoint").filter(|value| !value.trim().is_empty()) else {
        return;
    };
    if std::env::var_os("OTEL_EXPORTER_OTLP_ENDPOINT").is_none() {
        // SAFETY: called from `main` before any thread is started.
        unsafe { std::env::set_var("OTEL_EXPORTER_OTLP_ENDPOINT", endpoint) };
    }
    // Over a tailnet relay the first connection can take a second.
    if std::env::var_os("STUDIO_OTLP_PROBE_MS").is_none() {
        // SAFETY: as above.
        unsafe { std::env::set_var("STUDIO_OTLP_PROBE_MS", "1500") };
    }
    if std::env::var_os("OTEL_RESOURCE_ATTRIBUTES").is_none() {
        let attributes = format!("host.name=iphone,service.version={}", build());
        // SAFETY: as above.
        unsafe { std::env::set_var("OTEL_RESOURCE_ATTRIBUTES", attributes) };
    }
}

/// A string from the app's Info.plist.
#[cfg(target_os = "ios")]
fn bundle_value(key: &str) -> Option<String> {
    use objc2_foundation::{NSBundle, NSString};
    let bundle = NSBundle::mainBundle();
    let value = bundle.objectForInfoDictionaryKey(&NSString::from_str(key))?;
    value.downcast::<NSString>().ok().map(|text| text.to_string())
}

#[cfg(not(target_os = "ios"))]
fn bundle_value(_key: &str) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Held by each test that sends: `tracing` remembers for good that nobody
    /// listens to a span when a thread without a subscriber gets there first.
    static SENDING: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn sending() -> std::sync::MutexGuard<'static, ()> {
        SENDING.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    #[test]
    fn a_second_panic_never_writes_over_the_first() {
        let folder = tempfile::tempdir().unwrap();
        write_new(folder.path(), "20261210-030641", "message: why\n").unwrap();
        write_new(folder.path(), "20261210-030641", "message: then\n").unwrap();
        let left: Vec<String> = unsent(folder.path())
            .iter()
            .map(|file| std::fs::read_to_string(file).unwrap())
            .collect();
        assert_eq!(left, ["message: why\n", "message: then\n"]);
    }

    #[test]
    fn a_stamp_is_utc_and_sorts() {
        let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_796_886_401);
        assert_eq!(stamp(at), "20261210-070641");
        assert_eq!(stamp(std::time::UNIX_EPOCH), "19700101-000000");
    }

    #[test]
    fn a_panic_is_written_and_sent_once() {
        let _sending = sending();
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(
            folder.path().join("crash-20261210-030641.txt"),
            "message: boom\nlocation: src/a.rs:1:2\nthread: main\nbuild: 7\nversion: 0.1.0\nbacktrace:\n  0: here\n",
        )
        .unwrap();
        std::fs::write(folder.path().join("crash-20261209-000000.sent.txt"), "message: old\n").unwrap();
        std::fs::write(folder.path().join("layout-log.txt"), "").unwrap();
        assert_eq!(report_when(folder.path(), false, true), 0, "kept while no collector answers");
        assert_eq!(unsent(folder.path()).len(), 1);
        assert_eq!(report_when(folder.path(), true, true), 1);
        assert!(unsent(folder.path()).is_empty());
        assert!(folder.path().join("crash-20261210-030641.sent.txt").exists());
        assert_eq!(report_when(folder.path(), true, true), 0, "sent once");
    }

    #[test]
    fn a_crash_from_while_telemetry_was_off_is_never_sent() {
        let _sending = sending();
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("crash-20261210-030641.txt"), "message: boom\n").unwrap();
        assert_eq!(report_when(folder.path(), false, false), 0);
        assert_eq!(report_when(folder.path(), true, true), 0, "turned on later: still not sent");
        assert!(
            folder.path().join("crash-20261210-030641.kept.txt").exists(),
            "and still there to read"
        );
    }

    #[test]
    fn what_is_sent_names_no_song_or_person() {
        use std::sync::{Arc, Mutex};
        #[derive(Clone, Default)]
        struct Written(Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for Written {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(
            folder.path().join("crash-20261210-030641.txt"),
            "message: no song \"SECRET\" in /Users/ada/SECRET.session\nlocation: src/a.rs:1:2\nbacktrace:\n  0: here\n",
        )
        .unwrap();
        let _sending = sending();
        let written = Written::default();
        let to = written.clone();
        let subscriber = tracing_subscriber::fmt().with_ansi(false).with_writer(move || to.clone()).finish();
        tracing::subscriber::with_default(subscriber, || report_when(folder.path(), true, true));
        let sent = String::from_utf8(written.0.lock().unwrap().clone()).unwrap();
        assert!(sent.contains("src/a.rs:1:2") && sent.contains("0: here"), "{sent}");
        assert!(!sent.contains("SECRET") && !sent.contains("ada"), "{sent}");
    }

    #[test]
    fn the_fields_are_read_from_the_head() {
        let report = "message: index out of bounds: the len is 0 but the index is 0\nlocation: a.rs:3:4\nbacktrace:\nmessage: not this\n";
        assert_eq!(field(report, "message"), "index out of bounds: the len is 0 but the index is 0");
        assert_eq!(field(report, "location"), "a.rs:3:4");
        assert_eq!(field(report, "thread"), "");
    }

    #[test]
    fn the_hook_writes_the_file() {
        let folder = tempfile::tempdir().unwrap();
        catch_panics(folder.path().to_path_buf());
        let _ = std::panic::catch_unwind(|| panic!("the test's own panic"));
        let _ = std::panic::take_hook();
        // Other tests' panics may land here too while the hook is set.
        let report = unsent(folder.path())
            .iter()
            .map(|file| std::fs::read_to_string(file).unwrap())
            .find(|report| field(report, "message") == "the test's own panic")
            .expect("the panic was written");
        assert!(field(&report, "location").contains("crash-report"), "{report}");
    }
}
