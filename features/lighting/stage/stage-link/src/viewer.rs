//! Studio's viewer: one `stage-viz --embed` process at a time, started
//! when a panel wants it, routed the engine's DMX, restarted when it dies,
//! and stopped when nothing wants it or Studio ends.
//!
//! [`Viewer`] is the window's handle: [`Viewer::want`] says which venue
//! and universes a panel shows (or none), [`Viewer::report`] says how the
//! viewer is, and [`Viewer::feed`] is its frames. Everything else happens
//! on a thread of the viewer's own, so a window never waits on the viewer:
//! starting it, listening on its socket, routing each universe to its
//! loopback port, noticing it died, and stopping it.
//!
//! When it dies (or says it failed) it's reported, and started again after
//! a second, then two, then three; a viewer that dies a fourth time within
//! a minute stays stopped until [`Viewer::restart`].

use std::collections::VecDeque;
use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use dmx_out::{DmxOut as _, DmxOutRef};

use crate::feed::Feed;
use crate::route::{loopback, route, unroute};
use crate::wire::{self, ToStudio, ToViewer};

/// How long a started viewer has to connect.
const CONNECT: Duration = Duration::from_secs(60);
/// How long a viewer told to stop has before it's killed.
const STOP: Duration = Duration::from_secs(3);
/// How often the viewer's thread looks at its process.
const LOOK: Duration = Duration::from_millis(100);
/// Deaths within [`CRASH_WINDOW`] after which it waits for a restart.
const CRASHES: usize = 3;
const CRASH_WINDOW: Duration = Duration::from_secs(60);
/// Lines of the viewer's own output kept, for saying why it died.
const TAIL: usize = 12;

/// The environment variables a stand-in viewer reads its details from
/// ([`Details::Env`]).
pub const SOCKET_ENV: &str = "STAGE_LINK_SOCKET";
pub const VENUE_ENV: &str = "STAGE_LINK_VENUE";
pub const UNIVERSES_ENV: &str = "STAGE_LINK_UNIVERSES";

/// How the viewer is given its socket, venue and universes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Details {
    /// `--embed <socket> --venue <dir> --max-universe <n>`: `stage-viz`.
    Args,
    /// In [`SOCKET_ENV`], [`VENUE_ENV`] and [`UNIVERSES_ENV`]: a stand-in
    /// that is a test binary run again, which takes no arguments of ours.
    Env,
}

/// The viewer's program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Program {
    pub path: PathBuf,
    /// Before ours.
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub details: Details,
}

impl Program {
    /// `stage-viz` at `path`.
    #[must_use]
    pub fn stage_viz(path: PathBuf) -> Program {
        Program { path, args: Vec::new(), env: Vec::new(), details: Details::Args }
    }
}

/// What a panel shows: the venue's folder and the universes its patch uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Want {
    pub venue: PathBuf,
    pub universes: Vec<u16>,
}

/// How the viewer is.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Status {
    /// Nothing wants it.
    #[default]
    Off,
    /// No program at the path looked at.
    Missing { looked: PathBuf },
    Starting { venue: String },
    Running { venue: String, sacn_port: u16 },
    /// It died or failed: `why`, and whether it's being started again.
    Stopped { why: String, restarting: bool },
}

/// The viewer as the window reads it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Report {
    pub status: Status,
    /// Processes started, ever.
    pub started: u32,
    /// The one running now.
    pub pid: Option<u32>,
    /// Times it died.
    pub died: u32,
    /// The universes routed to it now.
    pub routed: Vec<u16>,
    /// The viewer's thread has ended (after [`Viewer::close`]).
    pub closed: bool,
}

enum Command_ {
    Want(Option<Want>),
    Restart,
    Quit,
}

/// The window's handle on the viewer. Dropping it stops the viewer.
pub struct Viewer {
    tell: Sender<Command_>,
    report: Shared,
    feed: Feed,
}

/// The report, and a signal each time it changes.
type Shared = Arc<(Mutex<Report>, Condvar)>;

