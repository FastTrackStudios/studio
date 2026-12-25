//! What a song keeps as it's left: for another song, or for good as the app
//! ends. Its recording stopped and in it, what was done in plug-ins' windows,
//! and a folder of its own for a song that never had one (a REAPER project
//! imported): without one it's only in memory.

#[allow(unused_imports)]
use crate::*;

/// Where a song with no folder is kept, as the app says: its name (none
/// known: none) to the folder it takes, and told once it's there.
pub struct UntitledHome {
    /// The new folder for a song called this.
    pub folder: Box<dyn Fn(Option<&str>) -> PathBuf + Send + Sync>,
    /// The song has been saved in it.
    pub saved: Box<dyn Fn(&Path) + Send + Sync>,
}

impl std::fmt::Debug for UntitledHome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("UntitledHome")
    }
}

/// What leaving a song needs to know.
#[derive(Default)]
pub(crate) struct Leaving {
    /// The document (its id) as a song with no folder was opened or made:
    /// edited since, it's worth keeping. Somebody else's session joined
    /// since is another document, and theirs to keep.
    opened_as: Mutex<Option<(u64, sync::Version)>>,
    /// Where such a song is kept; none, and it isn't (a command that opens
    /// one to look at it).
    home: Mutex<Option<UntitledHome>>,
    /// Held while one is saved: asked for twice at once, it's saved once.
    saving: Mutex<()>,
    /// Said to the window, next to be shown ([`Engine::take_told`]).
    told: Mutex<Option<String>>,
}

impl Engine {
    /// From now on a song with no folder of its own (a REAPER project
    /// imported) is kept in one once it's edited: at the latest as it's left
    /// or the app ends, sooner by [`keep_untitled`](Self::keep_untitled).
    pub fn keep_untitled_in(&self, home: UntitledHome) {
        *self.leaving.home.lock().unwrap_or_else(PoisonError::into_inner) = Some(home);
    }

    /// The song open has no folder of its own as it opens: `from` is the
    /// project file it was imported from, if it was.
    pub(crate) fn opened_untitled(&self, from: Option<&Path>) {
        use sync::SharedDocument as _;
        *self.imported_from.lock().unwrap_or_else(PoisonError::into_inner) = from.map(Path::to_path_buf);
        *self.leaving.opened_as.lock().unwrap_or_else(PoisonError::into_inner) = Some((self.session.document(), self.session.version()));
    }

    /// Whether the song open is only in memory: it has no folder, and it
    /// was edited since it was opened. Asked a few times a second.
    pub fn is_unkept(&self) -> bool {
        use sync::SharedDocument as _;
        if self.session.folder().is_some() || self.leaving.home.lock().unwrap_or_else(PoisonError::into_inner).is_none() {
            return false;
        }
        let opened_as = self.leaving.opened_as.lock().unwrap_or_else(PoisonError::into_inner).clone();
        opened_as.is_some_and(|(document, version)| self.session.document() == document && self.session.version() != version)
    }

    /// The folder a song only in memory would be kept in; none with nothing
    /// to keep ([`is_unkept`](Self::is_unkept)).
    pub fn untitled_home(&self) -> Option<PathBuf> {
        if !self.is_unkept() {
            return None;
        }
        let name = self
            .imported_from()
            .and_then(|from| from.file_stem().map(|stem| stem.to_string_lossy().into_owned()));
        let home = self.leaving.home.lock().unwrap_or_else(PoisonError::into_inner);
        home.as_ref().map(|home| (home.folder)(name.as_deref()))
    }

    /// Save the song that's only in memory in `folder`, where it's kept from
    /// then on. The folder it has, if it was given one meanwhile. Its media
    /// is played from where it is.
    ///
    /// # Errors
    ///
    /// Why it couldn't be saved.
    pub fn keep_untitled(&self, folder: &Path) -> Result<PathBuf, actions::Refusal> {
        let _one = self.leaving.saving.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(has) = self.session.folder() {
            return Ok(has);
        }
        let history = folder.join(session_history::HISTORY);
        let had_history = history.exists();
        let saved = self.run(actions::Request {
            by: session::Author::LOCAL,
            action: project_file::ProjectFileAction::SaveSession {
                to: Some(folder.display().to_string()),
            }
            .into(),
        });
        let Some(folder) = self.session.folder() else {
            // Still only in memory. The history it began there goes, so the
            // next try isn't refused as over a song.
            if !had_history
                && history.exists()
                && let Err(why) = std::fs::remove_file(&history)
            {
                tracing::warn!(%why, file = %history.display(), "a history begun and not finished stays");
            }
            return saved.map(|_| folder.to_path_buf());
        };
        // In its folder from here on, its text saved or not: its edits are
        // in the history there.
        if let Some(home) = &*self.leaving.home.lock().unwrap_or_else(PoisonError::into_inner) {
            (home.saved)(&folder);
        }
        tracing::info!(folder = %folder.display(), "a song with no folder was edited: kept in one of its own");
        saved.map(|_| folder)
    }

    /// This song is left for another: its recording stopped and in it, what
    /// plug-ins' windows did kept, and a folder of its own if it's only in
    /// memory. Whether it was given one now.
    pub(crate) fn leave_song(&self) -> bool {
        self.stop_before_leaving();
        self.keep_whats_open()
    }

    /// [`leave_song`](Self::leave_song), a recording going on: a setlist's
    /// song may be a part of the one being recorded.
    pub(crate) fn keep_whats_open(&self) -> bool {
        self.keep_windows_changes();
        let Some(folder) = self.untitled_home() else { return false };
        match self.keep_untitled(&folder) {
            Ok(_) => true,
            Err(why) => {
                tracing::error!(%why, folder = %folder.display(), "an edited song with no folder couldn't be kept");
                false
            }
        }
    }

    /// What was done in a plug-in's window still open, or not yet kept, kept
    /// in the document.
    pub(crate) fn keep_windows_changes(&self) {
        let mut blocks = self.blocks_with_open_editors();
        blocks.extend(self.writing.take_unkept());
        blocks.sort_unstable();
        blocks.dedup();
        self.keep_plugin_states(&blocks);
    }

    /// The app is ending: what's open is left as for another song, and every
    /// song edited here is whole on disk as this returns. The files are
    /// written before the plug-ins are asked, as one may never answer.
    pub fn finish(&self) {
        self.stop_before_leaving();
        self.session.finish();
        self.keep_whats_open();
        self.session.finish();
    }

    /// Why this song's edits aren't being written to disk; none when they
    /// are. `Pending` while the session is being changed (ask again): this
    /// never waits.
    pub fn unwritten(&self) -> std::task::Poll<Option<String>> {
        self.session.trouble()
    }

    /// Something that happened by itself, for the window to say.
    pub(crate) fn tell(&self, what: String) {
        *self.leaving.told.lock().unwrap_or_else(PoisonError::into_inner) = Some(what);
    }

    /// What last happened by itself (a recording stopped as its disk
    /// filled), said once.
    pub fn take_told(&self) -> Option<String> {
        self.leaving.told.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}
