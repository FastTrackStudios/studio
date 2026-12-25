//! A chart's shared document on this computer: its copy
//! (`project-document`), its session host (`session-host`) on the user's
//! own carrier between processes (`socket-carrier`, a Unix socket behind a
//! pass), and the pump between them. Whoever opens a chart first hosts
//! it; whoever opens it next joins them, as Session and Studio do for a
//! song's folder: a song Session has open is joined, a chart alone opened
//! twice is one document in both windows.
//!
//! [`document`] is where the app asks for one, and [`Between`] says whom a
//! chart can be shared with: other programs here, or no one (an iPhone,
//! where the document is this app's own). A new chart's document is its own
//! until something is entered; [`Live::keep_at`] then takes it, history and
//! all, to the place the chart is kept at. Another way of sharing (between
//! devices) is another [`Between`].

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use architect::Traced;
use carrier::{CarrierRef, ConnectionAction, Invite};
use keyflow_pages::live::{Keeper, Live, Start};
use project::ProjectAction;
use project_document::ProjectDocument;
use session::SessionHost as _;
use socket_carrier::lock::Claim;

/// How often the pump takes in what arrived and sends what changed.
const PUMP: Duration = Duration::from_millis(15);

/// How often a host says who it is and what it has.
const HEARTBEAT_MS: f64 = 2000.0;

/// How often a chart whose host has closed looks at who has it now.
const LOOK_MS: f64 = 500.0;

/// Who is editing: their name, and this device.
#[derive(Debug, Clone)]
pub struct Person {
    pub name: String,
}

impl Person {
    /// This computer's user, or `KEYFLOW_NAME`.
    #[must_use]
    pub fn here() -> Person {
        let name = std::env::var("KEYFLOW_NAME")
            .or_else(|_| std::env::var("USER"))
            .unwrap_or_else(|_| "Someone".to_owned());
        Person { name }
    }

    /// Their author: the person by their name (one colour on every
    /// device), this process its own device.
    fn author(&self) -> session::Author {
        session::Author {
            person: session::PersonId(hash(self.name.as_bytes()) & 0xFFFF_FFFF),
            device: session::DeviceId(u64::from(std::process::id()) ^ (now_ms() as u64).rotate_left(20)),
        }
    }
}

/// The folder whose lock says who hosts a chart: a song's own folder; a
/// chart alone, a folder of its own in the user's runtime folder (by its
/// path), so nothing is written beside it.
#[must_use]
pub fn host_folder(path: &Path, song: bool) -> PathBuf {
    if song && let Some(folder) = path.parent() {
        return folder.to_path_buf();
    }
    // A new chart has no file yet: its folder has, so its place is the same once it's written.
    let in_folder = || Some(path.parent()?.canonicalize().ok()?.join(path.file_name()?));
    let path = path.canonicalize().ok().or_else(in_folder).unwrap_or_else(|| path.to_path_buf());
    socket_carrier::door::runtime_path()
        .join("keyflow")
        .join(format!("{:016x}", hash(path.as_os_str().as_encoded_bytes())))
}

/// Whom a chart's document can be shared with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Between {
    /// This computer's programs, over its sockets: Session, another Keyflow.
    Programs,
    /// No one: an iPhone's app has no other program to share with.
    NoOne,
}

impl Between {
    /// As it is on this device.
    #[must_use]
    pub fn here() -> Between {
        if cfg!(target_os = "ios") {
            Between::NoOne
        } else {
            Between::Programs
        }
    }
}

/// What a chart's file says, as the actions that make it; or why it doesn't read.
pub type Seed<'a> = dyn Fn() -> Result<Vec<ProjectAction>, String> + 'a;

