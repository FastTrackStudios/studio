//! Who hosts a session folder: `.session-host` in it names the host's
//! process and the socket its relay listens on. A Studio started on a
//! folder that's hosted joins the host instead of opening it twice.
//!
//! - **Taking it** is all or nothing: the lock is written whole to a file
//!   of its own and hard-linked into place, which fails if a lock is there,
//!   so two Studios started together can't both host.
//! - **A lock is live** while its socket answers (old Studio's liveness
//!   check: a connect, never a pid, so a reused pid can't fool it). Its
//!   relay is listening before the lock is taken, so a live host's lock
//!   always answers.
//! - On a shared volume another machine cannot reach our local socket.
//!   A file lock held for the relay’s lifetime prevents it from taking over.
//! - **A stale lock** (its process died: the socket is gone or refuses) is
//!   moved aside under a name of the taker's, so only one taker wins, and
//!   removed; then the lock is taken as above.
//! - **A lock says which folder it's for** ([`Place`]): a folder duplicated
//!   while it's open has a copy of the lock, and that one is stale however
//!   well the original's host answers. Joining it, the copy's edits would go
//!   in the original.
//! - **Dropping the lock** removes it, if it's still this host's.

use std::{
    fs, io,
    os::unix::{fs::MetadataExt as _, net::UnixStream},
    path::{Path, PathBuf},
};

/// The lock's file in a session folder.
pub const LOCK: &str = ".session-host";

/// Which folder a lock was taken in: as the disk numbers it, which a rename
/// keeps and a copy doesn't have, and where it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    device: u64,
    inode: u64,
    path: PathBuf,
}

impl Place {
    fn of(folder: &Path) -> io::Result<Place> {
        let path = fs::canonicalize(folder)?;
        let found = fs::metadata(&path)?;
        Ok(Place {
            device: found.dev(),
            inode: found.ino(),
            path,
        })
    }

    /// What a lock says after `folder`: the path last, as it may have spaces.
    fn parse(text: &str) -> Option<Place> {
        let mut parts = text.splitn(3, ' ');
        Some(Place {
            device: parts.next()?.parse().ok()?,
            inode: parts.next()?.parse().ok()?,
            path: PathBuf::from(parts.next()?),
        })
    }

    /// Whether they're one folder. Either is enough: a rename changes the
    /// path, and a network or FUSE mount (Drive's) may number a folder
    /// afresh while it's open, which must never let a second host in.
    fn is(&self, other: &Place) -> bool {
        (self.device, self.inode) == (other.device, other.inode) || self.path == other.path
    }
}

/// Whoever hosts a session folder: their process and their socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Holder {
    pub pid: u32,
    pub socket: PathBuf,
    /// The folder they took the lock in. None in a lock an older Studio
    /// wrote, or of a folder that couldn't be looked at.
    pub folder: Option<Place>,
}

impl Holder {
    /// The folder first: a line break in its name can't then stand for the
    /// process or the socket, whose own lines come after it.
    fn text(&self) -> String {
        let folder = self.folder.as_ref().map_or_else(String::new, |place| {
            format!("folder {} {} {}\n", place.device, place.inode, place.path.display())
        });
        format!("{folder}pid {}\nsocket {}\n", self.pid, self.socket.display())
    }

    fn parse(text: &str) -> Option<Holder> {
        let mut pid = None;
        let mut socket = None;
        let mut folder = None;
        for line in text.lines() {
            match line.split_once(' ') {
                Some(("pid", value)) => pid = value.trim().parse().ok(),
                Some(("socket", value)) => socket = Some(PathBuf::from(value)),
                Some(("folder", value)) => folder = Place::parse(value),
                _ => {}
            }
        }
        Some(Holder {
            pid: pid?,
            socket: socket?,
            folder,
        })
    }

    /// Whether this lock, found in the folder at `here`, was taken there and
    /// not copied in with it. One that doesn't say is taken at its word.
    fn is_for(&self, here: Option<&Place>) -> bool {
        match (&self.folder, here) {
            (Some(there), Some(here)) => there.is(here),
            _ => true,
        }
    }

    /// Whether its relay answers.
    pub fn answers(&self) -> bool {
        UnixStream::connect(&self.socket).is_ok()
    }
}

/// What starting on a session folder comes to.
#[derive(Debug)]
pub enum Claim {
    /// This process hosts it now: the lock, held until dropped.
    Host(HostLock),
    /// Someone hosts it: join them.
    Join(Holder),
}

/// This host's lock on a session folder. Dropping it lets the folder go.
#[derive(Debug)]
pub struct HostLock {
    path: PathBuf,
    holder: Holder,
    _lease: fs::File,
    /// Taken over from a host whose process had died.
    pub took_over: Option<Holder>,
}

impl HostLock {
    pub fn holder(&self) -> &Holder {
        &self.holder
    }
}

