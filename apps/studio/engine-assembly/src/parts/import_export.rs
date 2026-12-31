//! Import and export: old Studio sessions and text imported, the song written as a REAPER project
//! or a DAWproject.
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

/// What the song at `path` is called: its file's name, whatever its session
/// folder is called ([`launcher_home::session_title`]).
#[must_use]
pub fn song_name(path: &Path) -> String {
    if path.is_dir() {
        return launcher_home::session_title(&launcher_home::files::Disk, path);
    }
    path.file_stem()
        .map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned())
}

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
            // The song as another program's project, beside its own file.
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
    /// Write the song as `request` asks (a REAPER project, a DAWproject) beside its
    /// session's text file, or beside the REAPER project it was opened from
    /// while it has none, so its media paths still find the audio; what the
    /// file can't hold is said in the answer. Given no
    /// name, it goes over the last export while that is as we left it, and
    /// otherwise (changed in the other program, somebody else's) by the next free name.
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
        let state = self.as_exported();
        let unwritable = |why: std::io::Error| project_export::ExportError::Unwritable { why: why.to_string() };
        let written = match request.format {
            project_export::ExportFormat::Reaper => importing.write_reaper(&state),
            project_export::ExportFormat::Dawproject => importing
                .write_dawproject(&state, folder)
                .map_err(|why| project_export::ExportError::Unwritable { why })?,
        };
        let again = request.name.is_none();
        let numbered = (2..).take_while(|_| again).filter_map(|n: u32| {
            let request = project_export::ExportRequest {
                name: Some(format!("{} {n}", project_export::default_name(&title))),
                ..request.clone()
            };
            // The one the song was opened from is refused: passed over.
            project_export::file_name(&request, &title, name.as_deref()).ok()
        });
        let partial = write_beside(&folder.join(&file), &written.bytes).map_err(unwritable)?;
        let names = std::iter::once(file.clone()).chain(numbered);
        let placed = place_export(&partial, &written.bytes, folder, names, again);
        if !matches!(placed, Ok(Some(_))) {
            let _ = std::fs::remove_file(&partial);
        }
        let path = placed
            .map_err(unwritable)?
            .ok_or(project_export::ExportError::FileExists { file })?;
        if again && let Err(why) = std::fs::write(hidden_beside(&path, EXPORTED), said_of(&written.bytes)) {
            tracing::warn!(%why, file = %path.display(), "the export isn't known as ours: the next one goes beside it");
        }
        Ok(project_export::Exported {
            file: path.display().to_string(),
            tracks: u32::try_from(state.tracks.len()).unwrap_or(u32::MAX),
            chained: Vec::new(),
            not_written: written.not_written,
        })
    }

    /// The project as an export writes it. A hosted plug-in's parameters
    /// turned here are in the state its instance gives now, which is all
    /// another program can load; one with no instance keeps them apart, and
    /// is listed. A script's slider automated here gets the slider's own
    /// range, which only the script knows.
    fn as_exported(&self) -> project::ProjectState {
        use automation::{ParameterRange, Target};
        use base64::Engine as _;
        let mut state = self.project.state();
        let turned = |block: &signal::Block| {
            matches!(block.kind, signal::BlockKind::Plugin(_))
                && block.params.keys().any(|key| project_graph::effects::numbered(key).is_some())
        };
        let any_turned = |owned: &effect_chains::OwnedChain| owned.chain.lanes.iter().flat_map(|lane| &lane.blocks).any(turned);
        if state.effects.chains().iter().any(any_turned) {
            let states: BTreeMap<String, plugin_host::State> = {
                let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
                let blocks = mix.plugin_states().into_iter().filter_map(|(effect, state)| match effect {
                    Effect::Block(id) => Some((id.to_string(), state)),
                    Effect::Chain(_) => None,
                });
                blocks.collect()
            };
            let mut chains = state.effects.chains().to_vec();
            for block in chains
                .iter_mut()
                .flat_map(|owned| &mut owned.chain.lanes)
                .flat_map(|lane| &mut lane.blocks)
            {
                if let Some(now) = states.get(&block.id).filter(|_| turned(block)) {
                    block.state = Some(base64::engine::general_purpose::STANDARD.encode(&now.0));
                    block.params.retain(|key, _| project_graph::effects::numbered(key).is_none());
                }
            }
            state.effects = effect_chains::EffectChains::from_parts(chains, |_| true);
        }
        let unranged = state.automation.envelopes().iter().filter(|envelope| envelope.range.is_none());
        let sliders: Vec<_> = unranged
            .filter_map(|envelope| {
                let Target::Parameter { slot, index } = Target::from_address(&envelope.target)? else {
                    return None;
                };
                let (.., block) = state.effects.block(slot.0)?;
                if block.kind.processor().format != plugin_host::Format::Js {
                    return None;
                }
                let slider = self
                    .hosted_parameters(slot.0)?
                    .into_iter()
                    .find(|slider| slider.id == parameters::ParameterId::Number(index))?;
                Some(automation::Envelope {
                    range: Some(ParameterRange {
                        minimum: slider.min,
                        maximum: slider.max,
                        default: slider.default,
                    }),
                    ..envelope.clone()
                })
            })
            .collect();
        for envelope in sliders {
            state.automation.put(envelope);
        }
        state
    }

    /// What the plug-in running as block `block` says its parameters are.
    fn hosted_parameters(&self, block: u64) -> Option<Vec<parameters::Parameter>> {
        let (host, instance) = {
            let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
            let instance = mix.effects.get(&Effect::Block(block))?.instance?;
            (Arc::clone(&mix.hosting.as_ref()?.host), instance)
        };
        host.parameters(instance).ok()
    }

    /// The song's title, by its session folder ([`crate::song_name`]; empty
    /// with none).
    pub fn song_title(&self) -> String {
        self.session_folder().map_or_else(String::new, |folder| crate::song_name(&folder))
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
    /// were. The song open is left first, as for any other. With
    /// `copy_media` the files it plays are copied into `to`, and played
    /// from there.
    pub fn import_old_session(&self, from: &Path, to: &Path, copy_media: bool) -> Result<project_file::ImportReport, OpenError> {
        let unread = |why: String| OpenError::OldSessionUnread {
            path: from.display().to_string(),
            why,
        };
        let importing = self
            .importing()
            .ok_or_else(|| unread("this app doesn't import old Studio's songs".into()))?;
        let opened = importing.import_old(from, to).map_err(unread)?;
        // All of it goes in, or nothing is moved.
        let song = project::ProjectState::default().apply_all(&opened.actions)?;
        self.leave_song()?;
        if same_folder(from, to) {
            keep_old_in_backups(importing.as_ref(), to)?;
        }
        let actions = opened.actions.len();
        let mut copied = MediaCopied::default();
        // Into the new song's folder, which is there once it's made.
        let file = self.new_song_of(to, || {
            if copy_media {
                copied = copy_media_in(&song, from, to);
            }
            let mut steps = opened.actions;
            steps.extend(crate::parts::media_finding::relinked(&song, &copied.here));
            steps
        })?;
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
            media_copied: copied.here.into_iter().map(|file| file.to).collect(),
            media_not_copied: copied.not_copied,
        })
    }

    /// A new song at `to` in place of the one left, made by `steps` (asked
    /// for once its folder is there) as one and saved. Gives its file.
    pub(crate) fn new_song_of(&self, to: &Path, steps: impl FnOnce() -> Vec<ProjectAction>) -> Result<PathBuf, OpenError> {
        {
            // A recording just stopping is put in its song first.
            let _step = self.recording_step();
            self.comes_in_place(true, false, None);
            self.session.create(to).inspect_err(|_| self.in_place.is_not())?;
        }
        self.song_transport.opened();
        self.media_in(to);
        let steps = steps();
        if !steps.is_empty() {
            self.project.execute_all(steps)?;
        }
        self.save()
    }

    /// Import session text from `file`: what differs from the project now,
    /// as one undo step. Gives how many actions it took.
    pub fn import(&self, file: &Path) -> Result<usize, OpenError> {
        Ok(self.session.import(file)?)
    }
}

