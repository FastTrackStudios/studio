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

/// The session sockets and their tickets in `folder` left by processes that
/// are gone (a Studio killed before it could take its own away), removed:
/// only `session-<pid>-<n>.sock` and `session-<pid>-<n>.sock.ticket` whose
/// pid isn't running. Answers how many were removed.
pub fn clear_dead(folder: &std::path::Path) -> usize {
    let Ok(entries) = std::fs::read_dir(folder) else { return 0 };
    let mut removed = 0;
    for path in entries.filter_map(Result::ok).map(|entry| entry.path()) {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        let Some(rest) = name.strip_prefix("session-") else { continue };
        let pid: String = rest.chars().take_while(char::is_ascii_digit).collect();
        let after = &rest[pid.len()..];
        let Some(after) = after.strip_prefix('-') else { continue };
        let n: String = after.chars().take_while(char::is_ascii_digit).collect();
        if n.is_empty() || !matches!(&after[n.len()..], ".sock" | ".sock.ticket") {
            continue;
        }
        let Ok(pid) = pid.parse::<u32>() else { continue };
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
        let socket = self.new_socket();
        let pass = Pass::mint().map_err(|why| CarrierError::Unreachable { why: why.to_string() })?;
        let relay = Relay::start_with(&socket, pass.clone(), Admit::default(), self.traffic.clone()).map_err(carrier_error)?;
        *ready = Some((socket.clone(), pass, relay));
        Ok(socket)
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
            None => {
                let socket = self.new_socket();
                let pass = Pass::mint().map_err(|why| CarrierError::Unreachable { why: why.to_string() })?;
                let relay = Relay::start_with(&socket, pass.clone(), Admit::default(), self.traffic.clone()).map_err(carrier_error)?;
                (socket, pass, relay)
            }
        };
        guard(&self.hosted).insert(socket.clone(), pass.clone());
        let carrier = join_with(&socket, me, Some(&pass), self.traffic.clone(), HostGone::default()).map_err(carrier_error)?;
        Ok(carrier::Shared {
            invite: Invite::socket(&socket.to_string_lossy()),
            carrier: (self.wrap)(carrier),
            keep: Box::new(relay),
        })
    }

    fn connect(&self, invite: &Invite, me: PeerId) -> Result<carrier::CarrierRef, CarrierError> {
        let Local::Socket(socket) = invite.local()? else {
            return Err(CarrierError::NotLoopback);
        };
        let socket = PathBuf::from(socket);
        let pass = self.pass_for(&socket, me).map_err(carrier_error)?;
        join_with(&socket, me, Some(&pass), self.traffic.clone(), self.host_gone.clone())
            .map(|carrier| (self.wrap)(carrier))
            .map_err(carrier_error)
    }
}