impl Drop for HostLock {
    fn drop(&mut self) {
        let mine = fs::read_to_string(&self.path)
            .ok()
            .and_then(|text| Holder::parse(&text))
            .is_some_and(|there| (there.pid, &there.socket) == (self.holder.pid, &self.holder.socket));
        if mine {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Who hosts `folder`, if a live host does.
pub fn hosted(folder: &Path) -> Option<Holder> {
    let holder = read(&folder.join(LOCK))?;
    (holder.is_for(Place::of(folder).ok().as_ref()) && holder.answers()).then_some(holder)
}

fn read(path: &Path) -> Option<Holder> {
    Holder::parse(&fs::read_to_string(path).ok()?)
}

/// Host `folder` with the relay at `socket` (listening already), unless a
/// live host has it: then join them. A stale lock is taken over.
///
/// # Errors
/// The folder can't be written.
pub fn claim(folder: &Path, socket: &Path) -> io::Result<Claim> {
    let path = folder.join(LOCK);
    let holder = Holder {
        pid: std::process::id(),
        socket: socket.to_path_buf(),
        folder: Place::of(folder).ok(),
    };
    let mut took_over = None;
    // Each round either takes the lock, finds a live host, or clears a
    // stale lock (one at most per round): a few rounds settle any race.
    for _ in 0..8 {
        match take(&path, &holder) {
            Ok(lease) => {
                return Ok(Claim::Host(HostLock {
                    path,
                    holder,
                    took_over,
                    _lease: lease,
                }));
            }
            Err(why) if why.kind() == io::ErrorKind::AlreadyExists => {}
            Err(why) => return Err(why),
        }
        match read(&path) {
            Some(there) if there.is_for(holder.folder.as_ref()) && there.answers() => return Ok(Claim::Join(there)),
            there => {
                // A dead socket only proves that we cannot join locally.
                // A crash releases the file lock, even on a shared mount.
                let lease = match fs::OpenOptions::new().read(true).write(true).open(&path) {
                    Ok(file) => file,
                    Err(why) if why.kind() == io::ErrorKind::NotFound => continue,
                    Err(why) => return Err(why),
                };
                match lease.try_lock() {
                    Ok(()) => {}
                    Err(fs::TryLockError::WouldBlock) => {
                        if let Some(live) = hosted(folder) {
                            return Ok(Claim::Join(live));
                        }
                        return Err(io::Error::new(
                            io::ErrorKind::WouldBlock,
                            "another Session is using this song on a different machine",
                        ));
                    }
                    Err(fs::TryLockError::Error(why)) => return Err(why),
                }
                if !fs::metadata(&path).is_ok_and(|now| {
                    lease
                        .metadata()
                        .is_ok_and(|held| (now.dev(), now.ino()) == (held.dev(), held.ino()))
                }) {
                    continue;
                }
                // Stale (or torn): moved aside under this taker's name, so
                // only one of several takers removes it.
                let aside = folder.join(format!("{LOCK}.stale.{}", own_name()));
                match fs::rename(&path, &aside) {
                    Ok(()) => {
                        let _ = fs::remove_file(&aside);
                        // One copied in with the folder had no host here.
                        took_over = there.filter(|there| there.is_for(holder.folder.as_ref())).or(took_over);
                    }
                    Err(why) if why.kind() == io::ErrorKind::NotFound => {}
                    Err(why) => return Err(why),
                }
            }
        }
    }
    Err(io::Error::other(format!("{} keeps changing hands", path.display())))
}

/// Put `holder`'s lock at `path` whole, if none is there.
///
/// Staged and hard-linked in, so it appears whole. A folder whose file
/// system has no hard links (a FUSE mount such as Drive's) gets it created
/// only if absent and written at once instead.
fn take(path: &Path, holder: &Holder) -> io::Result<fs::File> {
    // Another machine can have the same pid and counter. Never open
    // its staging file for writing or mistake it for the published lock.
    let (staged, lease) = loop {
        let mut staged = path.as_os_str().to_owned();
        staged.push(format!(".{}", own_name()));
        let staged = PathBuf::from(staged);
        match create_new(&staged, &holder.text()) {
            Ok(file) => break (staged, file),
            Err(why) if why.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(why) => return Err(why),
        }
    };
    let linked = fs::hard_link(&staged, path);
    let _ = fs::remove_file(&staged);
    match linked {
        Err(why) if no_hard_links(&why) => create_new(path, &holder.text()),
        linked => linked.map(|()| lease),
    }
}

/// The file system has no hard links: refused, as unsupported or not permitted.
fn no_hard_links(why: &io::Error) -> bool {
    matches!(why.kind(), io::ErrorKind::Unsupported | io::ErrorKind::PermissionDenied)
}

/// `text` at `path` in one write, if nothing is there (`AlreadyExists` if it is).
fn create_new(path: &Path, text: &str) -> io::Result<fs::File> {
    use std::io::Write;
    let mut file = fs::File::create_new(path)?;
    if let Err(why) = file
        .try_lock()
        .map_err(io::Error::from)
        .and_then(|()| file.write_all(text.as_bytes()))
    {
        let _ = fs::remove_file(path);
        return Err(why);
    }
    Ok(file)
}

/// A name no other call, in this process or another, uses now: the pid
/// and a count (two threads of one process taking a lock at once each
/// stage their own).
fn own_name() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    // layout:allow(static) a count of names handed out, process-wide
    static NEXT: AtomicU64 = AtomicU64::new(0);
    format!("{}.{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_hard_links_the_lock_is_created_once_and_whole() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join(LOCK);
        create_new(&path, "pid 1\nsocket /s\n").expect("created");
        assert_eq!(fs::read_to_string(&path).expect("read"), "pid 1\nsocket /s\n");
        let again = create_new(&path, "pid 2\nsocket /t\n").expect_err("there already");
        assert_eq!(
            again.kind(),
            io::ErrorKind::AlreadyExists,
            "a second taker finds it, as with a link"
        );
        assert_eq!(fs::read_to_string(&path).expect("read"), "pid 1\nsocket /s\n", "the first stays");
    }

    #[test]
    fn a_refused_link_is_no_hard_links_and_a_taken_lock_is_not() {
        assert!(no_hard_links(&io::Error::from_raw_os_error(1)), "EPERM: Drive's FUSE mount");
        assert!(no_hard_links(&io::Error::from(io::ErrorKind::Unsupported)));
        assert!(!no_hard_links(&io::Error::from(io::ErrorKind::AlreadyExists)));
    }
}