/// What [`copy_media_in`] did.
#[derive(Default)]
struct MediaCopied {
    /// Each file, as the song named it and as it names it now.
    here: Vec<media_finding::Found>,
    not_copied: Vec<project_file::NotCopied>,
}

/// Copy the media `song` plays into its new folder `to`: what was in the
/// old song's folder (`from`, or the folder it's in) at the same place, the
/// rest in `Media/`. What's in `to` already is played as it is, and nothing
/// there is written over.
fn copy_media_in(song: &ProjectState, from: &Path, to: &Path) -> MediaCopied {
    let whole = |path: &Path| std::fs::canonicalize(path).ok();
    // A Styx folder is a folder in the song's, as the other layouts' files are.
    let in_song = from.is_file() || from.extension().is_some_and(|extension| extension == "session");
    let home = whole(if in_song { from.parent().unwrap_or(from) } else { from });
    let new = whole(to).unwrap_or_else(|| to.to_path_buf());
    let sources: std::collections::BTreeSet<&str> = audio_item::sources(song.items.all()).filter(|source| !source.is_empty()).collect();
    let mut done = MediaCopied::default();
    for source in sources {
        let file = match std::fs::canonicalize(to.join(source)) {
            Ok(file) => file,
            Err(why) => {
                done.not_copied.push(project_file::NotCopied {
                    path: source.to_owned(),
                    why: why.to_string(),
                });
                continue;
            }
        };
        if file.starts_with(&new) {
            continue;
        }
        let place = home
            .as_ref()
            .and_then(|home| file.strip_prefix(home).ok())
            .map_or_else(|| Path::new("Media").join(file.file_name().unwrap_or_default()), Path::to_path_buf);
        match copy_beside(&file, &new, &place) {
            Ok(place) => done.here.push(media_finding::Found {
                from: source.to_owned(),
                to: place.to_string_lossy().replace('\\', "/"),
            }),
            Err(why) => done.not_copied.push(project_file::NotCopied {
                path: source.to_owned(),
                why: why.to_string(),
            }),
        }
    }
    done
}

