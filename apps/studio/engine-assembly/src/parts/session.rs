//! The session: opening, making and saving it, the session host (presence, sync, the connection), and the song's files.
//!
//! Part of [`Engine`]: moved out of `lib.rs` as it was (see the crate's
//! README for what goes where).

#[allow(unused_imports)]
use crate::*;

#[allow(unused_imports)]
use account::Accounts as _;
use project_import::ImportSource;
#[allow(unused_imports)]
use room::RoomStore as _;
#[allow(unused_imports)]
use session::SessionHost as _;
#[allow(unused_imports)]
use set_playback::SetPlayback as _;
use std::collections::{BTreeMap, HashSet};

impl Engine {
    /// True once the local document has reached its drive.
    pub fn safe_to_close(&self) -> bool {
        self.session.safe_to_close()
    }

    /// Copy the pending edit to another local volume at system shutdown.
    ///
    /// # Errors
    /// No other volume was available or the recovery write failed.
    pub fn emergency_record(&self, spare: &Path, shown: Option<(&[u8], &ProjectState)>) -> std::io::Result<session_history::Pending> {
        self.session.emergency_record(spare, shown)
    }

    /// Save an in-process window's latest choice beside the song.
    ///
    /// # Errors
    /// The song's drive could not accept the recovery file.
    pub fn remember_pending(
        &self,
        base: &sync::Version,
        state: &project::ProjectState,
        target: Option<&sync::Version>,
    ) -> std::io::Result<Option<session_history::Pending>> {
        self.session.remember_pending(base, state, target)
    }

