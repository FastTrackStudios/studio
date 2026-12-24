//! A chart's shared document on this computer: its copy
//! (`project-document`), its session host (`session-host`) on the user's
//! own carrier between processes (`socket-carrier`, a Unix socket behind a
//! pass), and the pump between them. Whoever opens a chart first hosts
//! it; whoever opens it next joins them, as Session and Studio do for a
//! song's folder: a song Session has open is joined, a chart alone opened
//! twice is one document in both windows.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use architect::Traced;
use carrier::{CarrierRef, ConnectionAction, Invite};
use keyflow_pages::live::Live;
use project::ProjectAction;
use project_document::ProjectDocument;
use session::SessionHost as _;
use socket_carrier::lock::Claim;

/// How often the pump takes in what arrived and sends what changed.
const PUMP: Duration = Duration::from_millis(15);

/// How often a host says who it is and what it has.
const HEARTBEAT_MS: f64 = 2000.0;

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
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    socket_carrier::door::runtime_path()
        .join("keyflow")
        .join(format!("{:016x}", hash(path.as_os_str().as_encoded_bytes())))
}

/// The chart at `path` live: joined when someone hosts `folder` already,
/// else hosted here, its copy made from `seed` (the song read from its
/// file, or the chart's text, as actions).
///
/// # Errors
/// The folder can't be claimed, or the carrier can't be had.
pub fn live(path: &Path, folder: &Path, seed: impl FnOnce() -> Vec<ProjectAction>, person: &Person) -> Result<Live, String> {
    let me = person.author();
    let network = Arc::new(socket_carrier::SocketNetwork::new(traced).map_err(|why| format!("the chart's door: {why}"))?);
    let document = Arc::new(Traced(ProjectDocument::new(me.peer())));
    let changes = Arc::new(AtomicU64::new(0));
    let counted = changes.clone();
    document.0.on_change(move |_| {
        counted.fetch_add(1, Ordering::AcqRel);
    });
    let window = session_host::Me {
        author: me,
        name: person.name.clone(),
        role: session::Role::Member,
        device: session::DeviceKind::Desktop,
    };
    let host = session_host::Host::new(document.clone(), me.peer(), Some(window), now_ms()).with_network(network.clone());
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
                // What the file says, made on a copy of its own and taken in:
                // the chart as it opened is no one's step to undo.
                let opened = ProjectDocument::new(me.peer() ^ 0x5EED);
                let change = opened
                    .execute_all(&seed())
                    .map_err(|why| format!("{} doesn't read as a song: {why}", path.display()))?;
                document.0.import_all(&[change]);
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
    let saves = joined.is_none();
    let stop = Arc::new(AtomicBool::new(false));
    pump(host.clone(), document.clone(), stop.clone());
    tracing::info!(keyflow.chart = %path.display(), keyflow.joined = ?joined, "keyflow: the chart's document");
    Ok(Live {
        project: document,
        host: Arc::new(host),
        me,
        changes,
        clock: Arc::new(now_ms),
        saves,
        joined,
        open_already: false,
        keep: Arc::new(Kept { stop, _lock: lock }),
    })
}

/// The documents this program has open, by host folder and chart: how to
/// have each again, while something still holds it.
type Open = BTreeMap<(PathBuf, PathBuf), Box<dyn Fn() -> Option<Live> + Send>>;

/// The chart at `path` live, as [`live`]: the document this program has it
/// open in already, when it does. A window made again (its code replaced
/// while it runs) opens its chart before the old one lets go of it, and
/// would otherwise join itself as a guest, which saves nothing.
///
/// # Errors
/// As [`live`].
pub fn live_here(path: &Path, folder: &Path, seed: impl FnOnce() -> Vec<ProjectAction>, person: &Person) -> Result<Live, String> {
    // layout:allow(static) what the process hosts, as the folder's lock is the process's
    static OPEN: Mutex<Open> = Mutex::new(BTreeMap::new());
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

/// How to have `live` again: none once its last holder has let go. Holds
/// nothing of it that would keep it open.
fn again(live: &Live) -> Box<dyn Fn() -> Option<Live> + Send> {
    let (project, host) = (Arc::downgrade(&live.project), Arc::downgrade(&live.host));
    let (changes, keep) = (Arc::downgrade(&live.changes), Arc::downgrade(&live.keep));
    let (me, clock, saves, joined) = (live.me, live.clock.clone(), live.saves, live.joined.clone());
    Box::new(move || {
        Some(Live {
            keep: keep.upgrade()?,
            project: project.upgrade()?,
            host: host.upgrade()?,
            changes: changes.upgrade()?,
            me,
            clock: clock.clone(),
            saves,
            joined: joined.clone(),
            open_already: true,
        })
    })
}

/// What a chart's document keeps while it's open: dropped, the pump stops
/// and the folder is let go.
struct Kept {
    stop: Arc<AtomicBool>,
    _lock: Option<socket_carrier::lock::HostLock>,
}

impl Drop for Kept {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

/// Between the copy and the carrier, on a thread of its own: what arrived
/// taken in, what changed here sent, a heartbeat every two seconds.
fn pump(host: session_host::Host, document: Arc<Traced<ProjectDocument>>, stop: Arc<AtomicBool>) {
    let spawned = std::thread::Builder::new().name("keyflow-live".into()).spawn(move || {
        let mut sent = document.0.version();
        let mut beat = 0.0;
        while !stop.load(Ordering::Acquire) {
            let now = now_ms();
            let _ = host.receive(now);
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
