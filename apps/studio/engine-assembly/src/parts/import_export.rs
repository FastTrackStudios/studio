//! Import and export: old Studio sessions and text imported, the song written as a REAPER project.
//!
//! Part of [`Engine`]: moved out of `lib.rs` as it was (see the crate's
//! README for what goes where).

#[allow(unused_imports)]
use crate::*;
#[allow(unused_imports)]
use account::Accounts as _;
#[allow(unused_imports)]
use room::RoomStore as _;
#[allow(unused_imports)]
use session::SessionHost as _;
#[allow(unused_imports)]
use set_playback::SetPlayback as _;

impl Engine {
    /// [`run`](Self::run)'s import export actions (its arms, as they were).
    pub(crate) fn run_import_export(
        &self,
        action: &actions::Action,
        _request: Asked,
    ) -> Result<Option<serde_json::Value>, actions::Refusal> {
        use actions::{Action, Refusal};
        let answer = |value: Result<serde_json::Value, serde_json::Error>| Some(value.expect("our own values serialize"));
        match action {
            // The song as a REAPER project, beside its own file.
            Action::ProjectExport(project_export::ExportAction::ExportProject { request }) => {
                let Some(importing) = self.importing() else {
                    return Err(engine_part::not_in_this_app(action, project_import::IMPORT));
                };
                self.export_project(importing.as_ref(), request)
                    .map(|exported| answer(serde_json::to_value(exported)))
                    .map_err(Refusal::ProjectExport)
            }
            _ => unreachable!("routed here by `run`"),
        }
    }

    /// The song's title: its session folder's name, or none yet.
    /// Write the song as `request` asks (a REAPER project) beside its
    /// session's text file, or beside the REAPER project it was opened from
    /// while it has none, so its media paths still find the audio; what the
    /// file can't hold is said in the answer (`project-to-rpp`).
    pub(crate) fn export_project(
        &self,
        importing: &dyn project_import::Importing,
        request: &project_export::ExportRequest,
    ) -> Result<project_export::Exported, project_export::ExportError> {
        let imported = self
            .imported_from()
            .filter(|file| file.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("rpp")));
        let opened_from = self.session.text_file().or(imported);
        let name = opened_from
            .as_ref()
            .and_then(|file| file.file_name())
            .map(|name| name.to_string_lossy().into_owned());
        let title = match self.song_title() {
            title if !title.is_empty() => title,
            _ => opened_from
                .as_ref()
                .and_then(|file| file.file_stem())
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_default(),
        };
        let file = project_export::file_name(request, &title, name.as_deref())?;
        let folder = opened_from
            .as_deref()
            .and_then(Path::parent)
            .ok_or(project_export::ExportError::NoFile)?;
        let state = self.project.state();
        let written = importing.write_reaper(&state);
        let path = folder.join(&file);
        let unwritable = |why: std::io::Error| project_export::ExportError::Unwritable { why: why.to_string() };
        // An export is written again over itself; any other project there is somebody's.
        let ours = request.name.is_none();
        // One that REAPER saved since has somebody's work in it: kept beside. Its first line says who wrote it.
        let written_by = written.text.lines().next().unwrap_or_default();
        if ours && path.exists() && !std::fs::read(&path).map_err(unwritable)?.starts_with(written_by.as_bytes()) {
            let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let aside = (1..)
                .map(|n| folder.join(format!("{stem} changed in REAPER {n}.RPP")))
                .find(|aside| !aside.exists())
                .expect("a free name");
            std::fs::rename(&path, aside).map_err(unwritable)?;
        }
        let mut into = std::fs::OpenOptions::new()
            .write(true)
            .create(ours)
            .truncate(ours)
            .create_new(!ours)
            .open(&path)
            .map_err(|why| match why.kind() {
                std::io::ErrorKind::AlreadyExists => project_export::ExportError::FileExists { file: file.clone() },
                _ => unwritable(why),
            })?;
        std::io::Write::write_all(&mut into, written.text.as_bytes()).map_err(unwritable)?;
        Ok(project_export::Exported {
            file: path.display().to_string(),
            tracks: u32::try_from(state.tracks.len()).unwrap_or(u32::MAX),
            chained: Vec::new(),
            not_written: written.not_written,
        })
    }

    /// The song's title: its session folder's name (empty with none).
    pub fn song_title(&self) -> String {
        self.session_folder()
            .and_then(|folder| folder.file_name().map(|name| name.to_string_lossy().into_owned()))
            .unwrap_or_default()
    }

    /// Import the song old Studio saved at `from` (its song folder, a file
    /// in it, or its Styx folder) into a new session at `to`: made there,
    /// built from it as one step (one undo takes it back to empty), and
    /// saved. The old song is only read, and left as it was. Refused, before
    /// anything is written, when `from` isn't an old song or `to` holds a
    /// session already. Gives what it came to, and what it holds that the
    /// project can't yet. Imported into its own folder (`to` is the song
    /// folder), the old files move into the folder's `Backups/` first, so
    /// the song is converted where it is and its media paths stay as they
    /// were. The song open is left first, as for any other.
    pub fn import_old_session(&self, from: &Path, to: &Path) -> Result<project_file::ImportReport, OpenError> {
        let unread = |why: String| OpenError::OldSessionUnread {
            path: from.display().to_string(),
            why,
        };
        let importing = self
            .importing()
            .ok_or_else(|| unread("this app doesn't import old Studio's songs".into()))?;
        let opened = importing.import_old(from, to).map_err(unread)?;
        // All of it goes in, or nothing is moved.
        project::ProjectState::default().apply_all(&opened.actions)?;
        self.leave_song()?;
        if same_folder(from, to) {
            keep_old_in_backups(importing.as_ref(), to)?;
        }
        {
            // A recording just stopping is put in its song first.
            let _step = self.recording_step();
            self.session.create(to)?;
        }
        self.media_in(to);
        let actions = opened.actions.len();
        if actions > 0 {
            self.project.execute_all(opened.actions)?;
        }
        let file = self.save()?;
        let not_carried = opened
            .not_carried
            .iter()
            .map(|entry| project_file::NotCarriedNote {
                place: entry.place.as_str().unwrap_or_default().to_owned(),
                what: entry
                    .what
                    .get("what")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned)
                    .unwrap_or_default(),
                said: entry.said.clone(),
            })
            .collect();
        Ok(project_file::ImportReport {
            format: opened.format,
            title: opened.title,
            folder: to.display().to_string(),
            file: file.display().to_string(),
            actions: u32::try_from(actions).unwrap_or(u32::MAX),
            not_carried,
        })
    }

    /// Import session text from `file`: what differs from the project now,
    /// as one undo step. Gives how many actions it took.
    pub fn import(&self, file: &Path) -> Result<usize, OpenError> {
        Ok(self.session.import(file)?)
    }
}