    /// [`run`](Self::run)'s session actions (its arms, as they were).
    pub(crate) fn run_session(&self, action: &actions::Action, request: Asked) -> Result<Option<serde_json::Value>, actions::Refusal> {
        use actions::{Action, ActionError, Refusal, read::ReadAction};
        let answer = |value: Result<serde_json::Value, serde_json::Error>| Some(value.expect("our own values serialize"));
        match action {
            // Who is here, the lock and the connection: the session host's.
            Action::Session(act) => self
                .session_service
                .act(request.by, act.clone())
                .map(|()| None)
                .map_err(Refusal::Session),
            Action::Sync(act) => self.session_service.sync(*act).map(|()| None).map_err(Refusal::Sync),
            // Answered with the connection after it (sharing: its invite).
            Action::Connection(act) => self
                .connect(act)
                .map(|()| answer(serde_json::to_value(self.session_service.status())))
                .map_err(Refusal::Connection),
            Action::Read(ReadAction::GetSession) => Ok(answer(serde_json::to_value(self.session_service.session()))),
            // The load going on or the last one (`loading::Progress`).
            Action::Read(ReadAction::GetLoad) => Ok(answer(serde_json::to_value(self.loading.progress()))),
            // Each track's rig as the audio side runs it: its patches and the one playing.
            Action::Read(ReadAction::GetRigs) => {
                use project::Project as _;
                let tracks: Vec<track::TrackId> = self.project.state().tracks.all().iter().map(|track| track.id).collect();
                let rigs: Vec<serde_json::Value> = tracks
                    .into_iter()
                    .filter_map(|track| {
                        let control = self.rig_on(track)?;
                        Some(serde_json::json!({ "track": track.0, "patches": control.patches(), "playing": control.playing() }))
                    })
                    .collect();
                Ok(Some(serde_json::json!({ "rigs": rigs })))
            }
            // A person's presence in the arrangement (edit cursor, time
            // selection, loop range, selection, razor areas), asked by a
            // front end with no window: kept for them and sent to everyone.
            Action::Timeline(act) if act.is_presence() => self.timeline_presence(request.by, act),
            // A person's selection in the MIDI editor, decided against the
            // item's content: kept in their presence and sent to everyone.
            Action::MidiSelection(act) => self.midi_selection_presence(request.by, act),
            // One window's own: its view (zoom, scroll, folds, heights,
            // snap, follow), the arrangement's style and page, its
            // workspace, docks and windows, the keymap's commands (resolved
            // against what it shows), and reads that need them.
            Action::Timeline(_)
            | Action::Command(_)
            | Action::Workspace(_)
            | Action::Dock(_)
            | Action::Windows(_)
            | Action::Arrangement(_)
            | Action::AudioEditor(_)
            | Action::AudioEditorView(_)
            | Action::MidiEditor(_)
            | Action::ChartView(_)
            | Action::StageCamera(_)
            | Action::MixerView(_)
            | Action::Read(ReadAction::ResolveSpan { .. }) => Err(Refusal::Action(ActionError::WindowsOwn {
                name: action.name().to_string(),
            })),
            // An old Studio song: imported into a new session folder, by
            // choice; opened any other way, refused with the import offered.
            Action::ProjectFile(project_file::ProjectFileAction::ImportOldSession { from, to, copy_media }) => {
                if from.trim().is_empty() || to.trim().is_empty() {
                    return Err(Refusal::ProjectFile(project_file::ProjectFileError::ImportWhere));
                }
                if self.importing().is_none() {
                    return Err(engine_part::not_in_this_app(action, project_import::IMPORT));
                }
                let report = self
                    .import_old_session(Path::new(from), Path::new(to), *copy_media)
                    .map_err(|why| {
                        Refusal::ProjectFile(project_file::ProjectFileError::Disk {
                            path: from.clone(),
                            why: why.to_string(),
                        })
                    })?;
                self.record_change(request.by, vec![action.name().to_string()], None);
                Ok(answer(serde_json::to_value(project_file::FileDone::Imported(report))))
            }
            // A show recorded whole, made a song of.
            Action::ProjectFile(project_file::ProjectFileAction::ImportShow { from, to }) => {
                if from.trim().is_empty() || to.trim().is_empty() {
                    return Err(Refusal::ProjectFile(project_file::ProjectFileError::ImportWhere));
                }
                let report = self.import_show(Path::new(from), Path::new(to)).map_err(|why| {
                    Refusal::ProjectFile(project_file::ProjectFileError::Disk {
                        path: from.clone(),
                        why: why.to_string(),
                    })
                })?;
                self.record_change(request.by, vec![action.name().to_string()], None);
                Ok(answer(serde_json::to_value(project_file::FileDone::Imported(report))))
            }
            // The song's light shows are files in its folder (`Ignition/`):
            // chosen here, where the open session is.
            Action::ProjectFile(project_file::ProjectFileAction::ChooseLightShow { name }) => {
                let refused = |why: session_history::SessionError| {
                    Refusal::ProjectFile(project_file::ProjectFileError::Disk {
                        path: self.session.folder().map(|folder| folder.display().to_string()).unwrap_or_default(),
                        why: why.to_string(),
                    })
                };
                let actions = match name {
                    Some(name) => {
                        let actions = self.session.choose_light_show(name).map_err(refused)?;
                        self.record_change(request.by, vec![action.name().to_string()], None);
                        actions
                    }
                    None => 0,
                };
                let (show, shows) = self
                    .session
                    .light_shows()
                    .ok_or_else(|| refused(session_history::SessionError::NoFolder))?;
                Ok(Some(serde_json::json!({ "show": show, "shows": shows, "actions": actions })))
            }
            Action::ProjectFile(project_file::ProjectFileAction::CompareCopy { path }) => {
                let compared = self.compare_copy(Path::new(path)).map_err(Refusal::ProjectFile)?;
                Ok(answer(serde_json::to_value(project_file::FileDone::Compared(compared))))
            }
            Action::ProjectFile(project_file::ProjectFileAction::MergeCopy { path, seen }) => {
                let _writing = crate::Activity::start(&self.jobs, "Bringing in a copy");
                // What was done in the windows is here first.
                self.keep_windows_changes(Windows::All).map_err(|error| {
                    Refusal::ProjectFile(project_file::ProjectFileError::Disk {
                        path: error.folder,
                        why: error.why,
                    })
                })?;
                let merged = self
                    .merge_copy(Path::new(path), seen.as_deref(), request.by)
                    .map_err(Refusal::ProjectFile)?;
                Ok(answer(serde_json::to_value(project_file::FileDone::Merged(merged))))
            }
            Action::ProjectFile(
                project_file::ProjectFileAction::OpenAsItsOwnSong { path }
                | project_file::ProjectFileAction::NewSession(project_file::NewSong { from: Some(path), .. }),
            ) if self.old_song(Path::new(path)).is_some() => Err(Refusal::ProjectFile(self.old_song_refused(path))),
            Action::ProjectFile(project_file::ProjectFileAction::OpenAsItsOwnSong { path }) if !path.trim().is_empty() => {
                let text = Path::new(path);
                let opened = self.open_as_its_own_song(text, &session_history::folder_for(text));
                opened.map_err(|why| {
                    Refusal::ProjectFile(project_file::ProjectFileError::Disk {
                        path: path.clone(),
                        why: why.to_string(),
                    })
                })?;
                let path = self.session.text_file().map(|file| file.display().to_string()).unwrap_or_default();
                Ok(answer(serde_json::to_value(project_file::FileDone::Saved { path })))
            }
            // The song's files: what opens or makes a session finds its media there.
            Action::ProjectFile(file) => {
                use project_file::{ProjectFileAction, ProjectFiles as _};
                if let ProjectFileAction::OpenSession {
                    name: None,
                    path: Some(path),
                } = file
                {
                    // Before the song open is left.
                    self.may_open(path).map_err(Refusal::ProjectFile)?;
                }
                if matches!(file, ProjectFileAction::NewSession(_) | ProjectFileAction::OpenSession { .. }) {
                    self.leave_song().map_err(|unkept| {
                        Refusal::ProjectFile(project_file::ProjectFileError::Disk {
                            path: unkept.folder,
                            why: unkept.why,
                        })
                    })?;
                }
                let _writing = match file {
                    ProjectFileAction::SaveSession { .. } | ProjectFileAction::CheckpointSession { .. } => {
                        self.take_in_before_saving();
                        self.keep_windows_changes(Windows::All).map_err(|error| {
                            Refusal::ProjectFile(project_file::ProjectFileError::Disk {
                                path: error.folder,
                                why: error.why,
                            })
                        })?;
                        Some(crate::Activity::start(&self.jobs, "Saving song"))
                    }
                    ProjectFileAction::BackupSession { .. } => Some(crate::Activity::start(&self.jobs, "Copying media")),
                    _ => None,
                };
                if let ProjectFileAction::SaveSession { to: Some(to) } = file {
                    self.keep_media_where_it_is(Path::new(to.strip_suffix(".session").unwrap_or(to)));
                }
                let folder = match file {
                    ProjectFileAction::OpenSession {
                        name: None,
                        path: Some(path),
                    } => {
                        let path = Path::new(path);
                        let in_file = path.extension().is_some_and(|e| e.eq_ignore_ascii_case(session_history::EXTENSION));
                        Some(if in_file { path.parent().unwrap_or(Path::new(".")) } else { path })
                    }
                    _ => None,
                };
                // A version of this song (by its name) isn't another song.
                let another = matches!(file, ProjectFileAction::NewSession(_)) || folder.is_some_and(|folder| self.opens_another(folder));
                let was = folder.map(|folder| self.song_opens_in(folder));
                let done = {
                    // A recording just stopping is put in its song first.
                    let _step = self.recording_step();
                    if another {
                        self.comes_in_place(true, false, None);
                    }
                    self.files.run(file.clone(), project_file::When(now_seconds()))
                };
                let done = done
                    .inspect_err(|_| {
                        if another {
                            self.in_place.is_not();
                        }
                        if let Some(was) = &was {
                            self.media_in(was);
                        }
                    })
                    .map_err(Refusal::ProjectFile)?;
                match (self.session.folder(), file) {
                    (Some(folder), _) => self.media_in(&folder),
                    (None, ProjectFileAction::NewSession(_)) => self.opened_untitled(None),
                    (None, _) => {}
                }
                Ok(answer(serde_json::to_value(done)))
            }
            Action::ProjectFileRead(query) => {
                use project_file::ProjectFiles as _;
                Ok(answer(serde_json::to_value(self.files.read(query.clone()))))
            }
            _ => unreachable!("routed here by `run`"),
        }
    }