/// The document of the chart kept at `path` (a `song`'s, or a chart alone),
/// or of a new chart that will be. One that can't be shared as `between`
/// says is had all the same, alone, and says so ([`Live::unshared`]).
///
/// # Errors
/// What's in its file doesn't read as a document.
pub fn document(path: &Path, song: bool, start: Start, seed: &Seed<'_>, person: &Person, between: Between) -> Result<Live, String> {
    let shared = match (between, start) {
        (Between::NoOne, _) => return alone(seed, person),
        (Between::Programs, Start::New) => unplaced(seed, person),
        (Between::Programs, Start::Kept) => live_here(path, &host_folder(path, song), seed, person),
    };
    shared.or_else(|why| {
        let live = alone(seed, person)?;
        tracing::warn!(keyflow.chart = %path.display(), %why, "keyflow: the chart's document isn't shared");
        Ok(Live {
            unshared: Some(why),
            ..live
        })
    })
}

/// A document of this program's own.
///
/// # Errors
/// `seed` doesn't read as one.
pub fn alone(seed: &Seed<'_>, person: &Person) -> Result<Live, String> {
    let copy = Copied::of(person);
    copy.begin(seed)?;
    let host = Arc::new(copy.host());
    Ok(Live::alone(copy.document, host, copy.me, copy.changes, Arc::new(now_ms)))
}

/// Our copy of a chart's document.
struct Copied {
    me: session::Author,
    name: String,
    document: Arc<Traced<ProjectDocument>>,
    changes: Arc<AtomicU64>,
}

impl Copied {
    /// `person`'s, with nothing in it yet.
    fn of(person: &Person) -> Copied {
        let me = person.author();
        let document = Arc::new(Traced(ProjectDocument::new(me.peer())));
        let changes = Arc::new(AtomicU64::new(0));
        let counted = changes.clone();
        document.0.on_change(move |_| {
            counted.fetch_add(1, Ordering::AcqRel);
        });
        Copied {
            me,
            name: person.name.clone(),
            document,
            changes,
        }
    }

    /// What the file says, made on a copy of its own and taken in: the chart
    /// as it opened is no one's step to undo.
    fn begin(&self, seed: &Seed<'_>) -> Result<(), String> {
        let opened = ProjectDocument::new(self.me.peer() ^ 0x5EED);
        let change = opened
            .execute_all(&seed()?)
            .map_err(|why| format!("it doesn't read as a song: {why}"))?;
        self.document.0.import_all(&[change]);
        Ok(())
    }

    /// Its part in a session: us, on it.
    fn host(&self) -> session_host::Host {
        let window = session_host::Me {
            author: self.me,
            name: self.name.clone(),
            role: session::Role::Member,
            device: session::DeviceKind::Desktop,
        };
        session_host::Host::new(self.document.clone(), self.me.peer(), Some(window), now_ms())
    }
}

/// A new chart's document: ours, joined by no one until it's kept somewhere.
fn unplaced(seed: &Seed<'_>, person: &Person) -> Result<Live, String> {
    let network = Arc::new(socket_carrier::SocketNetwork::new(traced).map_err(|why| format!("the chart's door: {why}"))?);
    let copy = Copied::of(person);
    copy.begin(seed)?;
    let host = copy.host().with_network(network.clone());
    Ok(going(copy, host, network, Keeper::default(), None, PathBuf::new()))
}

