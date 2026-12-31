//! Recover a damaged history from readable text. Never replace unreadable text.
use super::*;

/// What the window can offer after a refused read. The error itself
/// names the file, line and part that could not be understood.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadFailure {
    Newer,
    Damaged,
    Drive,
}

impl SessionError {
    pub fn read_failure(&self) -> Option<ReadFailure> {
        use session_text::Problem;
        match self {
            Self::Text { error, .. } if matches!(error.problem, Problem::Newer { .. } | Problem::Version { .. }) => {
                Some(ReadFailure::Newer)
            }
            Self::TooNew { .. } => Some(ReadFailure::Newer),
            Self::File { why, .. } if why.kind() == std::io::ErrorKind::InvalidData => Some(ReadFailure::Damaged),
            Self::File { .. } | Self::History { .. } => Some(ReadFailure::Drive),
            Self::Text { .. } | Self::Refused { .. } | Self::NotAHistory { .. } => Some(ReadFailure::Damaged),
            Self::AlreadyASession { .. }
            | Self::NoFolder
            | Self::OldStudio { .. }
            | Self::InAnotherSongsFolder { .. }
            | Self::ShowName { .. } => None,
        }
    }
}

impl SessionHistory {
    /// Whether a separate copy can be offered, without importing the
    /// refused text or creating a new history. Called off the UI thread.
    pub fn has_readable_history(path: &Path) -> bool {
        Self::readable_history(path).is_some()
    }

    /// Read just the history for a separate copy. Never apply the refused text.
    pub fn readable_history(path: &Path) -> Option<ProjectState> {
        let history = own_file::of_path(path).0.join(HISTORY);
        if !history.is_file() {
            return None;
        }
        let all = Store::open(&history).ok()?.load().ok()?.all();
        if all.is_empty() {
            return None;
        }
        Some(LoroProject::restore(fresh_peer(), &all).ok()?.state())
    }

    /// What this opening recovered, for the window to say once.
    pub fn take_recovery(&self) -> Option<String> {
        self.shared.inner.try_lock().ok()?.folder.as_mut()?.recovery.take()
    }

    pub(super) fn read(folder: &Path, asked: Option<&Path>, before: &project_file::ProjectFile) -> Result<(Inner, Opened), SessionError> {
        let history = folder.join(HISTORY);
        let incomplete = torn(&history)?;
        let result = if incomplete {
            Err(SessionError::NotAHistory {
                path: shown(&history),
                why: "incomplete history file".into(),
            })
        } else {
            Self::read_once(folder, asked, before)
        };
        let Err(why) = &result else { return result };
        // Never mistake a lock, an unsupported schema or a full drive for
        // corruption. Turso reports a partial page as a short read.
        let damaged = match why {
            SessionError::NotAHistory { .. } if incomplete => true,
            SessionError::NotAHistory { .. } => Store::open(&history)
                .and_then(|store| store.saved_by())
                .is_ok_and(|version| !version.is_some_and(|version| newer(&version, VERSION))),
            SessionError::History {
                why: StoreError::Database(turso::Error::Corrupt(_) | turso::Error::NotAdb(_)),
                ..
            } => true,
            SessionError::History {
                why: StoreError::Database(error),
                ..
            } => error.to_string().contains("short read on page"),
            _ => false,
        };
        if !damaged {
            return result;
        }
        let file = asked
            .filter(|asked| asked.is_file())
            .map_or_else(|| song_file(folder), Path::to_path_buf);
        let (_, Some(disk)) = OnDisk::read(folder, &file)? else {
            return result;
        };
        disk.check_text(folder, &file)?;
        disk::keep_aside([
            history,
            folder.join(format!("{HISTORY}-wal")),
            folder.join(format!("{HISTORY}-shm")),
        ])?;
        let (mut inner, opened) = Self::read_once(folder, asked, before)?;
        if let Some(open) = inner.folder.as_mut() {
            open.recovered(format!(
                "Recovered {} from the saved song. The damaged history was kept beside it.",
                open.name
            ));
        }
        Ok((inner, opened))
    }
}

impl Folder {
    pub(super) fn recovered(&mut self, message: String) {
        tracing::warn!(folder=%self.path.display(),%message);
        self.recovery = Some(message);
    }