    /// An imported song's first save makes its folder at `to`: media named
    /// from the folder it was opened in is named by its whole path, so the
    /// saved song still plays it. Saved where its media is, nothing changes.
    fn keep_media_where_it_is(&self, to: &Path) {
        let opened_in = std::path::PathBuf::from(self.media_folder.lock().unwrap_or_else(PoisonError::into_inner).clone());
        let (Ok(opened_in), Ok(to)) = (std::path::absolute(opened_in), std::path::absolute(to)) else {
            return;
        };
        if self.session.folder().is_some() || opened_in == to {
            return;
        }
        self.mend_media(|state| whole_paths(state, |source| Path::new(source).is_relative().then(|| opened_in.join(source))));
        *self.brought.lock().unwrap_or_else(PoisonError::into_inner) = Some(Brought {
            document: self.session.document(),
            from: opened_in,
            seen: None,
            here: HashSet::new(),
        });
    }

    /// The song's media named otherwise: where it is, not what anyone did,
    /// so no undo takes it back.
    fn mend_media(&self, make: impl FnOnce(&ProjectState) -> Vec<project::ProjectAction>) {
        if let Err(why) = self.session.mend(make) {
            tracing::warn!(%why, "the song's media couldn't be named by whole paths: the saved copy may not find it");
        }
    }

    /// An undo in a song [brought](Self::keep_media_where_it_is) into a
    /// folder of its own can bring back an item deleted before: it names
    /// its media as it did then, from the folder the song was opened in.
    /// Not with others in the session: a file of theirs not here yet may
    /// have the name of one there.
    pub(crate) fn follow_media_brought(&self) {
        use sync::SharedDocument as _;
        let mut brought = self.brought.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(song) = brought.as_mut() else { return };
        if self.session.document() != song.document {
            *brought = None;
            return;
        }
        let version = self.session.version();
        if song.seen.as_ref() == Some(&version) || self.session_host.others().is_some_and(|others| others > 0) {
            return;
        }
        // None while it's being saved there: next time.
        let Some(folder) = self.session.folder() else { return };
        song.seen = Some(version);
        let state = self.project.state();
        let mut left: HashSet<String> = HashSet::new();
        for source in audio_item::sources(state.items.all()) {
            if source.is_empty() || Path::new(source).is_absolute() || song.here.contains(source) || left.contains(source) {
                continue;
            }
            if !folder.join(source).exists() && song.from.join(source).is_file() {
                left.insert(source.to_owned());
            } else {
                song.here.insert(source.to_owned());
            }
        }
        if !left.is_empty() {
            self.mend_media(|state| whole_paths(state, |source| left.contains(source).then(|| song.from.join(source))));
        }
    }

