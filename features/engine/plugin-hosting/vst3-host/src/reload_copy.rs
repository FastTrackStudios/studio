//! The copies a rebuilt bundle is loaded from. A library once loaded stays
//! loaded under its path, so a new build is loaded from a copy at another
//! one. `clap-host` compiles this same file (`#[path]`).
//!
//! - **A folder of the host's own** in the temporary folder, made for its
//!   first reload: named by a random number, made only if nothing has the
//!   name, and open to its user alone. Another user of the computer has
//!   another, and can neither guess nor take this one.
//! - **Removed** when nothing is loaded from it any more ([`Copied`] and
//!   [`Folder`] drop). Where the system won't delete a library in use
//!   (Windows), what is left goes the way of the next point.
//! - **Leftovers** of a process that died are removed when a host makes its
//!   own folder ([`sweep`]). A living process holds a lock on a file in its
//!   folder, which the system lets go of however the process ends. Only a
//!   real folder (never a link) with this file's kind of name, belonging to
//!   the same user, private to them and holding an unheld lock is removed.

use std::{
    fs::{self, File},
    hash::{BuildHasher, RandomState},
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};

/// What a folder of copies is called, before its 16 hexadecimal digits.
const PREFIX: &str = "studio-plugin-reload-";
/// The file in it that its process holds locked.
const LOCK: &str = "lock";
/// How many names are tried before giving up: one is all but always free.
const TRIES: usize = 8;

/// One host's copies: its folder, made at the first.
#[derive(Debug, Default)]
pub(crate) struct Copies {
    folder: Mutex<Option<Arc<Folder>>>,
}

impl Copies {
    /// `bundle` copied to a path no build was loaded from.
    ///
    /// # Errors
    ///
    /// What couldn't be made or copied, by path, and the system's reason.
    pub(crate) fn copy(&self, bundle: &Path) -> Result<Copied, String> {
        self.folder()?.copy(bundle)
    }

    /// The host's folder: made at the first copy, and again if it has gone
    /// since (a cleaner of the temporary folder).
    fn folder(&self) -> Result<Arc<Folder>, String> {
        let mut held = self.folder.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(folder) = held.as_ref().filter(|folder| folder.is_ours()) {
            return Ok(Arc::clone(folder));
        }
        let temporary = std::env::temp_dir();
        let folder = Arc::new(Folder::make(&temporary)?);
        sweep(&temporary, folder.owner);
        *held = Some(Arc::clone(&folder));
        Ok(folder)
    }
}

/// A bundle copied to be loaded, removed when dropped: kept for as long as
/// anything is loaded from it.
#[derive(Debug)]
pub(crate) struct Copied {
    bundle: PathBuf,
    /// The folder holding only it.
    at: PathBuf,
    folder: Arc<Folder>,
}

impl Copied {
    /// The copy, under the bundle's own name.
    pub(crate) fn bundle(&self) -> &Path {
        &self.bundle
    }
}

impl Drop for Copied {
    fn drop(&mut self) {
        if self.folder.is_ours() {
            // Best effort: a library in use can't be deleted everywhere.
            let _ = fs::remove_dir_all(&self.at);
        }
    }
}

/// A private folder of copies, removed when dropped.
#[derive(Debug)]
struct Folder {
    path: PathBuf,
    /// The user it belongs to ([`private_to`]).
    owner: u32,
    /// Held while the folder is in use. `None` where files can't be locked:
    /// such a folder is never taken for a leftover.
    lock: Option<File>,
    copies: AtomicU64,
}

impl Folder {
    fn make(temporary: &Path) -> Result<Folder, String> {
        for _ in 0..TRIES {
            // Seeded by the system's randomness: not to be guessed.
            let name = RandomState::new().hash_one(std::process::id());
            let path = temporary.join(format!("{PREFIX}{name:016x}"));
            match make_private(&path) {
                Ok(()) => {
                    let owner = private_to(&path).ok_or_else(|| format!("the folder {} isn't private", path.display()))?;
                    let lock = hold(&path).ok();
                    return Ok(Folder {
                        path,
                        owner,
                        lock,
                        copies: AtomicU64::new(0),
                    });
                }
                Err(why) if why.kind() == io::ErrorKind::AlreadyExists => {}
                Err(why) => return Err(format!("couldn't make the folder {}: {why}", path.display())),
            }
        }
        Err(format!(
            "couldn't make a folder of its own in {}: every name tried is taken",
            temporary.display()
        ))
    }

    /// Whether what's at its path is still the folder it made.
    fn is_ours(&self) -> bool {
        private_to(&self.path) == Some(self.owner)
    }