/// The chart at `path` live: joined when someone hosts `folder` already,
/// else hosted here, its copy made from `seed` (the song read from its
/// file, or the chart's text, as actions).
///
/// # Errors
/// The folder can't be claimed, or the carrier can't be had.
pub fn live(path: &Path, folder: &Path, seed: &Seed<'_>, person: &Person) -> Result<Live, String> {
    let network = Arc::new(socket_carrier::SocketNetwork::new(traced).map_err(|why| format!("the chart's door: {why}"))?);
    let copy = Copied::of(person);
    let host = copy.host().with_network(network.clone());
    let join = |holder: socket_carrier::lock::Holder| -> Result<(String, Option<socket_carrier::lock::HostLock>), String> {
        host.connect(ConnectionAction::Connect {
            invite: Invite::socket(&holder.socket.to_string_lossy()),
        })
        .map_err(|why| format!("joining {}: {why}", program(holder.pid)))?;
        Ok((program(holder.pid), None))
    };
    let (joined, lock) = if let Some(holder) = socket_carrier::lock::hosted(folder) {
        let (with, lock) = join(holder)?;
        (Some(with), lock)
    } else {
        std::fs::create_dir_all(folder).map_err(|why| format!("{}: {why}", folder.display()))?;
        let socket = network.ready_to_share().map_err(|why| format!("the chart's relay: {why}"))?;
        match socket_carrier::lock::claim(folder, &socket).map_err(|why| format!("{}: {why}", folder.display()))? {
            Claim::Host(lock) => {
                copy.begin(seed)?;
                let id = hash(folder.as_os_str().as_encoded_bytes());
                host.set_document(Some(id));
                host.connect(ConnectionAction::Share)
                    .map_err(|why| format!("sharing the chart: {why}"))?;
                (None, Some(lock))
            }
            Claim::Join(holder) => {
                network.not_sharing();
                let (with, lock) = join(holder)?;
                (Some(with), lock)
            }
        }
    };
    tracing::info!(keyflow.chart = %path.display(), keyflow.joined = ?joined, "keyflow: the chart's document");
    let keeper = joined.map_or_else(Keeper::default, Keeper::joined);
    Ok(going(copy, host, network, keeper, lock, folder.to_path_buf()))
}

/// `copy` kept going: its pump, its door, and its way to another place.
fn going(
    copy: Copied,
    host: session_host::Host,
    network: Arc<socket_carrier::SocketNetwork>,
    keeper: Keeper,
    lock: Option<socket_carrier::lock::HostLock>,
    folder: PathBuf,
) -> Live {
    let Copied { me, document, changes, .. } = copy;
    let stop = Arc::new(AtomicBool::new(false));
    let lock = Arc::new(Mutex::new(lock));
    let folder = Arc::new(Mutex::new(folder));
    let place = {
        let (host, network, lock, folder) = (host.clone(), network.clone(), lock.clone(), folder.clone());
        move |live: &Live, to: &str| {
            // Joined to someone: where it is is theirs to say.
            if !live.keeper.is_here() {
                return true;
            }
            let path = Path::new(to);
            let song = path.extension().is_some_and(|ext| ext == "session");
            match take(&host, &network, &lock, &folder, &host_folder(path, song)) {
                Ok(true) => {
                    remember(live, &host_folder(path, song), path);
                    true
                }
                Ok(false) => false,
                Err(why) => {
                    tracing::warn!(keyflow.path = to, %why, "keyflow: the chart's document isn't shared where it's kept");
                    true
                }
            }
        }
    };
    let door = Door {
        network,
        folder,
        keeper: keeper.clone(),
        changes: changes.clone(),
        lock: lock.clone(),
        looked: 0.0,
    };
    pump(host.clone(), document.clone(), stop.clone(), door);
    Live {
        keeper,
        keep: Arc::new(Kept { stop, lock }),
        place: Arc::new(place),
        ..Live::alone(document, Arc::new(host), me, changes, Arc::new(now_ms))
    }
}

