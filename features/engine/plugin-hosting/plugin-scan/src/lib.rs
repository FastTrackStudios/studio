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
//!   time haven't changed isn't read again. The cache is written as the
//!   scan goes (at most every [`SAVE_EVERY`], and at its end), so a scan
//!   cut short keeps what it read.
//! - **In parallel, a few.** [`HELPERS`] helpers read bundles at once; the
//!   bundles named by [`ScanCatalog::want`] are read first.
//! - **One scan at a time** ([`Setup::turn`]): across every program on the
//!   machine, only the scan holding the turn reads bundles. The others wait
//!   for it and take what it read from the cache, so a plug-in is read once
//!   however many ask, and [`HELPERS`] is the machine's limit.
//! - **Nothing left behind.** What a plug-in's reading starts (a Windows
//!   plug-in's bridge) ends with it, with the scan given up on, and with
//!   the program that asked (`bridges`).
//! - **Watched.** [`ScanCatalog::watch`] says whether a scan is going and
//!   how many bundles it has read ([`Watch::generation`]), and
//!   [`ScanCatalog::wait`] waits for that to change: what lets a host
//!   use plug-ins as they're found rather than after the whole scan.

#[cfg(target_os = "linux")]
mod bridges;
pub mod helper;
pub mod tested;

use std::{
    collections::{BTreeMap, VecDeque},
    fs::{File, TryLockError},
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, mpsc},
    time::{Duration, Instant, SystemTime},
};

use plugin_host::{Format, ScanFailure, ScanReport};
use serde::{Deserialize, Serialize};

/// How many helpers read bundles at once by default, on the whole machine
/// ([`Setup::turn`]). A Windows plug-in's helper starts a Wine process as
/// well, so a few: 300 scans of 8 at once left 2,600 of them on one machine.
/// The `FTS_PLUGIN_HELPERS` setting changes it ([`helpers_at_once`]).
pub const HELPERS: usize = 4;

/// How many bundles a scan reads at once: the
/// [`plugin_host::HELPERS_SETTING`] setting (`FTS_PLUGIN_HELPERS`), else
/// [`HELPERS`]. Read when a scan starts.
pub fn helpers_at_once() -> usize {
    std::env::var(plugin_host::HELPERS_SETTING).map_or(HELPERS, |asked| plugin_host::helpers_from(Some(&asked)))
}

/// How often a scan waiting its turn looks at whether it's come, and at
/// what the scan before it has read.
const TURN_LOOK: Duration = Duration::from_millis(100);

/// How long a helper has to end by itself once it's not needed (it ends
/// what the plug-in started first), before it's killed.
const ENDS_WITHIN: Duration = Duration::from_secs(3);

