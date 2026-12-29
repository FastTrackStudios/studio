//! Sessions on this machine over Unix sockets, as a [`carrier::Network`]:
//! sharing starts a [`Relay`] in the private runtime folder with a new
//! pass and joins it (the invite is `unix:<socket>`, with no pass in it);
//! connecting joins the relay at an invite's socket with the pass: this
//! process's own (it hosts that session), else the ticket's.
//!
//! A relay can be readied before anything is shared
//! ([`SocketNetwork::ready_to_share`]): a host takes its session folder's
//! lock naming a socket that already answers, and only then opens the
//! folder and shares; one that loses the lock never opened it.
//!
//! Beside its sessions a process has one more relay, its clock's
//! ([`SocketNetwork::share_clock`]): where its engine plays, for the apps
//! that joined it ([`SocketNetwork::connect_clock`], found from the
//! session's own invite, so it's never another process's).

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use carrier::{CarrierError, Invite, Local, PeerId, Refusal};

use crate::door::{self, DoorError, Pass};
use crate::peer::{SocketCarrier, join_with};
use crate::relay::{Admit, Relay};
use crate::{HostGone, Traffic, guard};

/// Sessions on this machine, over Unix sockets in `folder`.
pub struct SocketNetwork {
    folder: PathBuf,
    traffic: Traffic,
    wrap: Arc<dyn Fn(SocketCarrier) -> carrier::CarrierRef + Send + Sync>,
    /// The passes of the sessions this process hosts, by socket.
    hosted: Mutex<BTreeMap<PathBuf, Pass>>,
    /// Raised when a session this process joined was stopped by its host.
    host_gone: HostGone,
    /// A relay readied and not yet shared: its socket, pass and relay.
    ready: Mutex<Option<(PathBuf, Pass, Relay)>>,
}

/// Whether process `pid` is running (or is someone else's: not ours to
/// judge). Only a process that isn't there at all is gone.
pub(crate) fn alive(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else { return false };
    // SAFETY: signal 0 only asks whether the process exists; nothing is sent.
    let asked = unsafe { libc::kill(pid, 0) };
    asked == 0 || std::io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
}

/// The process a socket of ours is, by its name: `session-<pid>-<n>.sock`
/// and `clock-<pid>.sock`, or their tickets.
fn pid_of(name: &str) -> Option<u32> {
    let name = name.strip_suffix(".ticket").unwrap_or(name).strip_suffix(".sock")?;
    let pid = match name.strip_prefix("clock-") {
        Some(pid) => pid,
        None => {
            let (pid, n) = name.strip_prefix("session-")?.split_once('-')?;
            n.parse::<u64>().ok()?;
            pid
        }
    };
    pid.parse().ok()
}

/// Where the process whose session is at `socket` says where it plays.
fn clock_beside(socket: &Path) -> Option<PathBuf> {
    let pid = pid_of(socket.file_name()?.to_str()?)?;
    Some(socket.with_file_name(format!("clock-{pid}.sock")))
}

