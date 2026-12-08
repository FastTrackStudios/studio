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
            Action::ProjectExport(project_export::ExportAction::ExportProject { request }) => self
                .export_project(request)
                .map(|exported| answer(serde_json::to_value(exported)))
                .map_err(Refusal::ProjectExport),
            _ => unreachable!("routed here by `run`"),
        }
    }

    /// The song's title: its session folder's name, or none yet.
    /// Write the song as `request` asks (a REAPER project) beside its
    /// session's text file, so its media paths still find the audio; what
    /// the file can't hold is said in the answer (`project-to-rpp`).
    pub(crate) fn export_project(
        &self,
        request: &project_export::ExportRequest,
    ) -> Result<project_export::Exported, project_export::ExportError> {
        let opened_from = self.session.text_file();
        let name = opened_from
            .as_ref()
            .and_then(|file| file.file_name())
            .map(|name| name.to_string_lossy().into_owned());
        let file = project_export::file_name(request, &self.song_title(), name.as_deref())?;
        let folder = self.session_folder().ok_or(project_export::ExportError::NoFile)?;
        let state = self.project.state();
        let written = project_to_rpp::write(&state);
        let path = folder.join(&file);
        std::fs::write(&path, &written.text).map_err(|why| project_export::ExportError::Unwritable { why: why.to_string() })?;
        Ok(project_export::Exported {
            file: path.display().to_string(),
            tracks: u32::try_from(state.tracks.len()).unwrap_or(u32::MAX),
            chained: Vec::new(),
            not_written: written.not_written.iter().map(ToString::to_string).collect(),
        })
    }

    pub(crate) fn song_title(&self) -> String {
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
    /// project can't yet.
    pub fn import_old_session(&self, from: &Path, to: &Path) -> Result<project_file::ImportReport, OpenError> {
        let opened = old_session::open(from, to).map_err(|why| OpenError::OldSessionUnread {
            path: from.display().to_string(),
            why,
        })?;
        self.session.create(to)?;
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
                place: entry.place.to_string(),
                what: serde_json::to_value(&entry.what)
                    .ok()
                    .and_then(|value| value.get("what")?.as_str().map(str::to_owned))
                    .unwrap_or_default(),
                said: entry.what.to_string(),
            })
            .collect();
        Ok(project_file::ImportReport {
            format: opened.format.name().to_owned(),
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
