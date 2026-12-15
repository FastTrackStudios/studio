//! Finding plug-ins of every format out of process: [`ScanCatalog::scan`]
//! reads a format's bundles, each in a helper process, into one
//! `plugin_host::ScanReport`. Each format's host takes it as its way of
//! finding plug-ins (and keeps its own block list); it makes instances,
//! in the engine or in a sandbox, from what was found.
//!
//! - **Out of process.** Each bundle is read by the helper program
//!   ([`Setup::program`], `sandboxed-plugin scan <format> <bundle>`): a
//!   plug-in that crashes or hangs while it's read takes only the helper.
//!   One that does is reported, and remembered (not read again) until its
//!   file changes.
//! - **Bounded.** A helper gets [`Setup::timeout`] per bundle and is
//!   killed after it; at most [`OUTPUT_CAP`] bytes of what it prints are
//!   read. Only lines starting with [`PREFIX`] are the helper's: whatever a
//!   plug-in prints is skipped.
//! - **Cached** ([`Setup::cache`]): a bundle whose size and modification
//!   time haven't changed isn't read again.

pub mod helper;

use std::{
    collections::BTreeMap,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Mutex, MutexGuard, PoisonError, mpsc},
    time::{Duration, SystemTime},
};

use plugin_host::{Format, ScanFailure, ScanReport};
use serde::{Deserialize, Serialize};

/// What starts every line the helper writes for the scan.
pub const PREFIX: &str = "FTS-SCAN/1 ";
/// The most of a helper's output read for one bundle.
pub const OUTPUT_CAP: u64 = 1 << 20;
/// The operating system this was built for.
const fn this_os() -> plugin_host::Os {
    if cfg!(target_os = "macos") {
        plugin_host::Os::MacOs
    } else if cfg!(target_os = "windows") {
        plugin_host::Os::Windows
    } else {
        plugin_host::Os::Linux
    }
}

/// Where `format` is looked for here: the folders its path variable lists
/// (`VST3_PATH`), then the platform's own (`plugin_host::search_folders`),
/// `~` read as `home` and `%NAME%` from `env`, each once.
pub fn standard_folders(format: Format, env: &dyn Fn(&str) -> Option<String>, home: Option<&Path>) -> Vec<PathBuf> {
    let listed = plugin_host::path_variable(format)
        .and_then(env)
        .map(|list| std::env::split_paths(&list).collect::<Vec<_>>())
        .unwrap_or_default();
    let standard = plugin_host::search_folders(format, this_os()).iter().filter_map(|folder| {
        if let Some(rest) = folder.strip_prefix("~/") {
            return home.map(|home| home.join(rest));
        }
        if let Some(rest) = folder.strip_prefix('%') {
            let (name, rest) = rest.split_once('%')?;
            return env(name).map(|value| PathBuf::from(value).join(rest.trim_start_matches('\\')));
        }
        Some(PathBuf::from(folder))
    });
    let mut folders: Vec<PathBuf> = Vec::new();
    for folder in listed.into_iter().chain(standard) {
        if !folder.as_os_str().is_empty() && !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    folders
}

/// How deep under a folder bundles are looked for.
const DEPTH: usize = 3;

/// How the catalog is set up (by the assembly).
#[derive(Debug, Clone)]
pub struct Setup {
    /// The helper that reads one bundle (`<program> scan <format> <bundle>`).
    pub program: PathBuf,
    /// Each format's folders, in order.
    pub folders: Vec<(Format, Vec<PathBuf>)>,
    /// Where what was read is kept between runs; `None` keeps nothing.
    pub cache: Option<PathBuf>,
    /// How long one bundle may take.
    pub timeout: Duration,
}

/// What a bundle held when it was read, and the stamp it had then.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Kept {
    stamp: Stamp,
    /// What it held; a bundle that crashed or hung the helper holds one
    /// failure, kept (not read again) until it changes.
    report: ScanReport,
}

/// A bundle's size and newest modification, over all its files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct Stamp {
    bytes: u64,
    modified: u128,
}

fn stamp_of(path: &Path) -> Stamp {
    let mut stamp = Stamp { bytes: 0, modified: 0 };
    add_stamp(path, &mut stamp);
    stamp
}

fn add_stamp(path: &Path, stamp: &mut Stamp) {
    let Ok(meta) = std::fs::metadata(path) else { return };
    let modified = meta.modified().ok().and_then(|at| at.duration_since(SystemTime::UNIX_EPOCH).ok()).map_or(0, |at| at.as_nanos());
    stamp.modified = stamp.modified.max(modified);
    if meta.is_dir() {
        for entry in std::fs::read_dir(path).into_iter().flatten().flatten() {
            add_stamp(&entry.path(), stamp);
        }
    } else {
        stamp.bytes += meta.len();
    }
}

