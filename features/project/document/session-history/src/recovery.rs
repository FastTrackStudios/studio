//! Recover one damaged representation only when the other is readable.
use super::*;

impl SessionHistory {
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
        let text = disk.joined(folder, &ProjectState::default())?;
        if session_text::from_text(&text).is_err() {
            return result;
        }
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

    pub(super) fn read_song(&mut self, doc: &mut LoroProject, had_history: bool, has_updates: bool) -> Result<Opened, SessionError> {
        let own = self.text_file();
        let read = OnDisk::read(&self.path, &own);
        let recover = has_updates
            && !self
                .store
                .store()
                .saved_by()
                .map_err(history_error(&self.path.join(HISTORY)))?
                .is_some_and(|version| newer(&version, VERSION));
        let opened = (|| {
            let (stamps, disk) = read?;
            self.seen = stamps;
            let Some(disk) = disk else {
                if recover && stamps.song.is_some() {
                    return self.recover_text(&own, None);
                }
                return Ok(if had_history { Opened::History } else { Opened::New });
            };
            self.show = disk.show_name().map(str::to_owned);
            if let Some(beside) = self.saved_beside() {
                // Taken in, what it says would undo all that was saved since.
                self.show = OnDisk::read(&self.path, beside)?
                    .1
                    .and_then(|disk| disk.show_name().map(str::to_owned));
                self.seen = Stamps::of(self);
                self.is_not_the_file();
                return Ok(Opened::History);
            }
            // Check damage and import against the same saved text. Loading
            // it again copies the entire song out of the history a second time.
            let saved = disk::writes(self)?;
            if recover && disk.truncated(&saved) {
                return self.recover_text(&own, None);
            }
            let taken = disk::take_in(doc, self, &disk, &saved)?;
            Ok(match (had_history, taken) {
                (_, None) => Opened::History,
                (true, Some(actions)) => Opened::HistoryAndText { actions },
                (false, Some(_)) => Opened::Text,
            })
        })();
        match opened {
            Err(SessionError::Text { path, error })
                if recover && path == shown(&own) && !matches!(error.problem, session_text::Problem::Version { .. }) =>
            {
                self.recover_text(&own, Some(&error))
            }
            // InvalidData also reports an unsafe show path. A malformed
            // encoding is recoverable, a path violation remains a refusal.
            Err(SessionError::File { path, why })
                if recover
                    && path == shown(&own)
                    && why.kind() == std::io::ErrorKind::InvalidData
                    && fs::read(&own).is_ok_and(|bytes| std::str::from_utf8(&bytes).is_err()) =>
            {
                self.recover_text(&own, None)
            }
            other => other,
        }
    }

    /// Open the history in place of the song's text, which is kept beside
    /// it. `refused`: what in the text didn't read, when it's that.
    fn recover_text(&mut self, file: &Path, refused: Option<&session_text::TextError>) -> Result<Opened, SessionError> {
        disk::keep_aside([file.to_path_buf()])?;
        self.seen = Stamps::of(self);
        let name = &self.name;
        self.recovered(match refused {
            Some(why) => format!(
                "Recovered {name} from its history, because its file was refused at {why}. What you hear is not that file. It was kept beside the song, ending in .changed-outside."
            ),
            None => format!("Recovered {name} from history. The damaged song text was kept beside it."),
        });
        Ok(Opened::History)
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