    /// The names of the files beside a song brought here, and in its media
    /// folders: an undo may bring back an item that plays one, so no new
    /// take is given its name.
    pub(crate) fn names_brought(&self) -> Vec<String> {
        let brought = self.brought.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(song) = brought.as_ref().filter(|song| song.document == self.session.document()) else {
            return Vec::new();
        };
        ["", "Media", "media"]
            .iter()
            .filter_map(|folder| std::fs::read_dir(song.from.join(folder)).ok())
            .flat_map(|files| files.filter_map(Result::ok))
            .map(|file| file.file_name().to_string_lossy().into_owned())
            .collect()
    }

    /// Open `path`: a session folder (or the `.session` file in one), by
    /// the session's rules; or another program's project ([`ImportSource`]) or the JSON
    /// description of one, imported into the session open now as one step.
    /// Media is found from the folder. Gives back how a session opened, or
    /// what an imported file holds that the project can't yet. A song old
    /// Studio saved is refused, nothing written, with the import offered
    /// ([`OpenError::OldSession`], [`import_old_session`](Self::import_old_session)),
    /// and so is a `.session` in another song's folder
    /// ([`refuse_in_another_songs_folder`]). Another song's folder opens at
    /// its beginning, as with [`open_song_file`](Self::open_song_file).
    pub fn open(&self, path: &Path) -> Result<Open, OpenError> {
        self.open_path(path, false, None)
    }

    /// File > Open switches songs. An imported file gets a fresh document,
    /// even when a named session was open. Parse it before leaving that document.
    /// It starts at its beginning: the playhead and the loop were places in
    /// the song before.
    pub fn open_song_file(&self, path: &Path) -> Result<Open, OpenError> {
        self.open_path(path, true, None)
    }

    /// Open the `.session` `text`, which may be in another song's folder, as
    /// a song of its own: a copy in `folder` ([`session_history::folder_for`]
    /// names one), its media named where it is. `text` stays as it is.
    ///
    /// # Errors
    ///
    /// It doesn't read, `folder` can't be written or has a song, or the song
    /// open can't be left.
    pub fn open_as_its_own_song(&self, text: &Path, folder: &Path) -> Result<Open, OpenError> {
        self.refuse_old(text)?;
        self.leave_song()?;
        let own = session_history::copy_into(text, folder)?;
        self.open_song_file(&own)
    }