    pub(super) fn read_song(&mut self, doc: &mut LoroProject, had_history: bool) -> Result<Opened, SessionError> {
        let own = self.text_file();
        let (stamps, disk) = OnDisk::read(&self.path, &own)?;
        self.seen = stamps;
        let Some(disk) = disk else {
            return Ok(if had_history { Opened::History } else { Opened::New });
        };
        self.show = disk.show_name().map(str::to_owned);
        if let Some(beside) = self.saved_beside() {
            // Taken in, what it says would undo all that was saved since.
            disk.check_text(&self.path, &own)?;
            let other = OnDisk::read(&self.path, beside)?.1;
            if let Some(other) = &other {
                other.check_text(&self.path, beside)?;
            }
            self.show = other.and_then(|disk| disk.show_name().map(str::to_owned));
            self.seen = Stamps::of(self);
            self.is_not_the_file();
            return Ok(Opened::History);
        }
        // It can take in no text: what the newer app saved is in its history.
        if doc.newer().is_some() {
            return Ok(Opened::History);
        }
        let saved = disk::writes(self)?;
        let taken = disk::take_in(doc, self, &disk, &saved)?;
        Ok(match (had_history, taken) {
            (_, None) => Opened::History,
            (true, Some(actions)) => Opened::HistoryAndText { actions },
            (false, Some(_)) => Opened::Text,
        })
    }
}

/// A zero-length file looks like a new database to the driver. A file
/// truncated exactly between pages may still have a readable schema.
/// Let the database replay any live journal before judging its contents.
fn torn(history: &Path) -> Result<bool, SessionError> {
    use std::io::Read;
    let mut file = match fs::File::open(history) {
        Ok(file) => file,
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(why) => return Err(file_error(history)(why)),
    };
    if history
        .with_file_name(format!("{HISTORY}-wal"))
        .metadata()
        .is_ok_and(|meta| meta.len() > 0)
    {
        return Ok(false);
    }
    let size = file.metadata().map_err(file_error(history))?.len();
    if size < 512 {
        return Ok(true);
    }
    let mut header = [0; 100];
    file.read_exact(&mut header).map_err(file_error(history))?;
    if &header[..16] != b"SQLite format 3\0" {
        return Ok(true);
    }
    let page = match u16::from_be_bytes([header[16], header[17]]) {
        1 => 65536,
        n => u64::from(n),
    };
    let pages = u32::from_be_bytes([header[28], header[29], header[30], header[31]]);
    Ok(header[24..28] == header[92..96] && size < page * u64::from(pages))
}

/// The snapshot and following edits are ordered. A trailing invalid
/// update must not discard readable work since the last text save.
pub(super) fn last_good(store: &Store, history: &Path, all: &[Vec<u8>]) -> Result<Option<LoroProject>, SessionError> {
    let read = || -> Result<_, StoreError> {
        if store.saved_by()?.is_some_and(|version| newer(&version, VERSION)) {
            return Ok(None);
        }
        let mut probe = LoroProject::new(fresh_peer());
        let good = all
            .iter()
            .take_while(|update| probe.import_all(std::slice::from_ref(*update)).is_ok())
            .count();
        let last = store.last_update()?;
        if good == 0
            && store.last_snapshot()? > 0
            && let Some(complete) = store.without_snapshot(last)?
        {
            let mut doc = LoroProject::new(fresh_peer());
            if doc.import_all(&complete.updates).is_ok() {
                store.checkpoint()?;
                keep_history(history).map_err(|why| StoreError::Unwritten(why.to_string()))?;
                store.snapshot(last, &doc.snapshot())?;
                return Ok(Some(doc));
            }
        }
        if good == 0 || good == all.len() || store.last_save()?.is_some_and(|save| save.upto > last - (all.len() - good) as i64) {
            return Ok(None);
        }
        let mut doc = LoroProject::new(fresh_peer());
        if doc.import_all(&all[..good]).is_err() {
            return Ok(None);
        }
        // A fresh snapshot lets later edits open normally. No update
        // rows are deleted, including the unreadable bytes.
        store.snapshot(last, &doc.snapshot())?;
        Ok(Some(doc))
    };
    read().map_err(history_error(history))
}

/// Replacing a broken snapshot changes the database in place. Preserve
/// its bytes first, without replacing an earlier recovery copy.
fn keep_history(history: &Path) -> std::io::Result<()> {
    let mut original = fs::File::open(history)?;
    for number in 1u64.. {
        let suffix = if number == 1 { String::new() } else { format!("-{number}") };
        let path = history.with_file_name(format!("{HISTORY}.changed-outside{suffix}"));
        let mut copy = match fs::File::create_new(&path) {
            Ok(file) => file,
            Err(why) if why.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(why) => return Err(why),
        };
        if let Err(why) = std::io::copy(&mut original, &mut copy).and_then(|_| copy.sync_all()) {
            let _ = fs::remove_file(path);
            return Err(why);
        }
        return Ok(());
    }
    unreachable!("all history backup names taken")
}
