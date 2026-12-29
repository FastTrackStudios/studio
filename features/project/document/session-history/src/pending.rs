//! Local recovery for a validated state shown ahead of history. The project
//! names its media. Neither this file nor its name goes on the wire.

use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, TryLockError},
};

use sha2::{Digest, Sha256};

use super::{Folder, HISTORY, LoroProject, ProjectState, SessionHistory, fresh_peer};

const NAME: &str = ".session-pending";
const FORMAT: u8 = 1;
const HASH: usize = 32;

/// Proof of which pending choice a later acknowledgement may remove.
/// A window uses one serial worker for both writing and retiring choices.
pub struct Pending {
    path: PathBuf,
    digest: [u8; HASH],
}

impl SessionHistory {
    /// Last durable version and latest in-memory values, without asking
    /// the original drive. Only for the process shutdown handler.
    ///
    /// # Errors
    /// No local history, or the spare folder is on the same filesystem.
    pub fn emergency_record(&self, spare: &Path, shown: Option<(&[u8], &ProjectState)>) -> io::Result<Pending> {
        let (base, state, device) = {
            let inner = self.inner();
            let folder = inner.folder.as_ref().ok_or_else(|| io::Error::other("no local song folder"))?;
            let device = folder.file.ok_or_else(|| io::Error::other("unknown original volume"))?.0;
            let base = folder
                .confirmed
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .version
                .clone();
            // Never put a preview from an earlier document over an intervening edit.
            let state = match shown {
                Some((from, state)) if inner.doc.is_at(from) => state.clone(),
                _ => inner.doc.state(),
            };
            (base, state, device)
        };
        if !super::file_id(spare).is_some_and(|id| id.0 != device) {
            return Err(io::Error::other("no separate state volume"));
        }
        Pending::write(spare, &base, &state)
    }

    /// Every history includes every in-memory edit: of the song open, of
    /// those kept ready beside it, and none is being left for another just
    /// now. A busy document must answer again before its last window can go
    /// away. Never waits.
    pub fn safe_to_close(&self) -> bool {
        // Nothing changes place while these are held: each is in one of them.
        let (Some(_leaving), Some(_switching)) = (at_once(&self.shared.leaving), at_once(&self.shared.switching)) else {
            return false;
        };
        let Some(prepared) = at_once(&self.shared.prepared) else {
            return false;
        };
        let beside: Vec<SessionHistory> = prepared.values().map(|song| song.doc.clone()).collect();
        drop(prepared);
        std::iter::once(self).chain(&beside).all(SessionHistory::is_whole)
    }

    /// [`safe_to_close`](Self::safe_to_close) of this one song.
    fn is_whole(&self) -> bool {
        let Ok(inner) = self.shared.inner.try_lock() else { return false };
        inner.folder.as_ref().is_none_or(|folder| folder.is_whole(&inner.doc))
    }

    /// A local window's validated edit. Called only on its recovery worker.
    ///
    /// # Errors
    /// The song is no longer available on the same drive.
    pub fn remember_pending(
        &self,
        base: &sync::Version,
        state: &ProjectState,
        target: Option<&sync::Version>,
    ) -> io::Result<Option<Pending>> {
        let (path, file) = {
            // HeldInner publishes both together, path first. A kit import
            // can hold the document for seconds. Never wait on it to save
            // a choice. Check the exact base on reopening, when it matters.
            let path = self.shared.folder_now.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(path) = path.as_ref() else { return Ok(None) };
            let which = self.shared.which.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if which.theirs {
                return Ok(None);
            }
            (path.clone(), which.file)
        };
        Folder::check_drive(&path.join(HISTORY), file).map_err(io::Error::other)?;
        if let Some(target) = target {
            put(&path, &base.0, &[], &serde_json::to_vec(&target.0)?).map(Some)
        } else {
            Pending::write(&path, &base.0, state).map(Some)
        }
    }
}