    /// `in_window`: the song opens in a running window, which does this once
    /// it's in place ([`open_song_in_window`](Self::open_song_in_window)).
    pub(crate) fn open_path(&self, path: &Path, new_document: bool, in_window: Option<OnceInPlace>) -> Result<Open, OpenError> {
        self.refuse_old(path)?;
        refuse_in_another_songs_folder(path)?;
        self.leave_song()?;
        // A load of its own, unless the caller began one (and finishes it).
        let name = path
            .file_stem()
            .map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned());
        let opening = if is_session_folder(path) || path.extension().is_some_and(|e| e.eq_ignore_ascii_case(session_history::EXTENSION)) {
            loading::Opening::Session
        } else {
            loading::Opening::Import
        };
        let own = self.loading.begin_unless_loading(&name, opening);
        let opened = self.open_reported(path, new_document, in_window);
        if let Err(why) = &opened {
            self.loading
                .problem_once(loading::Stage::Reading, &name, loading::ProblemKind::Unreadable, why.to_string());
        }
        self.loading.engine_done();
        if own {
            self.loading.finish();
        }
        opened
    }

    /// [`open`](Self::open)'s work, reported into the load going on.
    fn open_reported(&self, path: &Path, new_document: bool, in_window: Option<OnceInPlace>) -> Result<Open, OpenError> {
        let is = |extension: &str| path.extension().is_some_and(|e| e.eq_ignore_ascii_case(extension));
        if is_session_folder(path) || is(session_history::EXTENSION) {
            let folder = if path.is_dir() {
                path
            } else {
                path.parent().unwrap_or(Path::new("."))
            };
            self.loading.reading_folder(folder);
            let another = self.opens_another(folder);
            if in_window.is_some() {
                self.opens_at(if another { 0.0 } else { self.playhead() });
            }
            let was = self.song_opens_in(folder);
            let how = {
                // A recording just stopping is put in its song first.
                let _step = self.recording_step();
                self.comes_in_place(another, another, in_window);
                self.session.open(path)
            };
            // One that doesn't open leaves the song open its own media.
            let how = how.inspect_err(|_| {
                self.in_place.is_not();
                self.media_in(&was);
            })?;
            // The mix followed it from its folder as it came in place.
            self.followed_open.store(self.session.opens(), std::sync::atomic::Ordering::Release);
            let (how, actions) = SessionOpened::of(how);
            // Its on-open steps: the venue paired, the drums' markers made
            // hit items (as every other way a song opens).
            self.song_opened_if_new();
            self.find_opened_media(None);
            return Ok(Open::Session(how, actions));
        }
        let shown = path.display().to_string();
        self.loading.item_once(
            loading::Stage::Reading,
            &crate::load_feed::file_name(&media::MediaId(shown.clone())),
            std::fs::metadata(path).map_or(0, |found| found.len()),
        );
        let read = |why| OpenError::Read { path: shown.clone(), why };
        let (building, not_carried, moved) = if let Some(source) = ImportSource::of(path) {
            let called = source.called();
            let importing = self.importing().ok_or_else(|| OpenError::NoImport {
                path: shown.clone(),
                called,
            })?;
            // Not there, or not to be read: said as that.
            std::fs::metadata(path).map_err(read)?;
            let opened = importing
                .open(source, path)
                .map_err(|why| OpenError::NotImported { path: shown, called, why })?;
            (opened.actions, opened.not_carried, opened.moved)
        } else {
            let text = std::fs::read_to_string(path).map_err(read)?;
            let opened: ProjectState = serde_json::from_str(&text).map_err(|why| OpenError::NotAProject { path: shown, why })?;
            (opened.building_actions(), Vec::new(), BTreeMap::new())
        };
        if in_window.is_some() {
            self.opens_at(0.0);
        }
        let was = self.song_opens_in(path.parent().unwrap_or(Path::new("")));
        // File > Open and imports over an automatically kept song both
        // leave the previous history and save destination behind.
        let into_nothing = self.session.folder().is_none() && self.project.state().tracks.is_empty();
        let another = new_document || self.is_kept_here();
        if another {
            {
                let _step = self.recording_step();
                self.session.blank();
            }
            self.opened_untitled(None);
            // Not a song opened: an import has no on-open steps.
            *self.songs_seen.lock().unwrap_or_else(PoisonError::into_inner) = self.session.opens();
        }
        let mut actions = self.project.state().clearing_actions();
        actions.extend(building);
        self.comes_in_place(another, another || into_nothing, in_window);
        self.filled_by(|| self.project.execute_all(actions)).inspect_err(|_| {
            self.in_place.is_not();
            self.media_in(&was);
        })?;
        *self.not_imported.lock().unwrap_or_else(PoisonError::into_inner) =
            Arc::new(not_carried.iter().map(|entry| entry.said.clone()).collect());
        self.heard_afresh();
        self.find_opened_media(Some(moved));
        self.opened_untitled(Some(path));
        self.free_pages.give_back();
        Ok(Open::Imported(not_carried))
    }

    /// Make a new, empty session in `folder` and open it. Refused if the
    /// folder holds a session already.
    pub fn new_session(&self, folder: &Path) -> Result<SessionOpened, OpenError> {
        self.refuse_old(folder)?;
        self.leave_song()?;
        let made = {
            let _step = self.recording_step();
            self.comes_in_place(true, false, None);
            self.session.create(folder)
        };
        let made = made.inspect_err(|_| self.in_place.is_not())?;
        let (how, _) = SessionOpened::of(made);
        self.song_transport.made();
        // Opened as every song is (nothing to move in an empty one): what
        // is put in it later isn't taken for a song just opened.
        self.song_opened_if_new();
        Ok(how)
    }

    /// Write the session's text, in the file it was opened from
    /// (`<folder>/<name>.session` for a new one). Gives the file.
    /// What was done in a plug-in's window still open, or not yet kept, is
    /// kept first, and what the windows did is taken in.
    pub fn save(&self) -> Result<std::path::PathBuf, OpenError> {
        self.take_in_before_saving();
        self.keep_windows_changes(Windows::All)?;
        let _job = crate::Activity::start(&self.jobs, "Saving song");
        Ok(self.session.save()?)
    }

    /// The session's document as the other copies of it see it (a window,
    /// another device): what it has, what another copy lacks, and taking in
    /// what arrived. What it takes in is kept in the session's history and
    /// played, like any step; what the engine is told (command line, HTTP,
    /// MCP) is in what it has.
    /// The engine's part in its session: the frame loop drives it (taking
    /// in, heartbeats, announcing what the engine was told), and the
    /// dispatch serves the session's actions through the same host.
    pub fn session_host(&self) -> SessionHost {
        self.session_host.clone()
    }

    /// Where the engine's session host gets carriers to share and connect
    /// over (the app's: a relay on 127.0.0.1). Until then both are refused.
    pub fn set_session_network(&self, network: Arc<dyn carrier::Network>) {
        self.session_host.set_network(network);
    }

    /// The in-process window's own editable copy at launch.
    pub fn for_window(&self, peer: u64) -> Option<session_history::LoroProject> {
        self.session.for_window(peer)
    }

    pub fn shared(&self) -> SharedDocumentRef {
        Arc::new(Traced(self.session.clone()))
    }

    /// Wait off the window thread, `within` at most, until a published edit
    /// is in the song's history file. The carrier and the history writer are
    /// independent of each other.
    ///
    /// # Errors
    /// It isn't yet, and why. The edit is made all the same.
    pub fn wait_for_history(&self, version: &sync::Version, within: std::time::Duration) -> Result<(), String> {
        use std::{
            sync::mpsc,
            task::Poll,
            time::{Duration, Instant},
        };
        if self.session.folder().is_none() {
            return Ok(());
        }
        let behind = || match self.session.trouble() {
            Poll::Ready(Some(why)) => why,
            _ => "the disk is busy".into(),
        };
        let another = || String::from("another song was opened before it was");
        let document = self.session.document();
        let start = Instant::now();
        while self.session.has(version) != Poll::Ready(true) {
            if self.session.document() != document {
                return Err(another());
            }
            if start.elapsed() >= within {
                return Err(behind());
            }
            std::thread::park_timeout(Duration::from_millis(1));
        }
        let (send, wait) = mpsc::channel();
        self.once_written(move || {
            let _ = send.send(());
        });
        if self.session.document() != document {
            return Err(another());
        }
        wait.recv_timeout(within.saturating_sub(start.elapsed())).map_err(|_| behind())
    }

    /// `then`, on the history writer's thread, once every edit made so far
    /// is in the song's history file, however long that takes.
    pub fn once_written(&self, then: impl FnOnce() + Send + 'static) {
        self.session.once_written(then);
    }

    /// Whether the song open has all that a copy of it at `version` had: not,
    /// it's another song. `Pending` while it's being changed; never waits.
    pub fn has_version(&self, version: &sync::Version) -> std::task::Poll<bool> {
        self.session.has(version)
    }

    /// Whether the song open has just what a copy of it at `version` has:
    /// two copies with the same in them write their versions in different
    /// orders, so the bytes say nothing. Not while it's being changed;
    /// never waits.
    pub fn is_at(&self, version: &sync::Version) -> bool {
        self.session.is_at(version) == std::task::Poll::Ready(true)
    }

    /// This computer's folder for what was worked out of songs' files.
    pub fn reads_folder(&self) -> Option<std::path::PathBuf> {
        self.session.reads_folder()
    }

    /// The session folder open, if one is.
    pub fn session_folder(&self) -> Option<std::path::PathBuf> {
        self.session.folder()
    }

    /// Check the open volume again before writing imported media.
    pub fn check_media_folder(&self, folder: &Path) -> Result<(), String> {
        self.session.check_media_folder(folder).map_err(|why| why.to_string())
    }

    /// Which document the session has open, never waiting for whoever is
    /// changing it ([`SessionHistory::which`](session_history::SessionHistory::which)):
    /// how many times another took the open one's place, and its id.
    pub fn session_document(&self) -> (u64, Option<u64>) {
        self.session.which()
    }

    /// A recovery file outside the song needs absolute media paths. It has
    /// what the windows did.
    pub fn recovery_state(&self) -> project::ProjectState {
        self.take_in_windows(std::time::Duration::ZERO);
        self.session.for_another_folder()
    }

    /// `act` on `by`'s timeline presence, and sent to everyone as theirs
    /// (their pointer and playhead kept). Refused for someone not in the
    /// session: a presence is a person's (join first).
    pub(crate) fn midi_selection_presence(
        &self,
        by: session::Author,
        act: &midi_selection::SelectionAction,
    ) -> Result<Option<serde_json::Value>, actions::Refusal> {
        let session = self.session_service.session();
        let device = session
            .device(by)
            .ok_or(actions::Refusal::Session(session::SessionError::NotHere { author: by }))?;
        let content = match act.item() {
            Some(id) => {
                let state = self.project.state();
                let found = state
                    .items
                    .get(id)
                    .ok_or(actions::Refusal::MidiItem(midi_item::MidiItemError::NoSuchItem { id }))?;
                midi_item::MidiItem::of(found).ok_or(actions::Refusal::MidiItem(midi_item::MidiItemError::NotMidi { id }))?
            }
            None => midi_item::MidiItem::new(),
        };
        let midi = device.presence.midi.apply(&content, act).map_err(actions::Refusal::MidiSelection)?;
        let presence = session::Presence {
            midi,
            ..device.presence.clone()
        };
        let at_ms = device.heard_ms;
        self.session_service
            .act(by, session::SessionAction::SetPresence { presence, at_ms })
            .map_err(actions::Refusal::Session)?;
        Ok(None)
    }

    pub(crate) fn timeline_presence(
        &self,
        by: session::Author,
        act: &timeline::TimelineAction,
    ) -> Result<Option<serde_json::Value>, actions::Refusal> {
        let mut timelines = self.timelines.lock().unwrap_or_else(PoisonError::into_inner);
        let next = timelines
            .get(&by)
            .cloned()
            .unwrap_or_default()
            .apply(act)
            .map_err(actions::Refusal::Timeline)?;
        let session = self.session_service.session();
        let device = session
            .device(by)
            .ok_or(actions::Refusal::Session(session::SessionError::NotHere { author: by }))?;
        let presence = session::Presence {
            timeline: next.presence.clone(),
            ..device.presence.clone()
        };
        let at_ms = device.heard_ms;
        self.session_service
            .act(by, session::SessionAction::SetPresence { presence, at_ms })
            .map_err(actions::Refusal::Session)?;
        timelines.insert(by, next);
        Ok(None)
    }
}