/// While a scan goes on, the cache is written at most this often.
pub const SAVE_EVERY: Duration = Duration::from_secs(2);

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
    /// The file every program's scan takes turns by (locked while bundles
    /// are read, and let go by the system if the program dies). `None`
    /// takes no turns: for a test with a helper of its own.
    pub turn: Option<PathBuf>,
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
    let modified = meta
        .modified()
        .ok()
        .and_then(|at| at.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map_or(0, |at| at.as_nanos());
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

const TIMEOUT: &str = "didn't answer while scanning";

fn timed_out(failure: &ScanFailure) -> bool {
    failure.why == TIMEOUT || (failure.why.starts_with("it took longer than ") && failure.why.ends_with(" s to read"))
}

/// How one helper run went.
#[derive(Debug, Clone, PartialEq)]
pub enum Ran {
    /// It read the bundle (what it found and what failed).
    Read(ScanReport),
    /// It died or hung: the bundle crashed it.
    Crashed(String),
    /// It never started (not there, not runnable): nothing was learned of
    /// the bundle, so nothing of it is kept.
    Unstarted(String),
}

/// How many times a helper that's "text file busy" is started again.
const BUSY_TRIES: usize = 1_000;

/// `command` started. A program just written is "text file busy" while any
/// process forked before its file was closed still holds it open (until that
/// process runs what it forked for, which is at once): started again until
/// it isn't, a bounded number of times.
fn start(command: &mut Command) -> std::io::Result<std::process::Child> {
    let mut tries = 0;
    loop {
        match command.spawn() {
            Err(why) if why.kind() == std::io::ErrorKind::ExecutableFileBusy && tries < BUSY_TRIES => {
                tries += 1;
                std::thread::yield_now();
            }
            started => return started,
        }
    }
}

/// Read `bundle` with the helper, bounded by `timeout` and [`OUTPUT_CAP`].
///
/// The helper's word is its one line, taken as soon as it's said: what a
/// plug-in started may hold the helper's output open long after (a Windows
/// plug-in's bridge does), and waiting for it to close took every one of
/// them for hung. The helper's input is the other way round: it closes when
/// this gives up or this program dies, and the helper then ends.
pub fn read_bundle(program: &Path, format: Format, bundle: &Path, timeout: Duration) -> Ran {
    let mut command = Command::new(program);
    command
        .arg("scan")
        .env("FTS_SANDBOX_PARENT", std::process::id().to_string())
        .arg(format.prefix())
        .arg(bundle)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = match start(&mut command) {
        Ok(child) => child,
        Err(why) => return Ran::Unstarted(format!("the scan helper {} didn't start: {why}", program.display())),
    };
    let Some(stdout) = child.stdout.take() else {
        return Ran::Crashed("the scan helper has no output".into());
    };
    let (said, heard) = mpsc::channel();
    std::thread::spawn(move || {
        // The scan waits on the other end, or has given up on it.
        let _ = said.send(helpers_line(BufReader::new(stdout.take(OUTPUT_CAP))));
    });
    let heard = heard.recv_timeout(timeout);
    let status = end(&mut child);
    match heard {
        Err(_) => Ran::Crashed(TIMEOUT.into()),
        Ok(Some(line)) => match serde_json::from_str::<ScanReport>(&line) {
            Ok(report) => Ran::Read(report),
            Err(why) => Ran::Crashed(format!("the scan helper's answer didn't read: {why}")),
        },
        Ok(None) => Ran::Crashed(match status {
            Ok(status) => format!("it ended the scan helper ({status})"),
            Err(why) => why.to_string(),
        }),
    }
}

/// What follows [`PREFIX`] on the helper's line, once it's said; `None` if
/// the output ends (or can't be read) without it.
fn helpers_line(mut output: impl BufRead) -> Option<String> {
    let mut line = Vec::new();
    while output.read_until(b'\n', &mut line).is_ok_and(|read| read > 0) {
        if let Some(said) = String::from_utf8_lossy(&line).strip_prefix(PREFIX) {
            return Some(said.to_owned());
        }
        line.clear();
    }
    None
}

/// The helper ended: its input closed, which it ends at (after what the
/// plug-in started), and killed if it hasn't by [`ENDS_WITHIN`].
fn end(child: &mut std::process::Child) -> std::io::Result<std::process::ExitStatus> {
    drop(child.stdin.take());
    let asked = Instant::now();
    while asked.elapsed() < ENDS_WITHIN {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    // Already gone is what was wanted.
    let _ = child.kill();
    child.wait()
}

/// Every format's bundles, read out of process, what was read kept.
pub struct ScanCatalog {
    setup: Setup,
    kept: Mutex<BTreeMap<PathBuf, Kept>>,
    // Only failures in the latest scan of the configured folders. The
    // cache can also have entries from folders no longer in use.
    timeouts: Mutex<Vec<(Format, Vec<String>)>>,
    /// Names of plug-ins wanted now (a project's): their bundles go first.
    wanted: Mutex<Vec<Wanted>>,
    progress: Mutex<Watch>,
    changed: Condvar,
}

/// How the catalog's scans are going.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Watch {
    /// Bundles read (or taken from the cache) since the catalog was made,
    /// over every scan: it grows by one as each is known.
    pub generation: u64,
    /// How many scans are going now.
    pub scanning: usize,
}

/// The bundles a scan has still to take, each with its place in the order.
type Queue = Mutex<VecDeque<(usize, PathBuf)>>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl ScanCatalog {
    pub fn new(setup: Setup) -> ScanCatalog {
        let kept = setup.cache.as_deref().and_then(load_cache).unwrap_or_default();
        ScanCatalog {
            setup,
            kept: Mutex::new(kept),
            timeouts: Mutex::default(),
            wanted: Mutex::new(Vec::new()),
            progress: Mutex::new(Watch::default()),
            changed: Condvar::new(),
        }
    }

    fn folders(&self, format: Format) -> &[PathBuf] {
        self.setup
            .folders
            .iter()
            .find(|(of, _)| *of == format)
            .map_or(&[], |(_, folders)| folders)
    }

    /// Read `format`'s bundles: each one changed since it was last read,
    /// by the helper; the rest from what was kept. A bundle that crashed
    /// or hung the helper is a failure, and isn't read again until it
    /// changes.
    pub fn scan(&self, format: Format) -> ScanReport {
        self.scan_each(format, &|_| {})
    }

    /// [`scan`](Self::scan), giving `each` every bundle's report as soon
    /// as it's known (from the helpers' threads, in no set order), before
    /// [`watch`](Self::watch) counts it. The whole report comes back in
    /// the bundles' order, as `scan`'s does.
    pub fn scan_each(&self, format: Format, each: &(dyn Fn(&ScanReport) + Sync)) -> ScanReport {
        self.collect(format, self.folders(format), each, &|_| false)
    }

    /// Explicit rescan. Try again refreshes one bundle, keeping other
    /// unchanged entries. A full rescan ignores all prior answers.
    pub fn rescan(&self, format: Format, folders: &[PathBuf], retry: Option<&Path>) -> ScanReport {
        self.collect(format, folders, &|_| {}, &|bundle| retry.is_none_or(|one| one == bundle))
    }

    /// Bundles to offer Try again for, including timeouts from earlier builds.
    pub fn timeouts(&self) -> Vec<String> {
        lock(&self.timeouts).iter().flat_map(|(_, paths)| paths.iter().cloned()).collect()
    }

    fn collect(
        &self,
        format: Format,
        folders: &[PathBuf],
        each: &(dyn Fn(&ScanReport) + Sync),
        refresh: &dyn Fn(&Path) -> bool,
    ) -> ScanReport {
        self.note(|watch| watch.scanning += 1);
        let queue = Mutex::new(bundles_in(format, folders).into_iter().enumerate().collect::<VecDeque<_>>());
        let read = Mutex::new(Vec::new());
        let take = |place: usize, kept: Kept| {
            each(&kept.report);
            self.note(|watch| watch.generation += 1);
            lock(&read).push((place, kept.report));
        };
        self.take_known(&queue, &take, refresh);
        // All known: no turn is waited for, and nothing is written.
        if !lock(&queue).is_empty() {
            let _turn = self.wait_for_turn(&queue, &take, refresh);
            self.read_the_rest(format, &queue, &take);
        }
        let mut read = read.into_inner().unwrap_or_else(PoisonError::into_inner);
        read.sort_by_key(|(place, _)| *place);
        let mut report = ScanReport::default();
        for (_, read) in read {
            report.found.extend(read.found);
            report.failed.extend(read.failed);
        }
        let paths = report
            .failed
            .iter()
            .filter(|failure| timed_out(failure))
            .map(|failure| failure.path.clone())
            .collect();
        {
            let mut timeouts = lock(&self.timeouts);
            timeouts.retain(|(of, _)| *of != format);
            timeouts.push((format, paths));
        }
        self.note(|watch| watch.scanning -= 1);
        report
    }

    /// Each queued bundle that's kept and hasn't changed, taken off `queue`
    /// and given to `take`.
    fn take_known(&self, queue: &Queue, take: &(dyn Fn(usize, Kept) + Sync), refresh: &dyn Fn(&Path) -> bool) {
        let mut known = Vec::new();
        lock(queue).retain(|(place, bundle)| match self.known(bundle).filter(|_| !refresh(bundle)) {
            Some(kept) => {
                known.push((*place, kept));
                false
            }
            None => true,
        });
        for (place, kept) in known {
            take(place, kept);
        }
    }

    /// The machine's turn to read bundles, held until dropped. While
    /// another scan has it, what that one reads is taken from the cache as
    /// it's written, and nothing left to read is the end of the wait.
    /// `None` with no turns to take, or where files can't be locked.
    fn wait_for_turn(&self, queue: &Queue, take: &(dyn Fn(usize, Kept) + Sync), refresh: &dyn Fn(&Path) -> bool) -> Option<File> {
        let path = self.setup.turn.as_deref()?;
        let _ = path.parent().map(std::fs::create_dir_all);
        let turn = File::options().create(true).append(true).open(path).ok()?;
        let mut seen = None;
        loop {
            let mine = match turn.try_lock() {
                Ok(()) => true,
                Err(TryLockError::WouldBlock) => false,
                Err(TryLockError::Error(_)) => return None,
            };
            // After the lock: whoever let it go had written all it read.
            let written = self.setup.cache.as_deref().map(stamp_of);
            if written != seen {
                seen = written;
                self.take_in_cache();
                self.take_known(queue, take, refresh);
            }
            if mine || lock(queue).is_empty() {
                return Some(turn);
            }
            std::thread::sleep(TURN_LOOK);
        }
    }

    /// Every bundle left in `queue` read, [`helpers_at_once`] at a time,
    /// and what was read written.
    fn read_the_rest(&self, format: Format, queue: &Queue, take: &(dyn Fn(usize, Kept) + Sync)) {
        let left = lock(queue).len();
        if left == 0 {
            return;
        }
        let saved = Mutex::new(Instant::now());
        std::thread::scope(|scope| {
            for _ in 0..helpers_at_once().min(left) {
                scope.spawn(|| {
                    while let Some((place, bundle)) = self.next(queue) {
                        take(place, self.read(format, &bundle));
                        self.save_if_due(&saved);
                    }
                });
            }
        });
        self.save();
    }

    /// A plug-in wanted now, by its name as a project names it ("Pro-Q 4",
    /// "VST3: Pro-Q 4 (FabFilter)"): a scan going on reads the bundles
    /// whose file has that name before the rest.
    pub fn want(&self, name: &str) {
        let name = plain_name(name);
        let mut wanted = lock(&self.wanted);
        if !name.name.is_empty() && !wanted.contains(&name) {
            wanted.push(name);
        }
    }

    /// How the scans are going now.
    pub fn watch(&self) -> Watch {
        *lock(&self.progress)
    }

    /// Wait (at most `timeout`) until the catalog has read more than
    /// `generation` bundles or no scan is going, and say how it is then.
    pub fn wait(&self, generation: u64, timeout: Duration) -> Watch {
        let progress = lock(&self.progress);
        let (progress, _) = self
            .changed
            .wait_timeout_while(progress, timeout, |watch| watch.generation <= generation && watch.scanning > 0)
            .unwrap_or_else(PoisonError::into_inner);
        *progress
    }

    fn note(&self, change: impl FnOnce(&mut Watch)) {
        change(&mut lock(&self.progress));
        self.changed.notify_all();
    }

    /// The next bundle to read: the first a wanted name names, else the
    /// first in order.
    fn next(&self, queue: &Queue) -> Option<(usize, PathBuf)> {
        let wanted = lock(&self.wanted).clone();
        let mut queue = lock(queue);
        let first = queue.iter().position(|(_, bundle)| names_one_of(bundle, &wanted)).unwrap_or(0);
        queue.remove(first)
    }

    /// What `bundle` held when it was read, if it hasn't changed since.
    fn known(&self, bundle: &Path) -> Option<Kept> {
        let kept = lock(&self.kept).get(bundle).cloned()?;
        (kept.stamp == stamp_of(bundle)).then_some(kept)
    }

    /// What `bundle` holds, read now and kept.
    fn read(&self, format: Format, bundle: &Path) -> Kept {
        let stamp = stamp_of(bundle);
        let failed = |why| Kept {
            stamp,
            report: ScanReport {
                failed: vec![ScanFailure {
                    path: bundle.display().to_string(),
                    why,
                }],
                ..ScanReport::default()
            },
        };
        let kept = match read_bundle(&self.setup.program, format, bundle, self.setup.timeout) {
            Ran::Read(report) => Kept { stamp, report },
            Ran::Crashed(why) => failed(why),
            // Said this time, and read again the next: the bundle may be fine.
            Ran::Unstarted(why) => return failed(why),
        };
        lock(&self.kept).insert(bundle.to_path_buf(), kept.clone());
        kept
    }

    /// Write the cache if [`SAVE_EVERY`] has gone by since it last was.
    fn save_if_due(&self, saved: &Mutex<Instant>) {
        let mut saved = lock(saved);
        if saved.elapsed() >= SAVE_EVERY {
            *saved = Instant::now();
            drop(saved);
            self.save();
        }
    }

    /// Written with what others wrote since this catalog last looked, so
    /// one program never loses another's reading.
    fn save(&self) {
        let Some(cache) = &self.setup.cache else { return };
        self.take_in_cache();
        let kept = lock(&self.kept).clone();
        // Nothing learned: a cache that's there isn't written over with it.
        if !kept.is_empty() {
            // A cache that can't be written only costs a read next time.
            let _ = save_cache(cache, &kept);
        }
    }

    /// The cache's reading of every bundle this catalog doesn't know as it
    /// is now.
    fn take_in_cache(&self) {
        let Some(written) = self.setup.cache.as_deref().and_then(load_cache) else {
            return;
        };
        let mut kept = lock(&self.kept);
        for (bundle, theirs) in written {
            if kept
                .get(&bundle)
                .is_none_or(|ours| ours.stamp != theirs.stamp && ours.stamp != stamp_of(&bundle))
            {
                kept.insert(bundle, theirs);
            }
        }
    }
}

/// One format a scan in the background reads, and the host taking in what
/// it finds.
pub struct Taking {
    pub format: Format,
    /// Each bundle's report, as soon as it's known.
    pub some: Box<dyn Fn(&ScanReport) + Send + Sync>,
    /// The whole report, once every bundle of the format is read.
    pub whole: Box<dyn FnOnce(ScanReport) + Send>,
}

/// Scans going on in the background ([`ScanCatalog::in_background`]), as
/// the engine waits on them: its `plugin_host::PluginCatalog`.
pub struct Background(Arc<ScanCatalog>);

impl ScanCatalog {
    /// Read each of `takers`' formats in turn, on a thread of its own, each
    /// bundle's report handed to its format's taker as it's known and the
    /// whole at the format's end. The catalog is scanning from now until
    /// the last format has been taken in, so a host told it's scanning
    /// before this is called never finds the catalog idle while its format
    /// waits its turn.
    pub fn in_background(self: &Arc<Self>, takers: Vec<Taking>) -> Arc<Background> {
        self.note(|watch| watch.scanning += 1);
        let slot = Arc::new(Mutex::new(Some(takers)));
        let (catalog, taking) = (Arc::clone(self), Arc::clone(&slot));
        let spawned = std::thread::Builder::new()
            .name("plug-in scan".into())
            .spawn(move || catalog.take_each(lock(&taking).take().unwrap_or_default()));
        if spawned.is_err() {
            // No thread: read here, rather than leave the hosts waiting on
            // a scan that never runs.
            self.take_each(lock(&slot).take().unwrap_or_default());
        }
        Arc::new(Background(Arc::clone(self)))
    }

    fn take_each(&self, takers: Vec<Taking>) {
        for taker in takers {
            let whole = self.scan_each(taker.format, &*taker.some);
            (taker.whole)(whole);
        }
        self.note(|watch| watch.scanning -= 1);
    }
}

impl plugin_host::PluginCatalog for Background {
    fn timeouts(&self) -> Vec<String> {
        self.0.timeouts()
    }

    fn generation(&self) -> u64 {
        self.0.watch().generation
    }

    fn scanning(&self) -> bool {
        self.0.watch().scanning > 0
    }

    fn wait(&self, generation: u64, timeout: Duration) -> u64 {
        self.0.wait(generation, timeout).generation
    }

    fn want(&self, name: &str) {
        self.0.want(name);
    }
}

/// A plug-in's name as a project names it (`VST3: Pro-Q 4 (FabFilter)`,
/// `Pro-C 3`): in lower case, without REAPER's format before it, its
/// maker (in brackets after it) kept apart. A slot renamed in brackets
/// (`Pro-Q 4 (stem master)`) gives a "maker" no bundle has, which matches
/// nothing more than the name alone does.
fn plain_name(name: &str) -> Wanted {
    let name = name.split_once(": ").map_or(name, |(_, rest)| rest);
    let (name, maker) = match name.rfind(" (") {
        Some(at) if name.ends_with(')') => (&name[..at], Some(name[at + 2..name.len() - 1].trim().to_lowercase())),
        _ => (name, None),
    };
    Wanted {
        name: name.trim().to_lowercase(),
        maker,
    }
}

/// A plug-in asked for by name, before the scan has found it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Wanted {
    name: String,
    maker: Option<String>,
}