impl Viewer {
    /// The viewer's thread, nothing started yet. `outputs`: the engine's
    /// DMX output, to route each universe to the viewer (none: it shows
    /// the venue unlit).
    #[must_use]
    pub fn new(program: Program, outputs: Option<DmxOutRef>) -> Viewer {
        let (tell, told) = mpsc::channel();
        let report: Shared = Arc::default();
        let feed = Feed::new();
        let keeper = Keeper { program, outputs, report: report.clone(), feed: feed.clone(), want: None, running: None, crashes: VecDeque::new(), again_at: None };
        let spawned = std::thread::Builder::new().name("stage viewer".into()).spawn(move || keeper.keep(&told));
        if let Err(why) = spawned {
            lock(&report.0).status = Status::Stopped { why: format!("no thread for the viewer: {why}"), restarting: false };
        }
        Viewer { tell, report, feed }
    }

    /// Show `want` (a venue and its universes), or nothing.
    pub fn want(&self, want: Option<Want>) {
        let _ = self.tell.send(Command_::Want(want));
    }

    /// Start a stopped viewer again now.
    pub fn restart(&self) {
        let _ = self.tell.send(Command_::Restart);
    }

    #[must_use]
    pub fn report(&self) -> Report {
        lock(&self.report.0).clone()
    }

    /// Wait at most `within` for the report to be as `wanted` says: the
    /// report then, or `None` if it never was.
    pub fn wait_until(&self, within: Duration, wanted: impl Fn(&Report) -> bool) -> Option<Report> {
        let until = Instant::now() + within;
        let mut report = lock(&self.report.0);
        while !wanted(&report) {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            report = self.report.1.wait_timeout(report, left).unwrap_or_else(PoisonError::into_inner).0;
        }
        Some(report.clone())
    }

    #[must_use]
    pub fn feed(&self) -> &Feed {
        &self.feed
    }
}

impl Viewer {
    /// Stop the viewer and wait at most `within` for its process to be
    /// gone; whether it was. (Dropping the handle stops it without waiting.)
    #[must_use]
    pub fn close(self, within: Duration) -> bool {
        let _ = self.tell.send(Command_::Quit);
        self.wait_until(within, |report| report.closed).is_some()
    }
}