/// Copy `file` to `place` in `folder`, or to the first `name 2`, `name 3`…
/// that's free there. Whole, or not there at all.
fn copy_beside(file: &Path, folder: &Path, place: &Path) -> std::io::Result<PathBuf> {
    let stem = place.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let extension = place
        .extension()
        .map(|extension| format!(".{}", extension.to_string_lossy()))
        .unwrap_or_default();
    let place = std::iter::once(place.to_path_buf())
        .chain((2..1_000).map(|n| place.with_file_name(format!("{stem} {n}{extension}"))))
        .find(|place| !folder.join(place).exists())
        .ok_or(std::io::ErrorKind::AlreadyExists)?;
    let into = folder.join(&place);
    std::fs::create_dir_all(into.parent().unwrap_or(folder))?;
    let partial = hidden_beside(&into, "partial");
    std::fs::copy(file, &partial)
        .and_then(|_| std::fs::rename(&partial, &into))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&partial);
        })?;
    Ok(place)
}

/// The hidden file beside an export that says what we last wrote in it, as
/// its hash: `.Song (Studio).RPP.exported`.
const EXPORTED: &str = "exported";

/// What an export is known by: its text's hash, or that of its bytes as
/// base64 when it isn't text (a DAWproject is an archive).
fn said_of(bytes: &[u8]) -> String {
    use base64::Engine as _;
    match std::str::from_utf8(bytes) {
        Ok(text) => session_history::hash_of(text),
        Err(_) => session_history::hash_of(&base64::engine::general_purpose::STANDARD.encode(bytes)),
    }
}

/// The hidden file beside `path` for our own use, called after it.
fn hidden_beside(path: &Path, what: &str) -> PathBuf {
    let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    path.with_file_name(format!(".{name}.{what}"))
}

/// `bytes` whole on the disk beside `path`, to be moved there: a full disk
/// leaves what's at `path` as it is.
fn write_beside(path: &Path, bytes: &[u8]) -> std::io::Result<PathBuf> {
    let partial = hidden_beside(path, "partial");
    std::fs::File::create(&partial)
        .and_then(|mut to| {
            std::io::Write::write_all(&mut to, bytes)?;
            to.sync_all()
        })
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&partial);
        })?;
    Ok(partial)
}

/// Move the export written at `partial` to the first of `names` in `folder`
/// that's free or, written `again`, that is still our last export. Gives
/// where it went; `None` when none of them would do.
fn place_export(
    partial: &Path,
    bytes: &[u8],
    folder: &Path,
    names: impl IntoIterator<Item = String>,
    again: bool,
) -> std::io::Result<Option<PathBuf>> {
    for name in names {
        let path = folder.join(name);
        // Taken by making it, so a file that appears meanwhile is never lost.
        let new = match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(_) => true,
            Err(why) if why.kind() == std::io::ErrorKind::AlreadyExists => false,
            Err(why) => return Err(why),
        };
        let ours = new || (again && is_our_last_export(&path, bytes));
        if !ours {
            continue;
        }
        if let Err(why) = std::fs::rename(partial, &path) {
            if new {
                let _ = std::fs::remove_file(&path);
            }
            return Err(why);
        }
        return Ok(Some(path));
    }
    Ok(None)
}

/// Whether the export at `path` is as we last wrote it, or says already what
/// `bytes` do. One we have no word on (an older Studio's) isn't.
fn is_our_last_export(path: &Path, bytes: &[u8]) -> bool {
    std::fs::read(path).is_ok_and(|there| {
        there == bytes || std::fs::read_to_string(hidden_beside(path, EXPORTED)).is_ok_and(|ours| ours.trim() == said_of(&there))
    })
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