/// `lock`, if nobody has it now: never waited for.
fn at_once<T>(lock: &Mutex<T>) -> Option<MutexGuard<'_, T>> {
    match lock.try_lock() {
        Ok(held) => Some(held),
        Err(TryLockError::Poisoned(held)) => Some(held.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

impl Pending {
    /// Save the displayed state against the exact causal version it replaces.
    ///
    /// # Errors
    /// The song's drive is unavailable or could not finish the write.
    pub fn write(folder: &Path, base: &[u8], state: &ProjectState) -> io::Result<Self> {
        put(folder, base, &[], &serde_json::to_vec(state)?)
    }

    /// Retire this choice only if another has not replaced it.
    ///
    /// # Errors
    /// The file could not be read or removed.
    pub fn retire(self) -> io::Result<()> {
        let mut digest = [0; HASH];
        let mut file = match File::open(&self.path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            other => other?,
        };
        file.read_exact(&mut digest)?;
        if digest == self.digest {
            fs::remove_file(&self.path)?;
            sync_directory(self.path.parent().expect("a song folder"))?;
        }
        Ok(())
    }
}

fn sync_directory(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    File::open(path)?.sync_all()?;
    Ok(())
}

// The checksum covers the format, both length-prefixed version vectors and
// the complete text. A crash during staging leaves the previous choice intact.
fn put(folder: &Path, base: &[u8], applying: &[u8], text: &[u8]) -> io::Result<Pending> {
    let header = [FORMAT];
    let size = (base.len() as u64).to_le_bytes();
    let next = (applying.len() as u64).to_le_bytes();
    let parts: [&[u8]; 6] = [&header, &size, base, &next, applying, text];
    let mut hash = Sha256::new();
    for part in parts {
        hash.update(part);
    }
    let digest: [u8; HASH] = hash.finalize().into();
    let path = folder.join(NAME);
    let staging = folder.join(format!("{NAME}.{}.tmp", fresh_peer()));
    let mut file = File::create_new(&staging)?;
    let write = || -> io::Result<()> {
        file.write_all(&digest)?;
        for part in parts {
            file.write_all(part)?;
        }
        file.sync_all()?;
        drop(file);
        fs::rename(&staging, &path)?;
        sync_directory(folder)
    };
    if let Err(why) = write() {
        let _ = fs::remove_file(staging);
        return Err(why);
    }
    Ok(Pending { path, digest })
}

fn vector<'a>(bytes: &mut &'a [u8]) -> Option<&'a [u8]> {
    let size = u64::from_le_bytes(bytes.split_off(..8)?.try_into().ok()?);
    bytes.split_off(..usize::try_from(size).ok()?)
}

impl Folder {
    pub(super) fn resume_pending(&mut self, doc: &mut LoroProject) {
        let path = self.path.join(NAME);
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(why) if why.kind() == io::ErrorKind::NotFound => return,
            Err(_) => {
                self.recovered("Could not read the pending edit. Kept it beside the song.".into());
                return;
            }
        };
        let Some((digest, data)) = bytes.split_at_checked(HASH) else {
            return;
        };
        if Sha256::digest(data).as_slice() != digest {
            return;
        }
        let pending = Pending {
            path,
            digest: digest.try_into().expect("checksum length"),
        };
        if let Err(why) = self.try_pending(doc, pending, data) {
            let aside = self.path.join(format!("{NAME}.aside.{}", fresh_peer()));
            if let Err(error) = fs::rename(self.path.join(NAME), aside) {
                tracing::warn!(%error, "could not move pending edit aside");
            }
            self.recovered(format!("Pending edit kept aside. {why}"));
        }
    }

    fn try_pending(&mut self, doc: &mut LoroProject, pending: Pending, data: &[u8]) -> Result<(), &'static str> {
        let Some((&FORMAT, mut bytes)) = data.split_first() else {
            return Err("This version of Session cannot read it.");
        };
        let invalid = "The edit could not be read.";
        let base = vector(&mut bytes).ok_or(invalid)?;
        let applying = vector(&mut bytes).ok_or(invalid)?;
        let remove = "Could not remove the completed edit.";
        if !applying.is_empty() && doc.is_at(applying) {
            return pending.retire().map_err(|_| remove);
        }
        if !doc.is_at(base) {
            return Err("The song has changed.");
        }
        // A version vector (JSON array) names a previously written side.
        // Only a new edit requires the project itself (JSON object).
        let target: ProjectState = if bytes.first() == Some(&b'[') {
            let version: Vec<u8> = serde_json::from_slice(bytes).map_err(|_| invalid)?;
            doc.state_at(&version).ok_or(invalid)?
        } else {
            serde_json::from_slice(bytes).map_err(|_| invalid)?
        };
        if target == doc.state() {
            return pending.retire().map_err(|_| remove);
        }
        // Validate on a fork. Nothing on disk or in the open copy changes
        // on refusal. Name the exact result before the append so a second
        // crash between the append and unlink cannot replay the edit.
        let (copy, update) = doc.recovered(fresh_peer(), &target).ok_or(invalid)?;
        let version = copy.version();
        let failed = "Could not write the recovered edit.";
        Self::check_drive(&self.path.join(HISTORY), self.file).map_err(|_| failed)?;
        let applying = put(&self.path, base, &version, bytes).map_err(|_| failed)?;
        self.store.store().append(&update).map_err(|_| failed)?;
        *doc = copy;
        self.kept.version.clone_from(&version);
        self.confirmed.lock().unwrap_or_else(std::sync::PoisonError::into_inner).version = version;
        self.since_snapshot += 1;
        self.recovered("Recovered the last pending edit.".into());
        applying.retire().map_err(|_| remove)
    }
}