impl Drop for Viewer {
    fn drop(&mut self) {
        let _ = self.tell.send(Command_::Quit);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the link's threads tell the keeper.
enum Heard {
    Ready { sacn_port: u16 },
    Failed { why: String },
    /// The socket closed, or never connected.
    Closed { why: Option<String> },
}

/// One viewer process and its link.
struct Running {
    child: Child,
    venue: Want,
    heard: Receiver<Heard>,
    /// Set to end the link (accept stops waiting, the socket is shut).
    stop: Arc<AtomicBool>,
    socket: PathBuf,
    stream: Arc<Mutex<Option<UnixStream>>>,
    tail: Arc<Mutex<VecDeque<String>>>,
    routed: Option<(u16, Vec<u16>)>,
}

/// The viewer's thread: owns the process.
struct Keeper {
    program: Program,
    outputs: Option<DmxOutRef>,
    report: Shared,
    feed: Feed,
    want: Option<Want>,
    running: Option<Running>,
    crashes: VecDeque<Instant>,
    /// When a stopped viewer is started again.
    again_at: Option<Instant>,
}

impl Keeper {
    fn keep(mut self, told: &Receiver<Command_>) {
        loop {
            match told.recv_timeout(LOOK) {
                Ok(Command_::Want(want)) => self.wanted(want),
                Ok(Command_::Restart) => {
                    self.crashes.clear();
                    self.again_at = Some(Instant::now());
                }
                Ok(Command_::Quit) | Err(RecvTimeoutError::Disconnected) => {
                    self.stop();
                    self.report(|report| {
                        report.status = Status::Off;
                        report.closed = true;
                    });
                    return;
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
            self.look();
        }
    }

    fn set(&self, status: Status) {
        self.report(|report| report.status = status);
    }

    /// Change the report and say it changed.
    fn report(&self, change: impl FnOnce(&mut Report)) {
        change(&mut lock(&self.report.0));
        self.report.1.notify_all();
    }

    fn wanted(&mut self, want: Option<Want>) {
        if want == self.want {
            return;
        }
        let same_venue = matches!((&want, &self.want), (Some(new), Some(old)) if new.venue == old.venue);
        self.want = want;
        match &self.want {
            None => {
                self.stop();
                self.set(Status::Off);
            }
            // The same room with other universes: routed again, not restarted.
            Some(want) if same_venue && self.running.is_some() => {
                let want = want.clone();
                if let Some(running) = &mut self.running {
                    running.venue = want;
                }
                self.reroute();
            }
            Some(_) => {
                self.stop();
                self.again_at = Some(Instant::now());
            }
        }
    }

    /// What happened since the last look: the link's news, the process's
    /// end, a start that's due.
    fn look(&mut self) {
        let mut news = Vec::new();
        if let Some(running) = &self.running {
            while let Ok(heard) = running.heard.try_recv() {
                news.push(heard);
            }
        }
        for heard in news {
            match heard {
                Heard::Ready { sacn_port } => {
                    let Some(running) = &mut self.running else { continue };
                    running.routed = Some((sacn_port, Vec::new()));
                    let venue = name_of(&running.venue.venue);
                    // Routed before it's said to run: whoever reads
                    // "running" finds the lights on their way.
                    self.reroute();
                    self.set(Status::Running { venue, sacn_port });
                }
                Heard::Failed { why } => self.died(why),
                Heard::Closed { why } => {
                    // The process's end says more; give it a moment to come.
                    if let Some(running) = &mut self.running {
                        let ended = wait(&mut running.child, Duration::from_millis(500));
                        let why = why.unwrap_or_else(|| ended.map_or_else(|| "it closed its link".into(), |status| ended_how(status, &running.tail)));
                        self.died(why);
                    }
                }
            }
        }
        if let Some(running) = &mut self.running
            && let Ok(Some(status)) = running.child.try_wait()
        {
            let why = ended_how(status, &running.tail);
            self.died(why);
        }
        if self.running.is_none()
            && self.want.is_some()
            && self.again_at.is_some_and(|at| Instant::now() >= at)
        {
            self.again_at = None;
            self.start();
        }
    }

    /// The viewer died (or failed): reported, unrouted, and started again
    /// unless it keeps dying.
    fn died(&mut self, why: String) {
        if self.running.is_none() {
            return;
        }
        self.stop();
        let now = Instant::now();
        self.crashes.push_back(now);
        while self.crashes.front().is_some_and(|at| now.duration_since(*at) > CRASH_WINDOW) {
            self.crashes.pop_front();
        }
        let restarting = self.want.is_some() && self.crashes.len() <= CRASHES;
        tracing::warn!(viewer.why = %why, viewer.restarting = restarting, "stage viewer stopped");
        if restarting {
            let deaths = u32::try_from(self.crashes.len()).unwrap_or(u32::MAX);
            self.again_at = Some(now + Duration::from_secs(u64::from(deaths)));
        }
        self.report(|report| {
            report.died += 1;
            report.status = Status::Stopped { why, restarting };
        });
    }

    fn start(&mut self) {
        let Some(want) = self.want.clone() else { return };
        if !self.program.path.is_file() {
            self.set(Status::Missing { looked: self.program.path.clone() });
            return;
        }
        match self.spawn(&want) {
            Ok(running) => {
                let pid = running.child.id();
                self.report(|report| {
                    report.started += 1;
                    report.pid = Some(pid);
                    report.status = Status::Starting { venue: name_of(&want.venue) };
                });
                self.running = Some(running);
            }
            Err(why) => {
                tracing::warn!(viewer.why = %why, "stage viewer did not start");
                self.set(Status::Stopped { why, restarting: false });
            }
        }
    }

    fn spawn(&self, want: &Want) -> Result<Running, String> {
        let socket = socket_path();
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket).map_err(|why| format!("{}: {why}", socket.display()))?;
        let mut command = Command::new(&self.program.path);
        command.args(&self.program.args).envs(self.program.env.iter().map(|(k, v)| (k, v))).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
        let universes = want.universes.iter().map(u16::to_string).collect::<Vec<_>>().join(",");
        let most = want.universes.iter().max().copied().unwrap_or(1).max(1);
        match self.program.details {
            Details::Args => {
                command.arg(wire::EMBED_FLAG).arg(&socket).arg("--venue").arg(&want.venue).arg("--max-universe").arg(most.to_string());
            }
            Details::Env => {
                command.env(SOCKET_ENV, &socket).env(VENUE_ENV, &want.venue).env(UNIVERSES_ENV, &universes);
            }
        }
        let mut child = command.spawn().map_err(|why| format!("{}: {why}", self.program.path.display()))?;
        let tail: Arc<Mutex<VecDeque<String>>> = Arc::default();
        if let Some(stderr) = child.stderr.take() {
            let keep = tail.clone();
            let _ = std::thread::Builder::new().name("stage viewer said".into()).spawn(move || said(stderr, &keep));
        }
        let (tell, heard) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stream: Arc<Mutex<Option<UnixStream>>> = Arc::default();
        let link = Link { listener, feed: self.feed.clone(), tell, stop: stop.clone(), stream: stream.clone() };
        let _ = std::thread::Builder::new().name("stage viewer link".into()).spawn(move || link.serve());
        tracing::info!(viewer.pid = child.id(), viewer.venue = %want.venue.display(), viewer.universes = %universes, "stage viewer started");
        Ok(Running { child, venue: want.clone(), heard, stop, socket, stream, tail, routed: None })
    }

    /// The universes wanted routed to the viewer's port, and no others.
    fn reroute(&mut self) {
        let (Some(outputs), Some(running)) = (&self.outputs, &mut self.running) else { return };
        let Some((port, routed)) = &mut running.routed else { return };
        let to = loopback(*port);
        for universe in routed.iter().filter(|u| !running.venue.universes.contains(u)) {
            if let Some(action) = unroute(&outputs.outputs(), *universe, to)
                && let Err(why) = outputs.execute(action)
            {
                tracing::warn!(universe, %why, "stage viewer: a universe stayed routed");
            }
        }
        routed.clear();
        for universe in &running.venue.universes {
            match route(&outputs.outputs(), *universe, to) {
                Some(action) => match outputs.execute(action) {
                    Ok(()) => routed.push(*universe),
                    Err(why) => tracing::warn!(universe, %why, "stage viewer: a universe isn't routed"),
                },
                None => routed.push(*universe),
            }
        }
        let now = routed.clone();
        self.report(|report| report.routed = now);
    }

    /// The viewer told to stop (its socket shut), given a moment, then
    /// killed; its universes unrouted.
    fn stop(&mut self) {
        let Some(mut running) = self.running.take() else { return };
        if let (Some(outputs), Some((port, routed))) = (&self.outputs, &running.routed) {
            for universe in routed {
                if let Some(action) = unroute(&outputs.outputs(), *universe, loopback(*port))
                    && let Err(why) = outputs.execute(action)
                {
                    tracing::warn!(universe, %why, "stage viewer: a universe stayed routed");
                }
            }
        }
        running.stop.store(true, Ordering::Relaxed);
        if let Some(stream) = lock(&running.stream).take() {
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
        if wait(&mut running.child, STOP).is_none() {
            let _ = running.child.kill();
            let _ = running.child.wait();
        }
        let _ = std::fs::remove_file(&running.socket);
        self.feed.disconnect();
        self.report(|report| {
            report.pid = None;
            report.routed.clear();
        });
    }
}

/// The process's end, waited for at most `within`.
fn wait(child: &mut Child, within: Duration) -> Option<ExitStatus> {
    let until = Instant::now() + within;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(20)),
            Ok(None) | Err(_) => return None,
        }
    }
}

/// How a process ended, with the last thing it said.
fn ended_how(status: ExitStatus, tail: &Mutex<VecDeque<String>>) -> String {
    let last = lock(tail).back().cloned();
    let how = match status.code() {
        Some(code) => format!("it exited ({code})"),
        None => "it was killed by a signal".to_owned(),
    };
    match last {
        Some(line) => format!("{how}: {line}"),
        None => how,
    }
}

/// The venue's name, as its folder says it.
fn name_of(venue: &Path) -> String {
    venue.file_name().map_or_else(|| venue.display().to_string(), |name| name.to_string_lossy().into_owned())
}

/// A socket path no other viewer of this process, or any process, has.
fn socket_path() -> PathBuf {
    // layout:allow(static) a count of this process's viewer sockets, for their names
    static MADE: AtomicU32 = AtomicU32::new(0);
    std::env::temp_dir().join(format!("stage-viz-{}-{}.sock", std::process::id(), MADE.fetch_add(1, Ordering::Relaxed)))
}

/// The viewer's own output: kept (the last lines) and traced.
fn said(stderr: impl std::io::Read, tail: &Mutex<VecDeque<String>>) {
    let mut lines = BufReader::new(stderr);
    let mut line = String::new();
    loop {
        line.clear();
        match lines.read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {
                let text = line.trim_end().to_owned();
                tracing::debug!(viewer.said = %text, "stage viewer");
                let mut kept = lock(tail);
                if kept.len() == TAIL {
                    kept.pop_front();
                }
                kept.push_back(text);
            }
        }
    }
}