/// A format's bundles end with this.
const fn extension(format: Format) -> Option<&'static str> {
    match format {
        Format::Clap => Some("clap"),
        Format::Vst3 => Some("vst3"),
        Format::Au => Some("component"),
        Format::Vst | Format::Lv2 | Format::Js | Format::BuiltIn => None,
    }
}

/// Every bundle of `format` under `folders`, sorted, none inside another.
pub fn bundles_in(format: Format, folders: &[PathBuf]) -> Vec<PathBuf> {
    let Some(extension) = extension(format) else { return Vec::new() };
    let mut found = Vec::new();
    for folder in folders {
        walk(folder, extension, DEPTH, &mut found);
    }
    found
}

fn walk(folder: &Path, extension: &str, depth: usize, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    let mut entries: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    entries.sort();
    for path in entries {
        if path.extension().is_some_and(|it| it.eq_ignore_ascii_case(extension)) {
            if !found.contains(&path) {
                found.push(path);
            }
        } else if depth > 0 && std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_dir()) {
            walk(&path, extension, depth - 1, found);
        }
    }
}

/// How one helper run went.
#[derive(Debug, Clone, PartialEq)]
pub enum Ran {
    /// It read the bundle (what it found and what failed).
    Read(ScanReport),
    /// It died or hung: the bundle crashed it.
    Crashed(String),
}

/// Read `bundle` with the helper, bounded by `timeout` and [`OUTPUT_CAP`].
pub fn read_bundle(program: &Path, format: Format, bundle: &Path, timeout: Duration) -> Ran {
    let child = Command::new(program)
        .arg("scan")
        .arg(format.prefix())
        .arg(bundle)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(why) => return Ran::Crashed(format!("the scan helper didn't start: {why}")),
    };
    let Some(stdout) = child.stdout.take() else { return Ran::Crashed("the scan helper has no output".into()) };
    let (said, heard) = mpsc::channel();
    std::thread::spawn(move || {
        let mut text = String::new();
        // A read cut short is judged by what was read.
        let _ = stdout.take(OUTPUT_CAP).read_to_string(&mut text);
        // The scan waits on the other end, or has given up on it.
        let _ = said.send(text);
    });
    let text = match heard.recv_timeout(timeout) {
        Ok(text) => text,
        Err(_) => {
            // Hung: killed, and its pipe closes with it.
            let _ = child.kill();
            let _ = child.wait();
            return Ran::Crashed(format!("it took longer than {} s to read", timeout.as_secs()));
        }
    };
    let status = child.wait();
    let found = text.lines().find_map(|line| line.strip_prefix(PREFIX)).map(serde_json::from_str::<ScanReport>);
    match (found, status) {
        (Some(Ok(report)), _) => Ran::Read(report),
        (Some(Err(why)), _) => Ran::Crashed(format!("the scan helper's answer didn't read: {why}")),
        (None, Ok(status)) => Ran::Crashed(format!("it ended the scan helper ({status})")),
        (None, Err(why)) => Ran::Crashed(why.to_string()),
    }
}