/// Whether `a` and `b` are the same folder.
fn same_folder(a: &Path, b: &Path) -> bool {
    let folder = |path: &Path| {
        let path = if path.is_file() { path.parent().unwrap_or(path) } else { path };
        std::fs::canonicalize(path).ok()
    };
    folder(a).is_some_and(|a| Some(a) == folder(b))
}

/// Move the old song in `folder` (its store and the files SQLite keeps
/// beside it, the old pair's session file, a Styx folder) into
/// `folder/Backups/`. Refused before anything moves when one is there
/// already.
fn keep_old_in_backups(importing: &dyn project_import::Importing, folder: &Path) -> Result<(), OpenError> {
    let failed = |path: &Path| {
        let path = path.display().to_string();
        move |why| OpenError::KeepingOld { path, why }
    };
    let found = importing.find_old(folder).ok_or_else(|| OpenError::OldSession {
        path: folder.display().to_string(),
        format: "none found".into(),
    })?;
    let named: Vec<String> = found
        .files
        .iter()
        .filter_map(|path| path.file_name().map(|name| name.to_string_lossy().into_owned()))
        .collect();
    let entries = std::fs::read_dir(folder).map_err(failed(folder))?;
    let old: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            named
                .iter()
                .any(|kept| name == *kept || (path.is_file() && name.starts_with(kept.as_str())))
        })
        .collect();
    let backups = folder.join("Backups");
    if let Some(taken) = old
        .iter()
        .filter_map(|path| path.file_name())
        .map(|name| backups.join(name))
        .find(|to| to.exists())
    {
        return Err(failed(&taken)(std::io::Error::from(std::io::ErrorKind::AlreadyExists)));
    }
    std::fs::create_dir_all(&backups).map_err(failed(&backups))?;
    for path in &old {
        let to = backups.join(path.file_name().unwrap_or_default());
        std::fs::rename(path, &to).map_err(failed(path))?;
    }
    Ok(())
}