    fn copy(self: &Arc<Self>, bundle: &Path) -> Result<Copied, String> {
        let name = bundle.file_name().ok_or_else(|| format!("{} has no name", bundle.display()))?;
        let at = self.path.join(self.copies.fetch_add(1, Ordering::Relaxed).to_string());
        make_private(&at).map_err(|why| format!("couldn't make the folder {}: {why}", at.display()))?;
        // Made before the copying, so a part of a copy is removed too.
        let copied = Copied {
            bundle: at.join(name),
            at,
            folder: Arc::clone(self),
        };
        copy_all(bundle, &copied.bundle)?;
        Ok(copied)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        if self.is_ours() {
            // Let go of first: an open file can't be deleted everywhere.
            drop(self.lock.take());
            clear(&self.path);
        }
    }
}

/// Make the folder `path`, open to this user alone; refused when anything
/// (a link too) is there already.
fn make_private(path: &Path) -> io::Result<()> {
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)
}

/// The user `path` belongs to, if it's a folder (not a link to one) only
/// they can open. Windows' temporary folder is the user's own: any folder
/// there is theirs.
fn private_to(path: &Path) -> Option<u32> {
    let found = fs::symlink_metadata(path).ok()?;
    if !found.is_dir() {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        (found.mode() & 0o077 == 0).then(|| found.uid())
    }
    #[cfg(not(unix))]
    {
        Some(0)
    }
}

/// `folder`'s lock, held. It's given its name once locked, so nobody finds
/// it there unheld while its process lives.
fn hold(folder: &Path) -> io::Result<File> {
    let unnamed = folder.join(format!("{LOCK}.new"));
    let file = File::create_new(&unnamed)?;
    file.lock()?;
    fs::rename(&unnamed, folder.join(LOCK))?;
    Ok(file)
}

/// Remove the folders of copies in `temporary` that `owner`'s dead
/// processes left.
fn sweep(temporary: &Path, owner: u32) {
    let Ok(entries) = fs::read_dir(temporary) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if entry.file_name().to_str().is_some_and(is_a_folders_name) && private_to(&path) == Some(owner) && is_abandoned(&path) {
            clear(&path);
        }
    }
}

fn is_a_folders_name(name: &str) -> bool {
    name.strip_prefix(PREFIX)
        .is_some_and(|digits| digits.len() == 16 && digits.bytes().all(|digit| matches!(digit, b'0'..=b'9' | b'a'..=b'f')))
}

/// Whether `folder` has a lock and nobody holds it.
fn is_abandoned(folder: &Path) -> bool {
    let lock = folder.join(LOCK);
    fs::symlink_metadata(&lock).is_ok_and(|found| found.is_file()) && File::open(&lock).is_ok_and(|file| file.try_lock().is_ok())
}

/// Remove `folder`, its lock last: one that can't be emptied yet keeps it,
/// and is found again by a later [`sweep`]. Links in it are removed, never
/// followed (`remove_dir_all`'s promise).
fn clear(folder: &Path) {
    let Ok(entries) = fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        let is_lock = entry.file_name().to_string_lossy().starts_with(LOCK);
        if !is_lock && fs::remove_dir_all(entry.path()).is_err() {
            return;
        }
    }
    // Best effort: what stays is a later sweep's.
    let _ = fs::remove_dir_all(folder);
}