/// Whether `bundle`'s file is named for one of `wanted`: its name alone,
/// or after its maker or anything else (`FabFilter Pro-Q 4.vst3`).
fn names_one_of(bundle: &Path, wanted: &[Wanted]) -> bool {
    let Some(stem) = bundle.file_stem().and_then(|stem| stem.to_str()) else {
        return false;
    };
    let stem = stem.to_lowercase();
    wanted.iter().any(|wanted| {
        stem == wanted.name
            || stem.ends_with(&format!(" {}", wanted.name))
            || wanted
                .maker
                .as_ref()
                .is_some_and(|maker| stem == format!("{maker} {}", wanted.name))
    })
}

/// Which helper's reports a cache holds. Raised whenever the helper reads a
/// bundle differently, so what an older one reported (a failure above all)
/// is read again: a cache of another revision, or from before there were
/// revisions, is dropped whole. 2: VST3 bundles are entered by
/// `bundleEntry` on macOS (FabFilter's Pro-L 2 aborted the helper before).
/// 3: a macOS bundle's library is the executable its `Info.plist` names
/// (every Ozone 12 bundle's is `PluginHooksVST3`; each failed before).
/// 4: a helper that didn't start is no longer kept as the bundle's failure
/// (an engine run without `sandboxed-plugin` beside it lost every plug-in
/// for good). 5: a plug-in whose bridge held the helper's output open is no
/// longer taken for hung (every Windows plug-in on Linux was).
pub const CACHE_REVISION: u32 = 5;

