//! The relay a session's host runs: a Unix socket in the private runtime
//! folder, `0600`. Each connection's first frame is its hello: refused
//! (with the reason, then closed) unless its process runs as the session's
//! user and it brings the session's pass. After that it's the loopback
//! relay's job: each message to whom it's for, everyone told who came and
//! went. Dropping the relay closes every connection, so every joined
//! window hears the host has gone, and removes the socket and the ticket.

use std::{
    fs,
    io::BufReader,
    os::unix::{
        fs::PermissionsExt,
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use carrier::{PeerId, Refusal};

use crate::door::{self, DoorError, Pass};
use crate::wire::{ACCEPT, DATA, EVERYONE, HELLO, JOINED, LEFT, MAX_MESSAGE, MAX_PASS, REFUSE, read_frame, refusal_code, write_frame};
use crate::{Traffic, guard as lock};

/// Who's connected, and how to write to each.
type Table = Arc<Mutex<Vec<(PeerId, UnixStream)>>>;

/// Who the door lets in: processes of this user (another, in a test of
/// the refusal).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Admit {
    pub user: u32,
}

impl Default for Admit {
    fn default() -> Admit {
        Admit { user: door::me() }
    }
}

/// A session's relay. Dropping it stops the session: every peer is closed.
pub struct Relay {
    path: PathBuf,
    table: Table,
    stopping: Arc<AtomicBool>,
}

impl Relay {
    /// Listen at `path` (in a private folder), letting in this user's
    /// processes that bring `pass`.
    ///
    /// # Errors
    /// The folder isn't private, or the socket can't be made there.
    pub fn start(path: &Path, pass: Pass) -> Result<Relay, DoorError> {
        Relay::start_with(path, pass, Admit::default(), Traffic::default())
    }

    /// The same, letting in whom `admit` says and counting in `traffic`.
    ///
    /// # Errors
    /// As [`Relay::start`].
    pub fn start_with(path: &Path, pass: Pass, admit: Admit, traffic: Traffic) -> Result<Relay, DoorError> {
        let folder = path
            .parent()
            .ok_or_else(|| DoorError::Io(format!("{} has no folder", path.display())))?;
        door::check_private(folder, true)?;
        let io = |why: std::io::Error| DoorError::Io(format!("{}: {why}", path.display()));
        let listener = UnixListener::bind(path).map_err(io)?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).map_err(io)?;
        door::lay_ticket(path, &pass).map_err(io)?;
        let table: Table = Arc::default();
        let stopping = Arc::new(AtomicBool::new(false));
        let (serving, stopped, at) = (table.clone(), stopping.clone(), path.to_path_buf());
        thread::Builder::new()
            .name("socket relay".into())
            .spawn(move || {
                for stream in listener.incoming() {
                    if stopped.load(Ordering::Acquire) {
                        break;
                    }
                    let Ok(stream) = stream else { continue };
                    let (table, traffic, pass, at) = (serving.clone(), traffic.clone(), pass.clone(), at.clone());
                    let _ = thread::Builder::new()
                        .name("socket peer".into())
                        .spawn(move || serve(stream, &at, &pass, admit, &table, &traffic));
                }
            })
            .map_err(io)?;
        Ok(Relay {
            path: path.to_path_buf(),
            table,
            stopping,
        })
    }

    /// The socket.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        // The listener waits in accept: one knock wakes it to stop.
        drop(UnixStream::connect(&self.path));
        for (_, stream) in lock(&self.table).iter() {
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
        let _ = fs::remove_file(&self.path);
        let _ = fs::remove_file(door::ticket_path(&self.path));
    }
}

/// Why `stream`'s hello isn't let in, if it isn't.
fn refused(stream: &UnixStream, offered: &[u8], pass: &Pass, admit: Admit) -> Option<Refusal> {
    match door::peer_user(stream) {
        Ok(user) if user == admit.user => {}
        _ => return Some(Refusal::WrongOwner),
    }
    if offered.is_empty() {
        return Some(Refusal::NoToken);
    }
    (!pass.opens(offered)).then_some(Refusal::WrongToken)
}

/// One peer's connection, for as long as it lasts.
fn serve(stream: UnixStream, at: &Path, pass: &Pass, admit: Admit, table: &Table, traffic: &Traffic) {
    let Ok(mut reader) = stream.try_clone().map(BufReader::new) else {
        return;
    };
    let Ok(hello) = read_frame(&mut reader, MAX_PASS) else { return };
    if hello.kind != HELLO {
        return;
    }
    // A knock without a pass: lay the ticket again before answering, so
    // the joiner refused for having none finds it. Otherwise the pass is on
    // disk only from the relay's start until the first joiner picks it up.
    if hello.payload.is_empty() {
        let _ = door::lay_ticket(at, pass);
    }
    let mut newcomer = stream;
    if let Some(reason) = refused(&newcomer, &hello.payload, pass, admit) {
        traffic.wrote();
        let _ = write_frame(&mut newcomer, REFUSE, refusal_code(reason), 0, &[]);
        traffic.read();
        return;
    }
    let me = PeerId(hello.a);
    {
        let mut table = lock(table);
        traffic.wrote();
        if write_frame(&mut newcomer, ACCEPT, 0, 0, &[]).is_err() {
            traffic.read();
            return;
        }
        for (peer, other) in table.iter_mut() {
            // Each hears of the other; a write that fails is a peer leaving.
            traffic.wrote();
            let _ = write_frame(other, JOINED, me.0, 0, &[]);
            traffic.wrote();
            let _ = write_frame(&mut newcomer, JOINED, peer.0, 0, &[]);
        }
        table.push((me, newcomer));
    }
    traffic.read();
    while let Ok(frame) = read_frame(&mut reader, MAX_MESSAGE) {
        if frame.kind == DATA {
            let mut table = lock(table);
            for (peer, other) in table.iter_mut() {
                let wanted = if frame.b == EVERYONE { *peer != me } else { peer.0 == frame.b };
                if wanted {
                    traffic.wrote();
                    let _ = write_frame(other, DATA, me.0, frame.b, &frame.payload);
                }
            }
        }
        traffic.read();
    }
    // Gone: everyone left hears it.
    let mut table = lock(table);
    table.retain(|(peer, _)| *peer != me);
    for (_, other) in table.iter_mut() {
        traffic.wrote();
        let _ = write_frame(other, LEFT, me.0, 0, &[]);
    }
    traffic.read();
}