/// `to` hosted by us from now on, and where we hosted let go. False:
/// someone has a document there, and nothing is changed.
fn take(
    host: &session_host::Host,
    network: &socket_carrier::SocketNetwork,
    lock: &Mutex<Option<socket_carrier::lock::HostLock>>,
    folder: &Mutex<PathBuf>,
    to: &Path,
) -> Result<bool, String> {
    let mut lock = lock.lock().unwrap_or_else(PoisonError::into_inner);
    let mut folder = folder.lock().unwrap_or_else(PoisonError::into_inner);
    if lock.is_some() && *folder == to {
        return Ok(true);
    }
    if socket_carrier::lock::hosted(to).is_some() {
        return Ok(false);
    }
    std::fs::create_dir_all(to).map_err(|why| format!("{}: {why}", to.display()))?;
    let sharing = lock.as_ref().map(|lock| lock.holder().socket.clone());
    let socket = match &sharing {
        Some(socket) => socket.clone(),
        None => network.ready_to_share().map_err(|why| why.to_string())?,
    };
    match socket_carrier::lock::claim(to, &socket).map_err(|why| format!("{}: {why}", to.display()))? {
        Claim::Host(taken) => {
            *lock = Some(taken);
            to.clone_into(&mut folder);
            // Shared already: whoever has joined knows the document by the name it had.
            if sharing.is_none() {
                host.set_document(Some(hash(to.as_os_str().as_encoded_bytes())));
                host.connect(ConnectionAction::Share)
                    .map_err(|why| format!("sharing the chart: {why}"))?;
            }
            Ok(true)
        }
        Claim::Join(_) => {
            if sharing.is_none() {
                network.not_sharing();
            }
            Ok(false)
        }
    }
}

/// The documents this program has open, by host folder and chart: how to
/// have each again, while something still holds it.
type Open = BTreeMap<(PathBuf, PathBuf), Box<dyn Fn() -> Option<Live> + Send>>;

// layout:allow(static) what the process hosts, as the folder's lock is the process's
static OPEN: Mutex<Open> = Mutex::new(BTreeMap::new());

/// The chart at `path` live, as [`live`]: the document this program has it
/// open in already, when it does. A window made again (its code replaced
/// while it runs) opens its chart before the old one lets go of it, and
/// would otherwise join itself as a guest, which saves nothing.
///
/// # Errors
/// As [`live`].
pub fn live_here(path: &Path, folder: &Path, seed: &Seed<'_>, person: &Person) -> Result<Live, String> {
    let mut open = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
    let chart = (folder.to_path_buf(), path.to_path_buf());
    if let Some(live) = open.get(&chart).and_then(|again| again()) {
        return Ok(live);
    }
    open.retain(|_, again| again().is_some());
    let made = live(path, folder, seed, person)?;
    open.insert(chart, again(&made));
    Ok(made)
}

/// `live` is what this program has open at `path`, and nowhere else.
fn remember(live: &Live, folder: &Path, path: &Path) {
    let mut open = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
    open.retain(|_, there| there().is_some_and(|there| there != *live));
    open.insert((folder.to_path_buf(), path.to_path_buf()), again(live));
}

/// How to have `live` again: none once its last holder has let go. Holds
/// nothing of it that would keep it open.
fn again(live: &Live) -> Box<dyn Fn() -> Option<Live> + Send> {
    let (project, host) = (Arc::downgrade(&live.project), Arc::downgrade(&live.host));
    let (changes, keep) = (Arc::downgrade(&live.changes), Arc::downgrade(&live.keep));
    let (me, clock, keeper) = (live.me, live.clock.clone(), live.keeper.clone());
    let (place, unshared) = (Arc::downgrade(&live.place), live.unshared.clone());
    Box::new(move || {
        Some(Live {
            keep: keep.upgrade()?,
            project: project.upgrade()?,
            host: host.upgrade()?,
            changes: changes.upgrade()?,
            me,
            clock: clock.clone(),
            keeper: keeper.clone(),
            open_already: true,
            place: place.upgrade()?,
            unshared: unshared.clone(),
            barred: Arc::new(|| None),
        })
    })
}

/// The folder's lock, while it's ours.
type Held = Arc<Mutex<Option<socket_carrier::lock::HostLock>>>;

/// What a chart's document keeps while it's open: dropped, the pump stops
/// and lets the folder go.
struct Kept {
    stop: Arc<AtomicBool>,
    lock: Held,
}

impl Drop for Kept {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        // At once: the next to open it isn't to join us.
        drop(self.lock.lock().unwrap_or_else(PoisonError::into_inner).take());
    }
}

