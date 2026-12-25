//! What an app with no page keeps: a folder of its own, a file for each
//! thing, named by its key's hash (a key is a path of any length).

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use crate::{Claim, Device};

/// How long Drive is waited for when what was asked is kept.
const PATIENCE: Duration = Duration::from_secs(6);

/// The folder `at`; clones share it.
#[derive(Debug, Clone)]
pub struct Folder {
    at: PathBuf,
    signed_in: fn() -> Option<String>,
    /// What this program has claimed: a lock on a file doesn't tell its own
    /// program's windows apart everywhere.
    claimed: Rc<RefCell<BTreeSet<String>>>,
}

impl Folder {
    /// `signed_in` says which sign-in is here.
    #[must_use]
    pub fn new(at: PathBuf, signed_in: fn() -> Option<String>) -> Folder {
        Folder {
            at,
            signed_in,
            claimed: Rc::default(),
        }
    }

    fn file(&self, key: &str) -> PathBuf {
        self.at.join(blake3::hash(key.as_bytes()).to_hex().as_str())
    }

    /// Whole or not at all: a phone kills an app in the middle of anything.
    fn write(&self, to: &Path, bytes: &[u8]) -> std::io::Result<()> {
        use std::io::Write as _;
        std::fs::create_dir_all(&self.at)?;
        let new = to.with_extension(format!("{}-new", std::process::id()));
        let mut file = std::fs::File::create(&new)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        std::fs::rename(&new, to)
    }
}

impl Device for Folder {
    async fn get(&self, key: &str) -> Option<Vec<u8>> {
        std::fs::read(self.file(key)).ok()
    }

    async fn put(&self, key: &str, bytes: Vec<u8>) -> bool {
        self.write(&self.file(key), &bytes).is_ok()
    }

    async fn remove(&self, key: &str) {
        let _ = std::fs::remove_file(self.file(key));
    }

    async fn clear(&self) {
        let _ = std::fs::remove_dir_all(&self.at);
    }

    async fn patience(&self) {
        futures_timer::Delay::new(PATIENCE).await;
    }

    fn signed_in(&self) -> Option<String> {
        (self.signed_in)()
    }

    /// Held against this program's other windows, and against other programs
    /// by a lock on a file, which a killed one lets go of.
    async fn claim(&self, key: &str) -> Option<Claim> {
        if !self.claimed.borrow_mut().insert(key.to_owned()) {
            return None;
        }
        let (claimed, mine) = (self.claimed.clone(), key.to_owned());
        let let_go = move |lock: Option<std::fs::File>| {
            drop(lock);
            claimed.borrow_mut().remove(&mine);
        };
        let _ = std::fs::create_dir_all(&self.at);
        let lock = std::fs::File::create(self.file(key).with_extension("lock")).ok();
        if let Some(Err(std::fs::TryLockError::WouldBlock)) = lock.as_ref().map(std::fs::File::try_lock) {
            let_go(None);
            return None;
        }
        Some(Claim::new(move || let_go(lock)))
    }
}

#[cfg(test)]
mod tests {
    use pollster::block_on;

    use super::Folder;
    use crate::Device as _;

    #[test]
    fn what_is_kept_is_there_for_the_next_run_until_it_is_cleared() {
        let folder = tempfile::tempdir().expect("a folder");
        let open = || Folder::new(folder.path().join("kept"), || None);
        let long = format!("file/band/{}", "Ångström/".repeat(60));
        block_on(async {
            assert_eq!(open().get(&long).await, None);
            assert!(open().put(&long, b"one".to_vec()).await);
            assert!(open().put(&long, b"two".to_vec()).await);
            assert!(open().put("other", b"three".to_vec()).await);
            assert_eq!(open().get(&long).await.as_deref(), Some(&b"two"[..]));
            open().remove("other").await;
            assert_eq!(open().get("other").await, None);
            open().clear().await;
            assert_eq!(open().get(&long).await, None);
        });
        assert!(!folder.path().join("kept").exists(), "nothing is left");
        std::fs::write(folder.path().join("full"), "a file where the folder would be").expect("written");
        let full = Folder::new(folder.path().join("full"), || None);
        assert!(!block_on(full.put("a", b"b".to_vec())), "what can't be kept is said not to be");
    }

    #[test]
    fn a_place_is_one_windows_until_it_closes() {
        let folder = tempfile::tempdir().expect("a folder");
        let open = || Folder::new(folder.path().to_owned(), || None);
        let (one, other) = (open(), open());
        let held = block_on(one.claim("place")).expect("free");
        assert!(block_on(one.clone().claim("place")).is_none(), "this window has it");
        assert!(block_on(other.claim("place")).is_none(), "and so do others see it");
        assert!(block_on(other.claim("another")).is_some());
        drop(held);
        assert!(block_on(other.claim("place")).is_some(), "let go of");
    }
}