/// The cache's file: the revision it was written under, and every bundle's.
#[derive(Serialize, Deserialize)]
struct CacheFile<K> {
    revision: u32,
    bundles: K,
}

fn load_cache(path: &Path) -> Option<BTreeMap<PathBuf, Kept>> {
    let file: CacheFile<BTreeMap<PathBuf, Kept>> = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    (file.revision == CACHE_REVISION).then_some(file.bundles)
}

/// Written beside itself and moved into place, so a reader (another
/// Session) never sees half a file. The name it's written under is this
/// thread's own: two engines of one program writing one name moved half a
/// file into place, which then read as no cache at all.
fn save_cache(path: &Path, kept: &BTreeMap<PathBuf, Kept>) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut writing = path.as_os_str().to_owned();
    writing.push(format!(".{}-{:?}.tmp", std::process::id(), std::thread::current().id()));
    let writing = PathBuf::from(writing);
    let file = CacheFile {
        revision: CACHE_REVISION,
        bundles: kept,
    };
    std::fs::write(&writing, serde_json::to_vec(&file).map_err(std::io::Error::other)?)?;
    std::fs::rename(&writing, path)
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
        assert_eq!(
            read_bundle(&program, Format::Clap, Path::new("/x.clap"), Duration::from_secs(5)),
            Ran::Read(ScanReport::default())
        );
    }

    #[test]
    fn a_helper_that_hangs_is_killed_at_its_time() {
        let program = helper("hang", "exec sleep 30");
        let started = std::time::Instant::now();
        let ran = read_bundle(&program, Format::Vst3, Path::new("/x.vst3"), Duration::from_millis(300));
        assert!(matches!(ran, Ran::Crashed(ref why) if why == TIMEOUT), "{ran:?}");
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_helper_that_dies_saying_nothing_crashed() {
        let program = helper("dies", "kill -9 $$");
        assert!(matches!(
            read_bundle(&program, Format::Clap, Path::new("/x.clap"), Duration::from_secs(5)),
            Ran::Crashed(_)
        ));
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
            turn: None,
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
            turn: None,
        });
        assert!(
            again.scan(Format::Clap).failed.is_empty(),
            "the cache carried over: the failing helper never ran"
        );
    }

    #[test]
    fn a_cache_from_another_helper_revision_is_read_again() {
        let folder = bundles("revision", 1);
        let cache = folder.join("cache.json");
        // What an older helper kept: the bundle crashed it.
        catalog(helper("crashing", "kill -ABRT $$"), &folder, Some(cache.clone())).scan(Format::Clap);
        let kept = std::fs::read_to_string(&cache).unwrap();
        assert!(kept.contains(&format!("\"revision\":{CACHE_REVISION}")), "{kept}");
        for older in [kept.replace(&format!("\"revision\":{CACHE_REVISION}"), "\"revision\":1"), {
            // From before there were revisions: the bundles alone.
            let file: serde_json::Value = serde_json::from_str(&kept).unwrap();
            file["bundles"].to_string()
        }] {
            std::fs::write(&cache, older).unwrap();
            let report = catalog(helper("fixed", &format!("echo '{PREFIX}{EMPTY}'")), &folder, Some(cache.clone())).scan(Format::Clap);
            assert!(report.failed.is_empty(), "the older failure was dropped and the bundle read again");
        }
    }

    #[test]
    fn a_helper_that_never_started_is_said_and_not_kept() {
        let folder = bundles("unstarted", 1);
        let cache = folder.join("cache.json");
        let report = catalog(folder.join("no-such-helper"), &folder, Some(cache.clone())).scan(Format::Clap);
        assert_eq!(report.failed.len(), 1, "said this time: {report:?}");
        assert!(report.failed[0].why.contains("didn't start"), "{report:?}");
        let report = catalog(helper("there-now", &format!("echo '{PREFIX}{EMPTY}'")), &folder, Some(cache)).scan(Format::Clap);
        assert!(report.failed.is_empty(), "read once the helper is there: {report:?}");
    }

    /// `count` bundles `B0.clap`… in a fresh folder named for `name`.
    fn bundles(name: &str, count: usize) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("plugin-scan-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        for n in 0..count {
            std::fs::create_dir_all(folder.join(format!("B{n}.clap"))).unwrap();
        }
        folder
    }

    /// A catalog whose helpers may take a minute: what these tests hold up,
    /// they hold up until something happens, however busy the machine.
    fn catalog(program: PathBuf, folder: &Path, cache: Option<PathBuf>) -> ScanCatalog {
        ScanCatalog::new(Setup {
            program,
            folders: vec![(Format::Clap, vec![folder.to_path_buf()])],
            cache,
            timeout: Duration::from_secs(60),
            turn: None,
        })
    }

    /// Shell that waits until `condition` holds.
    fn until(condition: &str) -> String {
        format!("while ! {condition}; do sleep 0.02; done")
    }

    /// Each helper answers only once as many as a scan starts at once
    /// ([`helpers_at_once`], a setting's say included) are reading: one
    /// after another, the first would wait for ever.
    #[test]
    fn helpers_read_bundles_at_once() {
        let at_once = helpers_at_once();
        let folder = bundles("parallel", at_once);
        let reading = folder.join("reading");
        std::fs::create_dir(&reading).unwrap();
        let all = until(&format!("[ \"$(ls '{}' | wc -l)\" -ge {at_once} ]", reading.display()));
        let program = helper(
            "together",
            &format!(": > '{}'/$$\n{all}\necho '{PREFIX}{EMPTY}'", reading.display()),
        );
        let report = catalog(program, &folder, None).scan(Format::Clap);
        assert!(report.failed.is_empty(), "{report:?}");
    }

    #[test]
    fn the_report_keeps_the_bundles_order_however_they_were_read() {
        let folder = bundles("order", 12);
        // Each says it failed, with its bundle's path: the order is seen.
        let program = helper(
            "names",
            &format!("echo '{PREFIX}{{\"found\":[],\"failed\":[{{\"path\":\"'\"$3\"'\",\"why\":\"x\"}}],\"blocked\":[]}}'"),
        );
        let report = catalog(program, &folder, None).scan(Format::Clap);
        let paths: Vec<String> = report.failed.iter().map(|failure| failure.path.clone()).collect();
        let expected: Vec<String> = bundles_in(Format::Clap, std::slice::from_ref(&folder))
            .iter()
            .map(|bundle| bundle.display().to_string())
            .collect();
        assert_eq!(paths, expected);
    }

    /// The last bundle, wanted, is the first one taken; the rest keep their
    /// order. (Which helper says so first is the machine's business: they
    /// start together.)
    #[test]
    fn a_wanted_plug_ins_bundle_is_read_first() {
        let folder = bundles("wanted", 30);
        let catalog = catalog(helper("wanted", &format!("echo '{PREFIX}{EMPTY}'")), &folder, None);
        catalog.want("CLAP: B27 (Someone)");
        assert_eq!(lock(&catalog.wanted).len(), 1);
        let bundles = bundles_in(Format::Clap, std::slice::from_ref(&folder));
        let queue = Mutex::new(bundles.iter().cloned().enumerate().collect::<VecDeque<_>>());
        let taken: Vec<PathBuf> = std::iter::from_fn(|| catalog.next(&queue)).map(|(_, bundle)| bundle).collect();
        let wanted = folder.join("B27.clap");
        let rest = bundles.iter().filter(|bundle| **bundle != wanted);
        assert_eq!(
            taken.iter().collect::<Vec<_>>(),
            std::iter::once(&wanted).chain(rest).collect::<Vec<_>>()
        );
        assert!(catalog.scan(Format::Clap).failed.is_empty(), "and the scan reads them all");
    }

    /// The cache is written as the scan goes, not only at its end: the
    /// first bundle is read once [`SAVE_EVERY`] has gone by, and the rest
    /// wait until the test has seen the cache.
    #[test]
    fn a_scan_cut_short_keeps_what_it_read() {
        let folder = bundles("cut-short", HELPERS + 1);
        let (cache, seen) = (folder.join("cache.json"), folder.join("seen"));
        let wait = until(&format!("[ -e '{}' ]", seen.display()));
        let program = helper(
            "cut",
            &format!(
                "case \"$3\" in *B0.clap) sleep {} ;; *) {wait} ;; esac\necho '{PREFIX}{EMPTY}'",
                SAVE_EVERY.as_secs() + 1
            ),
        );
        let scanning = catalog(program, &folder, Some(cache.clone()));
        std::thread::scope(|scope| {
            scope.spawn(|| scanning.scan(Format::Clap));
            let began = Instant::now();
            while !cache.exists() && began.elapsed() < Duration::from_secs(50) {
                std::thread::sleep(Duration::from_millis(20));
            }
            let (written, going) = (cache.exists(), scanning.watch().scanning);
            std::fs::write(&seen, "").unwrap(); // Before anything is asserted: the scan is waiting for it.
            assert!(written, "nothing written while the scan went on");
            assert_eq!(going, 1, "written before the scan ended");
        });
        let kept = load_cache(&cache).expect("a cache");
        assert_eq!(kept.len(), HELPERS + 1, "and whole at its end");
    }

    /// A catalog of a few bundles of each format, read in the background.
    fn reading_in_the_background() -> Arc<dyn plugin_host::PluginCatalog> {
        let folder = bundles("conformance", 4);
        std::fs::create_dir_all(folder.join("V.vst3")).unwrap();
        let catalog = Arc::new(ScanCatalog::new(Setup {
            program: helper("conformance", &format!("echo '{PREFIX}{EMPTY}'")),
            folders: vec![(Format::Clap, vec![folder.clone()]), (Format::Vst3, vec![folder])],
            cache: None,
            timeout: Duration::from_secs(10),
            turn: None,
        }));
        let taking = |format| Taking {
            format,
            some: Box::new(|_| {}),
            whole: Box::new(|_| {}),
        };
        catalog.in_background(vec![taking(Format::Clap), taking(Format::Vst3)])
    }

    plugin_host_conformance::suite!(catalog: reading_in_the_background);

    /// In the background, each format is read in turn and handed to its
    /// own taker (each bundle, then the whole), and the catalog is scanning
    /// from the call until the last format is taken in.
    #[test]
    fn a_scan_in_the_background_reads_each_format_in_turn() {
        use plugin_host::PluginCatalog as _;
        let folder = bundles("background", 3);
        for n in 0..2 {
            std::fs::create_dir_all(folder.join(format!("V{n}.vst3"))).unwrap();
        }
        let catalog = Arc::new(ScanCatalog::new(Setup {
            program: helper("background", &format!("echo '{PREFIX}{EMPTY}'")),
            folders: vec![(Format::Clap, vec![folder.clone()]), (Format::Vst3, vec![folder.clone()])],
            cache: None,
            timeout: Duration::from_secs(10),
            turn: None,
        }));
        let (told, heard) = mpsc::channel();
        let taking = |format: Format| {
            let (some, whole) = (told.clone(), told.clone());
            Taking {
                format,
                some: Box::new(move |_| some.send((format, false)).unwrap()),
                whole: Box::new(move |_| whole.send((format, true)).unwrap()),
            }
        };
        let background = catalog.in_background(vec![taking(Format::Clap), taking(Format::Vst3)]);
        assert!(background.scanning(), "scanning from the call on");
        drop(told);
        let heard: Vec<(Format, bool)> = heard.iter().collect();
        let each = |format, bundles| std::iter::repeat_n((format, false), bundles).chain([(format, true)]);
        assert_eq!(heard, each(Format::Clap, 3).chain(each(Format::Vst3, 2)).collect::<Vec<_>>());
        background.wait(u64::MAX, Duration::from_secs(10));
        assert!(!background.scanning(), "done once the last format is taken in");
        assert_eq!(background.generation(), 5, "every bundle counted");
    }

    #[test]
    fn a_watch_counts_each_bundle_and_says_when_the_scan_ends() {
        let folder = bundles("watch", 5);
        let catalog = catalog(helper("watching", &format!("echo '{PREFIX}{EMPTY}'")), &folder, None);
        assert_eq!(
            catalog.watch(),
            Watch {
                generation: 0,
                scanning: 0
            }
        );
        let seen = Mutex::new(0);
        catalog.scan_each(Format::Clap, &|_| *lock(&seen) += 1);
        assert_eq!(*lock(&seen), 5);
        assert_eq!(
            catalog.watch(),
            Watch {
                generation: 5,
                scanning: 0
            }
        );
        assert_eq!(
            catalog.wait(5, Duration::from_secs(5)),
            Watch {
                generation: 5,
                scanning: 0
            },
            "no scan going: no wait"
        );
    }

    #[test]
    fn a_wanted_name_finds_its_bundle_with_or_without_its_maker() {
        let wanted = |names: &[&str]| names.iter().map(|name| plain_name(name)).collect::<Vec<_>>();
        let pro_q = wanted(&["VST3: Pro-Q 4 (FabFilter)"]);
        assert!(names_one_of(Path::new("/v/FabFilter Pro-Q 4.vst3"), &pro_q), "maker first");
        assert!(names_one_of(Path::new("/v/Pro-Q 4.vst3"), &pro_q), "the name alone");
        assert!(!names_one_of(Path::new("/v/FabFilter Pro-Q 3.vst3"), &pro_q));
        assert!(!names_one_of(Path::new("/v/Pro-Q 44.vst3"), &pro_q));
        assert!(
            names_one_of(Path::new("/v/FabFilter Pro-Q 4.vst3"), &wanted(&["Pro-Q 4 (stem master)"])),
            "a renamed slot"
        );
        assert!(names_one_of(
            Path::new("/u/FTS EQ.vst3"),
            &wanted(&["VST3: FTS EQ (FastTrackStudio)"])
        ));
        assert!(names_one_of(Path::new("/v/Twin 3.vst3"), &wanted(&["VST3i: Twin 3 (FabFilter)"])));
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
        assert!(
            standard_folders(Format::Js, &|_| None, None)
                .iter()
                .all(|folder| !folder.starts_with("~"))
        );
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

    /// A helper that says how many of it are running as it runs, and which
    /// bundle it read, in `folder`'s `seen`.
    fn counting(folder: &Path) -> PathBuf {
        let running = folder.join("running");
        std::fs::create_dir_all(&running).unwrap();
        let (running, seen) = (running.display(), folder.join("seen"));
        let body = format!(
            ": > '{running}'/$$\necho \"$(ls '{running}' | wc -l) $3\" >> '{}'\nsleep 0.05\nrm '{running}'/$$\necho '{PREFIX}{EMPTY}'",
            seen.display()
        );
        helper(&format!("counting-{}", folder.file_name().unwrap().display()), &body)
    }

    /// What [`counting`]'s helpers said: the most running at once, and every
    /// bundle read, in order.
    fn counted(folder: &Path) -> (usize, Vec<String>) {
        let seen = std::fs::read_to_string(folder.join("seen")).unwrap();
        let (running, mut read): (Vec<usize>, Vec<String>) = seen
            .lines()
            .filter_map(|line| line.split_once(' '))
            .map(|(n, bundle)| (n.trim().parse::<usize>().unwrap(), bundle.to_string()))
            .unzip();
        read.sort();
        (running.into_iter().max().unwrap_or(0), read)
    }

    /// Twenty engines open at once, none knowing any plug-in (what left
    /// 2,600 Wine processes on a machine): one scans, with the cap's few
    /// helpers, and the others take what it read.
    #[test]
    fn twenty_scans_at_once_read_each_bundle_once_and_never_more_than_the_cap_at_a_time() {
        let folder = bundles("storm", 12);
        let program = counting(&folder);
        std::thread::scope(|scope| {
            for _ in 0..20 {
                scope.spawn(|| {
                    let catalog = ScanCatalog::new(Setup {
                        turn: Some(folder.join("turn")),
                        ..catalog(program.clone(), &folder, Some(folder.join("cache.json"))).setup
                    });
                    catalog.scan(Format::Clap);
                    assert_eq!(catalog.watch().generation, 12, "every scan knows every bundle");
                });
            }
        });
        let (most, read) = counted(&folder);
        assert!(most <= helpers_at_once(), "{most} helpers at once");
        assert_eq!(read.len(), 12, "each bundle read once: {read:?}");
    }

    /// Scans that share no cache (another user's, a test's) still take
    /// turns: the cap is the machine's.
    #[test]
    fn scans_with_caches_of_their_own_still_keep_to_the_cap() {
        let folder = bundles("apart", 6);
        let program = counting(&folder);
        std::thread::scope(|scope| {
            for _ in 0..6 {
                scope.spawn(|| {
                    ScanCatalog::new(Setup {
                        turn: Some(folder.join("turn")),
                        ..catalog(program.clone(), &folder, None).setup
                    })
                    .scan(Format::Clap)
                });
            }
        });
        let (most, read) = counted(&folder);
        assert!(most <= helpers_at_once(), "{most} helpers at once");
        assert_eq!(read.len(), 36, "each scan read them all");
    }

    /// Everything known: read from what was kept with another scan holding
    /// the turn, not waited for.
    #[test]
    fn a_scan_that_knows_every_bundle_waits_for_no_turn() {
        let folder = bundles("known", 3);
        let setup = Setup {
            turn: Some(folder.join("turn")),
            ..catalog(
                helper("known", &format!("echo '{PREFIX}{EMPTY}'")),
                &folder,
                Some(folder.join("cache.json")),
            )
            .setup
        };
        ScanCatalog::new(setup.clone()).scan(Format::Clap);
        let held = File::options().append(true).open(folder.join("turn")).unwrap();
        held.lock().unwrap();
        let again = ScanCatalog::new(setup);
        again.scan(Format::Clap);
        assert_eq!(again.watch().generation, 3);
    }

    /// Many engines of one program writing one cache: whoever reads it, at
    /// any moment, finds it whole.
    #[test]
    fn a_cache_written_by_many_at_once_always_reads() {
        let folder = bundles("torn", 0);
        let cache = folder.join("cache.json");
        let report = ScanReport::default();
        let kept: BTreeMap<PathBuf, Kept> = (0..400)
            .map(|n| {
                (
                    folder.join(format!("Plug-in {n}.clap")),
                    Kept {
                        stamp: Stamp { bytes: n, modified: 0 },
                        report: report.clone(),
                    },
                )
            })
            .collect();
        save_cache(&cache, &kept).unwrap();
        std::thread::scope(|scope| {
            let writers: Vec<_> = (0..8)
                .map(|_| scope.spawn(|| (0..40).for_each(|_| save_cache(&cache, &kept).unwrap())))
                .collect();
            while writers.iter().any(|writer| !writer.is_finished()) {
                assert_eq!(load_cache(&cache).map(|read| read.len()), Some(400), "half a cache");
            }
        });
    }

    /// A program without the helper beside it learns nothing, and leaves
    /// what others read as it was.
    #[test]
    fn a_scan_that_learns_nothing_loses_nothing() {
        let folder = bundles("nothing", 2);
        let cache = folder.join("cache.json");
        let unread = ScanCatalog::new(Setup {
            folders: vec![(Format::Clap, vec![folder.clone()])],
            ..catalog(folder.join("no-such-helper"), &folder, Some(cache.clone())).setup
        });
        catalog(helper("learns", &format!("echo '{PREFIX}{EMPTY}'")), &folder, Some(cache.clone())).scan(Format::Clap);
        std::fs::write(folder.join("B0.clap").join("library"), b"changed").unwrap();
        unread.scan(Format::Clap);
        assert_eq!(load_cache(&cache).map(|kept| kept.len()), Some(2));
    }

    /// What a plug-in started holds the helper's output open: the helper
    /// had already said its line, and that is the answer.
    #[test]
    fn a_helper_is_heard_though_something_it_started_holds_its_output() {
        let program = helper("held", &format!("sleep 30 &\necho '{PREFIX}{EMPTY}'"));
        let began = Instant::now();
        assert_eq!(
            read_bundle(&program, Format::Vst3, Path::new("/x.vst3"), Duration::from_secs(20)),
            Ran::Read(ScanReport::default())
        );
        assert!(began.elapsed() < Duration::from_secs(15), "not when its output closed");
    }
}