/// Where a chart is hosted, as the pump minds it: whose folder it is, and
/// taking it over when the program we joined closes.
struct Door {
    network: Arc<socket_carrier::SocketNetwork>,
    folder: Arc<Mutex<PathBuf>>,
    keeper: Keeper,
    changes: Arc<AtomicU64>,
    /// Ours while we host.
    lock: Held,
    /// When the folder was last looked at.
    looked: f64,
}

impl Door {
    /// The program we joined has closed: the folder is ours, and the chart's
    /// file with it, unless another who had joined was quicker. Then we join
    /// them. Tried again on the next look while it can't be done.
    fn mind(&mut self, host: &session_host::Host, now: f64) {
        if self.keeper.is_here() || !self.network.host_gone().is_raised() || now - self.looked < LOOK_MS {
            return;
        }
        self.looked = now;
        let folder = self.folder.lock().unwrap_or_else(PoisonError::into_inner).clone();
        if host.status().connection != carrier::Connection::Alone && socket_carrier::lock::hosted(&folder).is_some() {
            return;
        }
        if let Err(why) = self.take_over(host, &folder) {
            tracing::warn!(keyflow.folder = %folder.display(), %why, "keyflow: the chart's host closed, and it can't be taken over yet");
        }
    }

    fn take_over(&mut self, host: &session_host::Host, folder: &Path) -> Result<(), String> {
        // Alone already when the link's end was seen first.
        let _ = host.connect(ConnectionAction::Disconnect);
        let socket = self.network.ready_to_share().map_err(|why| why.to_string())?;
        match socket_carrier::lock::claim(folder, &socket).map_err(|why| why.to_string())? {
            Claim::Host(lock) => {
                *self.lock.lock().unwrap_or_else(PoisonError::into_inner) = Some(lock);
                self.keeper.take_over();
                host.set_document(Some(hash(folder.as_os_str().as_encoded_bytes())));
                // The window looks when the count moves: it saves then.
                self.changes.fetch_add(1, Ordering::AcqRel);
                host.connect(ConnectionAction::Share).map_err(|why| why.to_string())
            }
            Claim::Join(holder) => {
                self.network.not_sharing();
                host.connect(ConnectionAction::Connect {
                    invite: Invite::socket(&holder.socket.to_string_lossy()),
                })
                .map_err(|why| why.to_string())?;
                self.keeper.join(program(holder.pid));
                Ok(())
            }
        }
    }
}

/// Between the copy and the carrier, on a thread of its own: what arrived
/// taken in, what changed here sent, a heartbeat every two seconds.
fn pump(host: session_host::Host, document: Arc<Traced<ProjectDocument>>, stop: Arc<AtomicBool>, mut door: Door) {
    let spawned = std::thread::Builder::new().name("keyflow-live".into()).spawn(move || {
        let mut sent = document.0.version();
        let mut beat = 0.0;
        while !stop.load(Ordering::Acquire) {
            let now = now_ms();
            let _ = host.receive(now);
            door.mind(&host, now);
            let version = document.0.version();
            if version != sent {
                host.announce();
                sent = version;
            }
            if now - beat >= HEARTBEAT_MS {
                host.heartbeat(now);
                beat = now;
            }
            std::thread::sleep(PUMP);
        }
        let _ = host.connect(ConnectionAction::Disconnect);
    });
    if let Err(why) = spawned {
        tracing::warn!(%why, "keyflow: the chart's document can't be shared");
    }
}

fn traced(carrier: socket_carrier::SocketCarrier) -> CarrierRef {
    Arc::new(Traced(carrier))
}

/// The program running as `pid`, as the status line names who we joined.
fn program(pid: u32) -> String {
    let name = std::fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default();
    match name.trim() {
        "" => format!("process {pid}"),
        "studio" | "session" | "session-app" => "Session".to_owned(),
        "keyflow" => "another Keyflow".to_owned(),
        other => other.to_owned(),
    }
}

/// The session's clock: milliseconds since 1970.
fn now_ms() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |since| since.as_secs_f64() * 1000.0)
}

/// FNV-1a: a stable number for a name or a path.
fn hash(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3))
}
