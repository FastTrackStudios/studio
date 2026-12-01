//! The session's door: the user's private runtime folder the socket lives
//! in, the session's pass, and how the pass is handed to a window that
//! wasn't started by the host.
//!
//! **The folder** is `$XDG_RUNTIME_DIR/fts-studio`, else
//! `<temp>/fts-studio-<uid>`: made `0700`, and refused when it belongs to
//! another user or others can read it ([`Refusal::WrongOwner`],
//! [`Refusal::NotPrivate`]).
//!
//! **The pass** is 32 bytes of the system's randomness, as hex, minted once
//! per session in the host's memory. It is never on a command line, in an
//! environment variable or in a log: its `Debug` hides it.
//!
//! **The ticket** is how a window started by hand gets it: a file beside
//! the socket (`<socket>.ticket`, `0600`) that a joining window claims by
//! renaming it to a name of its own, reads, and removes, so the pass lies
//! on disk only until someone picks it up. The relay writes it again each
//! time a peer knocks and finds it gone; a joiner that found no ticket
//! knocks without a pass (refused, [`Refusal::NoToken`]), and by the time
//! that answer comes the ticket is there again: no waiting by the clock.

use std::{
    fs, io,
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};

use carrier::Refusal;

/// The user this process runs as.
pub fn me() -> u32 {
    // SAFETY: getuid has no preconditions and can't fail.
    unsafe { libc::getuid() }
}

/// The user at the other end of a connected Unix socket.
pub(crate) fn peer_user(stream: &std::os::unix::net::UnixStream) -> io::Result<u32> {
    use std::os::fd::AsRawFd;
    let fd = stream.as_raw_fd();
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        let mut credentials = libc::ucred { pid: 0, uid: 0, gid: 0 };
        let mut length = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        // SAFETY: `fd` is a connected socket this stream owns; the buffer is
        // a `ucred` and `length` its size, as SO_PEERCRED asks.
        let done = unsafe {
            libc::getsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                (&raw mut credentials).cast(),
                &raw mut length,
            )
        };
        if done != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(credentials.uid)
    }
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    {
        let (mut uid, mut gid) = (0, 0);
        // SAFETY: `fd` is a connected Unix socket this stream owns; both
        // out-pointers are to live locals.
        let done = unsafe { libc::getpeereid(fd, &raw mut uid, &raw mut gid) };
        if done != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(uid)
    }
}

/// The user's runtime folder for sessions, made private if it isn't there.
///
/// # Errors
/// It can't be made, or it's another user's or readable by others.
pub fn runtime_folder() -> Result<PathBuf, DoorError> {
    let folder = runtime_path();
    private_folder(&folder)?;
    Ok(folder)
}

/// Where the user's runtime folder for sessions is (made or not).
pub fn runtime_path() -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR").filter(|dir| !dir.is_empty()) {
        Some(dir) => PathBuf::from(dir).join("fts-studio"),
        None => std::env::temp_dir().join(format!("fts-studio-{}", me())),
    }
}

/// `folder`, made `0700` if it isn't there, and checked: this user's, and
/// nobody else's to read or write.
///
/// # Errors
/// It can't be made, or it fails the check.
pub fn private_folder(folder: &Path) -> Result<(), DoorError> {
    match fs::DirBuilder::new().mode(0o700).create(folder) {
        Ok(()) => {}
        Err(why) if why.kind() == io::ErrorKind::AlreadyExists => {}
        Err(why) => return Err(DoorError::Io(why.to_string())),
    }
    check_private(folder, true)
}

/// `path` is this user's and others can neither read nor write it (a
/// folder: nor enter it).
pub(crate) fn check_private(path: &Path, folder: bool) -> Result<(), DoorError> {
    let metadata = fs::symlink_metadata(path).map_err(|why| DoorError::Io(why.to_string()))?;
    if metadata.uid() != me() {
        return Err(DoorError::Refused(Refusal::WrongOwner));
    }
    if folder && !metadata.is_dir() {
        return Err(DoorError::Io(format!("{} isn't a folder", path.display())));
    }
    if metadata.permissions().mode() & 0o077 != 0 {
        return Err(DoorError::Refused(Refusal::NotPrivate));
    }
    Ok(())
}

/// Why the door couldn't be set up or gone through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DoorError {
    Io(String),
    Refused(Refusal),
}

impl core::fmt::Display for DoorError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            DoorError::Io(why) => write!(f, "{why}"),
            DoorError::Refused(reason) => write!(f, "refused: {reason}"),
        }
    }
}

impl std::error::Error for DoorError {}

/// A session's pass. Shown nowhere: its `Debug` says only that it's there.
#[derive(Clone, PartialEq, Eq)]
pub struct Pass(String);

impl Pass {
    /// A new pass, from the system's randomness.
    ///
    /// # Errors
    /// The system has no randomness to give.
    pub fn mint() -> io::Result<Pass> {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).map_err(|why| io::Error::other(why.to_string()))?;
        Ok(Pass(bytes.iter().map(|byte| format!("{byte:02x}")).collect()))
    }

    pub(crate) fn from_bytes(bytes: &[u8]) -> Option<Pass> {
        std::str::from_utf8(bytes)
            .ok()
            .filter(|text| !text.is_empty())
            .map(|text| Pass(text.to_owned()))
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        self.0.as_bytes()
    }

    /// Whether `offered` is this pass, compared in time that doesn't depend
    /// on where they differ.
    pub(crate) fn opens(&self, offered: &[u8]) -> bool {
        let mine = self.0.as_bytes();
        if mine.len() != offered.len() {
            return false;
        }
        mine.iter().zip(offered).fold(0u8, |differ, (a, b)| differ | (a ^ b)) == 0
    }
}

impl core::fmt::Debug for Pass {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Pass(…)")
    }
}

/// Where the ticket beside `socket` is.
pub fn ticket_path(socket: &Path) -> PathBuf {
    let mut name = socket.as_os_str().to_owned();
    name.push(".ticket");
    PathBuf::from(name)
}

/// Lay the ticket for `socket`, unless one is there: written to a file of
/// its own (`0600`) and moved into place whole.
pub(crate) fn lay_ticket(socket: &Path, pass: &Pass) -> io::Result<()> {
    let ticket = ticket_path(socket);
    if ticket.exists() {
        return Ok(());
    }
    let mut laying = ticket.as_os_str().to_owned();
    laying.push(".laying");
    let laying = PathBuf::from(laying);
    {
        use io::Write as _;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&laying)?;
        file.write_all(pass.bytes())?;
    }
    fs::rename(&laying, &ticket)
}

/// Pick up the ticket for `socket`: claimed (renamed to a name only this
/// call knows), checked (this user's, `0600`), read and removed. `None`
/// when there's none to pick up now.
///
/// # Errors
/// The ticket is another user's or readable by others, or can't be read.
pub(crate) fn pick_up_ticket(socket: &Path) -> Result<Option<Pass>, DoorError> {
    let ticket = ticket_path(socket);
    let mut claimed = ticket.as_os_str().to_owned();
    claimed.push(format!(".{}.{}", std::process::id(), unique()));
    let claimed = PathBuf::from(claimed);
    match fs::rename(&ticket, &claimed) {
        Ok(()) => {}
        Err(why) if why.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(why) => return Err(DoorError::Io(why.to_string())),
    }
    let checked = check_private(&claimed, false);
    let read = fs::read(&claimed);
    let _ = fs::remove_file(&claimed);
    checked?;
    let bytes = read.map_err(|why| DoorError::Io(why.to_string()))?;
    Ok(Pass::from_bytes(&bytes))
}

/// A number no other call in this process has had.
fn unique() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}