/// The viewer's socket: the connection waited for, then its messages read
/// into the feed and the keeper's news; another thread writes what's said
/// to it.
struct Link {
    listener: UnixListener,
    feed: Feed,
    tell: Sender<Heard>,
    stop: Arc<AtomicBool>,
    stream: Arc<Mutex<Option<UnixStream>>>,
}

impl Link {
    fn serve(self) {
        let stream = match self.accept() {
            Ok(stream) => stream,
            Err(why) => {
                let _ = self.tell.send(Heard::Closed { why });
                return;
            }
        };
        let Ok(writer) = stream.try_clone() else {
            let _ = self.tell.send(Heard::Closed { why: Some("the viewer's socket couldn't be shared".into()) });
            return;
        };
        *lock(&self.stream) = stream.try_clone().ok();
        let (outbox, sent) = mpsc::channel::<ToViewer>();
        let _ = std::thread::Builder::new().name("stage viewer write".into()).spawn(move || write(writer, &sent));
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        let mut ready = false;
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            let message = match wire::read::<ToStudio>(&line) {
                Ok(message) => message,
                Err(why) => {
                    tracing::warn!(%why, "stage viewer said something else");
                    continue;
                }
            };
            match &message {
                ToStudio::Ready { version, sacn_port } => {
                    if *version != wire::VERSION {
                        let _ = self.tell.send(Heard::Failed { why: format!("the viewer speaks version {version}, Studio {}", wire::VERSION) });
                        break;
                    }
                    ready = true;
                    self.feed.connect(outbox.clone());
                    let _ = self.tell.send(Heard::Ready { sacn_port: *sacn_port });
                }
                ToStudio::Failed { why } => {
                    let _ = self.tell.send(Heard::Failed { why: why.clone() });
                }
                ToStudio::Buffers { .. } | ToStudio::Frame { .. } if ready => {
                    if let Err(why) = self.feed.heard(&message) {
                        let _ = self.tell.send(Heard::Failed { why });
                        break;
                    }
                }
                ToStudio::Buffers { .. } | ToStudio::Frame { .. } => {}
            }
        }
        if !self.stop.load(Ordering::Relaxed) {
            let _ = self.tell.send(Heard::Closed { why: None });
        }
    }

    /// The viewer's connection, waited for until it comes, the link is
    /// stopped, or [`CONNECT`] passes.
    fn accept(&self) -> Result<UnixStream, Option<String>> {
        self.listener.set_nonblocking(true).map_err(|why| Some(why.to_string()))?;
        let until = Instant::now() + CONNECT;
        loop {
            match self.listener.accept() {
                Ok((stream, _)) => {
                    stream.set_nonblocking(false).map_err(|why| Some(why.to_string()))?;
                    return Ok(stream);
                }
                Err(why) if why.kind() == std::io::ErrorKind::WouldBlock => {
                    if self.stop.load(Ordering::Relaxed) {
                        return Err(None);
                    }
                    if Instant::now() >= until {
                        return Err(Some(format!("it didn't connect within {} s", CONNECT.as_secs())));
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(why) => return Err(Some(why.to_string())),
            }
        }
    }
}

/// What's said to the viewer, a line each, until the link goes.
fn write(mut stream: UnixStream, sent: &Receiver<ToViewer>) {
    while let Ok(message) = sent.recv() {
        if stream.write_all(wire::line(&message).as_bytes()).is_err() {
            return;
        }
    }
}