/// How a session folder opened, as the front ends say it (the app sees
/// no implementation's types).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionOpened {
    /// Its history, as the text last saved from it says.
    History,
    /// Its history, and its text, edited since the save, imported on top.
    HistoryAndText,
    /// A history built from its text: there wasn't one.
    Text,
    /// A new, empty session.
    New,
}

impl SessionOpened {
    /// How it opened, and how many actions a text imported on top took.
    pub(crate) fn of(opened: Opened) -> (SessionOpened, usize) {
        match opened {
            Opened::History => (SessionOpened::History, 0),
            Opened::HistoryAndText { actions } => (SessionOpened::HistoryAndText, actions),
            Opened::Text => (SessionOpened::Text, 0),
            Opened::New => (SessionOpened::New, 0),
        }
    }
}

/// What opening a path did.
#[derive(Debug)]
pub enum Open {
    /// A session folder, opened by its rules: how, and how many actions a
    /// text imported on top took.
    Session(SessionOpened, usize),
    /// A file imported as one step, and what it holds that the project can't yet.
    Imported(Vec<NotCarried>),
}

impl Open {
    /// What wasn't carried: nothing, for a session.
    pub fn not_carried(self) -> Vec<NotCarried> {
        match self {
            Open::Session(..) => Vec::new(),
            Open::Imported(not_carried) => not_carried,
        }
    }
}