fn copy_all(from: &Path, to: &Path) -> Result<(), String> {
    if !from.is_dir() {
        return fs::copy(from, to)
            .map(drop)
            .map_err(|why| format!("couldn't copy {} to {}: {why}", from.display(), to.display()));
    }
    let unread = |why: io::Error| format!("couldn't read the folder {}: {why}", from.display());
    fs::create_dir(to).map_err(|why| format!("couldn't make the folder {}: {why}", to.display()))?;
    for entry in fs::read_dir(from).map_err(unread)? {
        let entry = entry.map_err(unread)?;
        copy_all(&entry.path(), &to.join(entry.file_name()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of one test's own, standing in for the temporary folder.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(test: &str) -> Scratch {
            let path = std::env::temp_dir().join(format!("reload-copy-{test}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Scratch(path)
        }

        /// A bundle of one library, holding `build`.
        fn bundle(&self, build: &str) -> PathBuf {
            let bundle = self.0.join("Gain.vst3");
            fs::create_dir_all(bundle.join("Contents")).unwrap();
            fs::write(library(&bundle), build).unwrap();
            bundle
        }

        /// A private folder called `name` with a lock nobody holds and a
        /// copy in it: what a process that died leaves.
        fn left(&self, name: &str) -> PathBuf {
            let path = self.0.join(name);
            make_private(&path).unwrap();
            fs::write(path.join(LOCK), "").unwrap();
            fs::create_dir(path.join("0")).unwrap();
            fs::write(path.join("0").join("Gain.clap"), "old").unwrap();
            path
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn library(bundle: &Path) -> PathBuf {
        bundle.join("Contents").join("Gain.so")
    }

    fn named(digit: char) -> String {
        format!("{PREFIX}{}", digit.to_string().repeat(16))
    }

    #[test]
    fn a_copy_that_fails_names_the_path_and_the_systems_reason() {
        let scratch = Scratch::new("fails");
        let folder = Arc::new(Folder::make(&scratch.0).unwrap());
        let gone = scratch.0.join("Gone.vst3");
        let reason = File::open(&gone).unwrap_err().to_string();
        let why = folder.copy(&gone).unwrap_err();
        assert!(why.contains(&gone.display().to_string()) && why.contains(&reason), "{why}");
        assert!(!folder.path.join("0").exists(), "what it began is removed");

        let nowhere = scratch.0.join("nowhere");
        let why = Folder::make(&nowhere).unwrap_err();
        assert!(why.contains(&nowhere.display().to_string()) && why.contains(&reason), "{why}");
    }

    #[test]
    fn two_folders_dont_collide_and_each_goes_with_its_last_copy() {
        let scratch = Scratch::new("two");
        let bundle = scratch.bundle("first");
        let (mine, theirs) = (
            Arc::new(Folder::make(&scratch.0).unwrap()),
            Arc::new(Folder::make(&scratch.0).unwrap()),
        );
        assert_ne!(mine.path, theirs.path);
        let first = mine.copy(&bundle).unwrap();
        scratch.bundle("second");
        let second = mine.copy(&bundle).unwrap();
        let other = theirs.copy(&bundle).unwrap();
        assert_ne!(first.bundle(), second.bundle());
        assert_eq!(fs::read_to_string(library(first.bundle())).unwrap(), "first");
        assert_eq!(fs::read_to_string(library(second.bundle())).unwrap(), "second");

        let (path, first_bundle) = (mine.path.clone(), first.bundle().to_path_buf());
        drop((mine, first));
        assert!(!first_bundle.exists(), "a copy goes when it's let go of");
        assert!(library(second.bundle()).exists(), "the others stay");
        drop(second);
        assert!(!path.exists(), "the folder goes with its last copy");
        assert!(library(other.bundle()).exists(), "the other folder is left alone");
    }

    #[test]
    fn leftovers_are_removed_and_a_living_process_keeps_its_own() {
        let scratch = Scratch::new("leftovers");
        let bundle = scratch.bundle("new");
        let living = Arc::new(Folder::make(&scratch.0).unwrap());
        let copied = living.copy(&bundle).unwrap();
        let left = scratch.left(&named('a'));
        sweep(&scratch.0, living.owner);
        assert!(!left.exists(), "nobody holds its lock");
        assert!(library(copied.bundle()).exists(), "its lock is held");
    }

    #[test]
    fn what_isnt_provably_a_leftover_is_left_alone() {
        let scratch = Scratch::new("foreign");
        let living = Folder::make(&scratch.0).unwrap();
        let another_name = scratch.left("studio-vst3-reload");
        let not_quite = scratch.left(&format!("{PREFIX}notes"));
        let unlocked = scratch.left(&named('b'));
        fs::remove_file(unlocked.join(LOCK)).unwrap();
        sweep(&scratch.0, living.owner);
        for kept in [&another_name, &not_quite, &unlocked] {
            assert!(kept.join("0").join("Gain.clap").exists(), "{}", kept.display());
        }
    }

    #[cfg(unix)]
    #[test]
    fn links_and_other_users_folders_are_never_followed_or_removed() {
        use std::os::unix::fs::{PermissionsExt as _, symlink};
        let scratch = Scratch::new("links");
        let living = Folder::make(&scratch.0).unwrap();
        let mode = fs::metadata(&living.path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700, "open to its user alone");

        let elsewhere = scratch.left("elsewhere");
        let link = scratch.0.join(named('c'));
        symlink(&elsewhere, &link).unwrap();
        let open_to_all = scratch.left(&named('d'));
        fs::set_permissions(&open_to_all, fs::Permissions::from_mode(0o755)).unwrap();
        let holding_a_link = scratch.left(&named('e'));
        symlink(&elsewhere, holding_a_link.join("0").join("out")).unwrap();

        sweep(&scratch.0, living.owner.wrapping_add(1));
        assert!(holding_a_link.exists(), "another user's");
        sweep(&scratch.0, living.owner);
        assert!(fs::symlink_metadata(&link).is_ok(), "a link isn't a folder of copies");
        assert!(open_to_all.exists(), "one of these is never open to others");
        assert!(!holding_a_link.exists());
        assert!(elsewhere.join("0").join("Gain.clap").exists(), "what a link names stays");
    }
}