/// Every format's bundles, read out of process, what was read kept.
pub struct ScanCatalog {
    setup: Setup,
    kept: Mutex<BTreeMap<PathBuf, Kept>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl ScanCatalog {
    pub fn new(setup: Setup) -> ScanCatalog {
        let kept = setup.cache.as_deref().and_then(load_cache).unwrap_or_default();
        ScanCatalog {
            setup,
            kept: Mutex::new(kept),
        }
    }

    fn folders(&self, format: Format) -> &[PathBuf] {
        self.setup.folders.iter().find(|(of, _)| *of == format).map_or(&[], |(_, folders)| folders)
    }

    /// Read `format`'s bundles: each one changed since it was last read,
    /// by the helper; the rest from what was kept. A bundle that crashed
    /// or hung the helper is a failure, and isn't read again until it
    /// changes.
    pub fn scan(&self, format: Format) -> ScanReport {
        let mut report = ScanReport::default();
        for bundle in bundles_in(format, self.folders(format)) {
            let read = self.read(format, &bundle);
            report.found.extend(read.report.found);
            report.failed.extend(read.report.failed);
        }
        if let Some(cache) = &self.setup.cache {
            // A cache that can't be written only costs a read next time.
            let _ = save_cache(cache, &lock(&self.kept));
        }
        report
    }

    /// What `bundle` holds: kept, if it hasn't changed; else read.
    fn read(&self, format: Format, bundle: &Path) -> Kept {
        let stamp = stamp_of(bundle);
        if let Some(kept) = lock(&self.kept).get(bundle).filter(|kept| kept.stamp == stamp) {
            return kept.clone();
        }
        let kept = match read_bundle(&self.setup.program, format, bundle, self.setup.timeout) {
            Ran::Read(report) => Kept { stamp, report },
            Ran::Crashed(why) => Kept {
                stamp,
                report: ScanReport {
                    failed: vec![ScanFailure {
                        path: bundle.display().to_string(),
                        why,
                    }],
                    ..ScanReport::default()
                },
            },
        };
        lock(&self.kept).insert(bundle.to_path_buf(), kept.clone());
        kept
    }
}

fn load_cache(path: &Path) -> Option<BTreeMap<PathBuf, Kept>> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

fn save_cache(path: &Path, kept: &BTreeMap<PathBuf, Kept>) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(path, serde_json::to_vec(kept).map_err(std::io::Error::other)?)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// A helper that's a shell script saying `body`.
    fn helper(name: &str, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let folder = std::env::temp_dir().join(format!("plugin-scan-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let program = folder.join("helper.sh");
        std::fs::write(&program, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        program
    }

    const EMPTY: &str = r#"{"found":[],"failed":[],"blocked":[]}"#;

    #[test]
    fn only_the_helpers_line_is_read_whatever_else_is_printed() {
        let program = helper("noise", &format!("echo 'a plug-in says hello'\necho '{PREFIX}{EMPTY}'\necho more"));
        assert_eq!(read_bundle(&program, Format::Clap, Path::new("/x.clap"), Duration::from_secs(5)), Ran::Read(ScanReport::default()));
    }

    #[test]
    fn a_helper_that_hangs_is_killed_at_its_time() {
        let program = helper("hang", "sleep 30");
        let started = std::time::Instant::now();
        let ran = read_bundle(&program, Format::Vst3, Path::new("/x.vst3"), Duration::from_millis(300));
        assert!(matches!(ran, Ran::Crashed(ref why) if why.contains("longer")), "{ran:?}");
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_helper_that_dies_saying_nothing_crashed() {
        let program = helper("dies", "kill -9 $$");
        assert!(matches!(read_bundle(&program, Format::Clap, Path::new("/x.clap"), Duration::from_secs(5)), Ran::Crashed(_)));
    }

    #[test]
    fn a_bundle_is_read_once_until_it_changes() {
        let folder = std::env::temp_dir().join(format!("plugin-scan-{}-bundles", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("A.clap")).unwrap();
        std::fs::write(folder.join("A.clap").join("library"), b"one").unwrap();
        let count = folder.join("reads");
        let program = helper("counting", &format!("echo x >> '{}'\necho '{PREFIX}{EMPTY}'", count.display()));
        let catalog = ScanCatalog::new(Setup {
            program,
            folders: vec![(Format::Clap, vec![folder.clone()])],
            cache: Some(folder.join("cache.json")),
            timeout: Duration::from_secs(5),
        });
        let reads = || std::fs::read_to_string(&count).map_or(0, |text| text.lines().count());
        catalog.scan(Format::Clap);
        catalog.scan(Format::Clap);
        assert_eq!(reads(), 1, "kept");
        std::fs::write(folder.join("A.clap").join("library"), b"changed, and longer").unwrap();
        catalog.scan(Format::Clap);
        assert_eq!(reads(), 2, "read again once changed");
        let again = ScanCatalog::new(Setup {
            program: helper("never", "exit 1"),
            folders: vec![(Format::Clap, vec![folder.clone()])],
            cache: Some(folder.join("cache.json")),
            timeout: Duration::from_secs(5),
        });
        assert!(again.scan(Format::Clap).failed.is_empty(), "the cache carried over: the failing helper never ran");
    }

    #[test]
    fn a_formats_folders_are_its_path_variables_then_the_platforms() {
        let env = |name: &str| (name == "VST3_PATH").then(|| "/mine/vst3".to_string());
        let folders = standard_folders(Format::Vst3, &env, Some(Path::new("/home/me")));
        assert_eq!(folders.first(), Some(&PathBuf::from("/mine/vst3")));
        if cfg!(target_os = "linux") {
            assert!(folders.contains(&PathBuf::from("/home/me/.vst3")));
            assert!(folders.contains(&PathBuf::from("/usr/lib/vst3")));
        }
        assert!(standard_folders(Format::Js, &|_| None, None).iter().all(|folder| !folder.starts_with("~")));
    }

    #[test]
    fn bundles_are_found_by_their_formats_ending_and_none_inside_another() {
        let folder = std::env::temp_dir().join(format!("plugin-scan-{}-walk", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("Vendor").join("Two.vst3").join("Contents")).unwrap();
        std::fs::create_dir_all(folder.join("One.vst3")).unwrap();
        std::fs::write(folder.join("Three.clap"), b"").unwrap();
        let found = bundles_in(Format::Vst3, std::slice::from_ref(&folder));
        assert_eq!(found, [folder.join("One.vst3"), folder.join("Vendor").join("Two.vst3")]);
        assert_eq!(bundles_in(Format::Clap, std::slice::from_ref(&folder)), [folder.join("Three.clap")]);
    }
}