/// The sockets and their tickets in `folder` left by processes that are gone
/// (a Studio killed before it could take its own away), removed: only names
/// of ours ([`pid_of`]) whose pid isn't running. Answers how many were
/// removed.
pub fn clear_dead(folder: &std::path::Path) -> usize {
    let Ok(entries) = std::fs::read_dir(folder) else { return 0 };
    let mut removed = 0;
    for path in entries.filter_map(Result::ok).map(|entry| entry.path()) {
        let Some(pid) = path.file_name().and_then(|name| pid_of(name.to_str()?)) else {
            continue;
        };
        if pid != std::process::id() && !alive(pid) && std::fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    removed
}

impl SocketNetwork {
    /// Sockets in the user's runtime folder ([`door::runtime_folder`]).
    ///
    /// # Errors
    /// The folder can't be made, or isn't private.
    pub fn new(wrap: impl Fn(SocketCarrier) -> carrier::CarrierRef + Send + Sync + 'static) -> Result<SocketNetwork, DoorError> {
        let folder = door::runtime_folder()?;
        // How many were left behind isn't the caller's concern.
        let _ = clear_dead(&folder);
        Ok(SocketNetwork::in_folder(folder, Traffic::default(), wrap))
    }

    /// Sockets in `folder` (private already), counting in `traffic` (a test
    /// waits on it).
    pub fn in_folder(
        folder: PathBuf,
        traffic: Traffic,
        wrap: impl Fn(SocketCarrier) -> carrier::CarrierRef + Send + Sync + 'static,
    ) -> SocketNetwork {
        SocketNetwork {
            folder,
            traffic,
            wrap: Arc::new(wrap),
            hosted: Mutex::default(),
            host_gone: HostGone::default(),
            ready: Mutex::default(),
        }
    }

    /// Whether a session this process joined was stopped by its host.
    pub fn host_gone(&self) -> HostGone {
        self.host_gone.clone()
    }

    /// Start the relay the next share will use, and say its socket: it
    /// answers from now on, though nobody is in it until the share. Ready
    /// already, the same one.
    ///
    /// # Errors
    /// No pass could be minted, or the relay couldn't start.
    pub fn ready_to_share(&self) -> Result<PathBuf, CarrierError> {
        let mut ready = guard(&self.ready);
        if let Some((socket, _, _)) = &*ready {
            return Ok(socket.clone());
        }
        let made = self.relay_at(self.new_socket())?;
        let socket = made.0.clone();
        *ready = Some(made);
        Ok(socket)
    }

    /// A relay at `socket`, behind a pass of its own.
    fn relay_at(&self, socket: PathBuf) -> Result<(PathBuf, Pass, Relay), CarrierError> {
        let pass = Pass::mint().map_err(|why| CarrierError::Unreachable { why: why.to_string() })?;
        let relay = Relay::start_with(&socket, pass.clone(), Admit::default(), self.traffic.clone()).map_err(carrier_error)?;
        Ok((socket, pass, relay))
    }

    /// `me` in the relay at `socket`, which others join by its invite.
    fn shared_at(&self, socket: PathBuf, pass: Pass, relay: Relay, me: PeerId) -> Result<carrier::Shared, CarrierError> {
        guard(&self.hosted).insert(socket.clone(), pass.clone());
        let carrier = join_with(&socket, me, Some(&pass), self.traffic.clone(), HostGone::default()).map_err(carrier_error)?;
        Ok(carrier::Shared {
            invite: Invite::socket(&socket.to_string_lossy()),
            carrier: (self.wrap)(carrier),
            keep: Box::new(relay),
        })
    }

    /// This process's clock, for the apps that join its sessions: a relay of
    /// its own, `me` in it. One a process.
    ///
    /// # Errors
    /// The process has one already, or it couldn't start.
    pub fn share_clock(&self, me: PeerId) -> Result<carrier::Shared, CarrierError> {
        let socket = self.folder.join(format!("clock-{}.sock", std::process::id()));
        let (socket, pass, relay) = self.relay_at(socket)?;
        self.shared_at(socket, pass, relay, me)
    }

    /// Join the clock of the process whose session `invite` is to.
    ///
    /// # Errors
    /// It has none (it's from before there was one, or still starting).
    pub fn connect_clock(&self, invite: &Invite, me: PeerId) -> Result<carrier::CarrierRef, CarrierError> {
        let Local::Socket(socket) = invite.local()? else {
            return Err(CarrierError::NotLoopback);
        };
        let clock = clock_beside(Path::new(&socket)).ok_or_else(|| CarrierError::Unreachable {
            why: format!("{socket} isn't a session of ours"),
        })?;
        self.join_at(&clock, me, HostGone::default())
    }

    fn join_at(&self, socket: &Path, me: PeerId, host_gone: HostGone) -> Result<carrier::CarrierRef, CarrierError> {
        let pass = self.pass_for(socket, me).map_err(carrier_error)?;
        join_with(socket, me, Some(&pass), self.traffic.clone(), host_gone)
            .map(|carrier| (self.wrap)(carrier))
            .map_err(carrier_error)
    }

    /// The readied relay won't be shared: it stops, its socket and ticket go.
    pub fn not_sharing(&self) {
        guard(&self.ready).take();
    }

    /// A socket name no other session on this machine has now.
    /// Counted for the process, as the name's pid is: a process has a network
    /// for each chart it has open, all in one folder.
    fn new_socket(&self) -> PathBuf {
        // layout:allow(static) a count of names handed out, process-wide
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        self.folder.join(format!("session-{}-{n}.sock", std::process::id()))
    }

    /// The pass for the session at `socket`: this process's own, else
    /// picked up from the ticket; with none there, a knock without one
    /// (refused) has the relay lay the ticket again.
    fn pass_for(&self, socket: &Path, me: PeerId) -> Result<Pass, DoorError> {
        if let Some(pass) = guard(&self.hosted).get(socket) {
            return Ok(pass.clone());
        }
        if let Some(pass) = door::pick_up_ticket(socket)? {
            return Ok(pass);
        }
        match join_with(socket, me, None, self.traffic.clone(), HostGone::default()) {
            Err(DoorError::Refused(Refusal::NoToken)) => {}
            Err(other) => return Err(other),
            Ok(_) => return Err(DoorError::Io("the relay let in a knock without a pass".into())),
        }
        door::pick_up_ticket(socket)?.ok_or(DoorError::Refused(Refusal::NoToken))
    }
}

fn carrier_error(why: DoorError) -> CarrierError {
    match why {
        DoorError::Refused(reason) => CarrierError::Refused { reason },
        DoorError::Io(why) => CarrierError::Unreachable { why },
    }
}

impl carrier::Network for SocketNetwork {
    fn share(&self, me: PeerId) -> Result<carrier::Shared, CarrierError> {
        let readied = guard(&self.ready).take();
        let (socket, pass, relay) = match readied {
            Some(ready) => ready,
            None => self.relay_at(self.new_socket())?,
        };
        self.shared_at(socket, pass, relay, me)
    }

    fn connect(&self, invite: &Invite, me: PeerId) -> Result<carrier::CarrierRef, CarrierError> {
        let Local::Socket(socket) = invite.local()? else {
            return Err(CarrierError::NotLoopback);
        };
        self.join_at(Path::new(&socket), me, self.host_gone.clone())
    }
}