/// Why a project file didn't open, or a session didn't save or import.
#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    #[error(transparent)]
    Session(#[from] SessionError),
    #[error("reading {path}: {why}")]
    Read { path: String, why: std::io::Error },
    #[error("{path} isn't a project description: {why}")]
    NotAProject { path: String, why: serde_json::Error },
    #[error("{path} isn't {called} this reads: {why}")]
    NotImported { path: String, called: &'static str, why: String },
    #[error(transparent)]
    Refused(#[from] ProjectError),
    /// A song old Studio saved: opened only by importing it, a choice.
    #[error(
        "{path} is a song old Studio saved ({format}): import it into a new session folder with `project_file.import_old_session` (`{{\"from\": \"{path}\", \"to\": <new folder>}}`); the old song is left as it is"
    )]
    OldSession { path: String, format: String },
    #[error("importing {path}: {why}")]
    OldSessionUnread { path: String, why: String },
    #[error("importing the show recorded in {path}: {why}")]
    ShowUnread { path: String, why: String },
    /// Another program's project, in an app that doesn't import them (no
    /// import part registered: `project-import`).
    #[error("{path} is {called}, and this app doesn't import them")]
    NoImport { path: String, called: &'static str },
    /// Importing a song into its own folder moves the old files into its
    /// `Backups/` first; that move failed (or one was there already).
    #[error("keeping the old song's {path} in Backups/: {why}")]
    KeepingOld { path: String, why: std::io::Error },
    /// The song open is only in memory and has edits: left, they'd be gone.
    #[error(transparent)]
    Unkept(#[from] Unkept),
}

/// Refuse a `.session` that isn't its folder's song: opening it would open
/// that song ([`session_history::refuse_in_another_songs_folder`]). Asked by
/// a launch before it claims the folder, or joins whoever has it open.
///
/// # Errors
///
/// [`SessionError::InAnotherSongsFolder`], as [`OpenError::Session`].
pub fn refuse_in_another_songs_folder(path: &Path) -> Result<(), OpenError> {
    Ok(session_history::refuse_in_another_songs_folder(path)?)
}

/// The song whose folder `path` is in, when it's not `path` itself: what
/// [`refuse_in_another_songs_folder`] refuses, to be asked about.
pub fn song_it_is_beside(path: &Path) -> Option<String> {
    match session_history::refuse_in_another_songs_folder(path) {
        Err(session_history::SessionError::InAnotherSongsFolder { song, .. }) => Some(song),
        Err(_) | Ok(()) => None,
    }
}

/// Whether `path` is a folder a song is in, not another program's project
/// that is a folder (a Logic project).
pub fn is_session_folder(path: &Path) -> bool {
    path.is_dir() && ImportSource::at(path).is_none()
}

/// Every action there is, as the command line and MCP list them: its
/// name, its effect, the permission it needs, and the schema of what it
/// takes (its contract's variant).
/// A device's part in its session (`session-host`): a window's for its
/// person, the engine's for no one. Named here, the one assembly that names
/// it.
pub type SessionHost = session_host::Host;

/// The person a window's session host is.
pub type Me = session_host::Me;

/// A window's session host: `me` on the copy `shared` (its author's peer
/// on the carrier), sharing and connecting over `network`.
pub fn window_host(shared: SharedDocumentRef, me: Me, now_ms: f64, network: Arc<dyn carrier::Network>) -> SessionHost {
    let peer = me.author.peer();
    session_host::Host::new(shared, peer, Some(me), now_ms).with_network(network)
}

impl Engine {
    /// A song old Studio saved at `path`, refused: opening one is importing
    /// it. (An app with no import part doesn't know one when it sees it.)
    pub(crate) fn refuse_old(&self, path: &Path) -> Result<(), OpenError> {
        match self.old_song(path) {
            Some(found) => Err(OpenError::OldSession {
                path: path.display().to_string(),
                format: found.format,
            }),
            None => Ok(()),
        }
    }

    /// Whether the song at `path` can be opened as the song open.
    ///
    /// # Errors
    ///
    /// It's one old Studio saved, to be imported; it's in another song's folder.
    pub fn may_open(&self, path: &str) -> Result<(), project_file::ProjectFileError> {
        use project_file::ProjectFileError;
        if self.old_song(Path::new(path)).is_some() {
            return Err(self.old_song_refused(path));
        }
        session_history::refuse_in_another_songs_folder(Path::new(path)).map_err(|why| match why {
            session_history::SessionError::InAnotherSongsFolder { path, song } => ProjectFileError::InAnotherSongsFolder { path, song },
            why => ProjectFileError::Disk {
                path: path.to_owned(),
                why: why.to_string(),
            },
        })
    }

    fn old_song_refused(&self, path: &str) -> project_file::ProjectFileError {
        project_file::ProjectFileError::OldSession {
            path: path.to_owned(),
            format: self.old_song(Path::new(path)).map(|found| found.format).unwrap_or_default(),
        }
    }

    /// The song old Studio saved at `path`, if it is one and this app imports them.
    pub(crate) fn old_song(&self, path: &Path) -> Option<project_import::OldSong> {
        self.importing()?.find_old(path)
    }

    /// Give the engine REAPER projects and old Studio's songs, read and
    /// written: what the app's assembly gives (`studio_assembly::import`). Until then
    /// they aren't recognised, and `project_export.*` and
    /// `project_file.import_old_session` are refused by name.
    pub fn register_import(&self, importing: Arc<dyn project_import::Importing>) {
        *self.importing.write().unwrap_or_else(PoisonError::into_inner) = Some(importing);
    }

    /// The import part, when the app registered it.
    pub(crate) fn importing(&self) -> Option<Arc<dyn project_import::Importing>> {
        self.importing.read().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

/// An `open` that can't happen is the project's refusal.
impl From<OpenError> for EngineError {
    fn from(why: OpenError) -> EngineError {
        match why {
            OpenError::Refused(refused) => EngineError::Project(refused),
            other => EngineError::Project(ProjectError::Project(ProjectRefusal::Unreadable { why: other.to_string() })),
        }
    }
}

/// A song brought from the folder it was opened in into one of its own.
pub(crate) struct Brought {
    document: u64,
    from: std::path::PathBuf,
    /// The song as last looked at.
    seen: Option<sync::Version>,
    /// Media named beside the song that's left as it's named: it's there,
    /// or isn't where the song came from either.
    here: HashSet<String>,
}

/// What names each source of `state`'s items and their takes that `at`
/// finds a place for by its whole path there: one that isn't there now (its
/// disk is away) too, or it would be looked for in the new folder ever after.
fn whole_paths(state: &ProjectState, at: impl Fn(&str) -> Option<std::path::PathBuf>) -> Vec<project::ProjectAction> {
    let whole = |source: &str| {
        at(source)
            .filter(|_| !source.is_empty())
            .map(|path| path.to_string_lossy().into_owned())
    };
    audio_item::sources_changed(state.items.all(), whole)
        .into_iter()
        .map(Into::into)
        .collect()
}

impl OpenError {
    /// A refused file can have an older, readable history. Only a copy may
    /// use it. Called on the opening thread while the folder is held.
    pub fn refused_song(&self, path: &Path) -> Option<(&'static str, Option<ProjectState>)> {
        use session_history::ReadFailure;
        let Self::Session(why) = self else { return None };
        let reason = match why.read_failure()? {
            ReadFailure::Newer => "This song needs a newer version of Session.",
            ReadFailure::Damaged => "Session couldn’t read part of this song.",
            ReadFailure::Drive => return None,
        };
        Some((reason, SessionHistory::readable_history(path)))
    }
}
