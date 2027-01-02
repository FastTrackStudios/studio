//! Songs that aren't open: read and edited by name while another plays.
//!
//! A request with a target song ([`Engine::run_on`]) runs on that song's
//! document alone (`SessionHistory::song`): its tracks, items, positions,
//! rates, markers, tempo and lighting, its own history (undo) and its own
//! files (save). No graph, no decoders, no plug-ins, nothing streamed: the
//! open song, the transport and an outside player followed never hear of
//! it. The copy is the one the setlist made ready for gapless when it did
//! (so a switch to it plays the edit), or the document alone read now and
//! kept in the same place: one copy of a song, however it's reached.
//!
//! A render or a listen of such a song (`listen.*`) loads what it needs
//! then, off the audio thread: a copy of the engine built from its document,
//! offline, as every render is, playing nothing live. What needs the live
//! engine (the transport, a live tap, recording, an edit worked out against
//! its media) is refused with the reason.
//!
//! Part of [`Engine`] (see the crate's README for what goes where).

#[allow(unused_imports)]
use crate::*;

use crate::parts::project::{document_actions, engine_action_of};
use actions::{Action, ActionError, Refusal, read::ReadAction};

/// The song a target names, found: its folder, and whether it's the one open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundSong {
    pub folder: PathBuf,
    pub open: bool,
}

fn not_found(song: &str, why: impl Into<String>) -> Refusal {
    Refusal::Action(ActionError::BadArguments {
        name: "song".into(),
        why: format!("{song:?}: {}", why.into()),
    })
}

/// Why `action` doesn't run on a song that isn't open.
fn needs_the_song_open(action: &Action, song: &Path) -> Refusal {
    Refusal::Action(ActionError::BadArguments {
        name: action.name().to_string(),
        why: format!(
            "{} isn't open: its document is loaded (its items, tracks, markers, tempo and lighting, its history and its files), and renders \
             and listens play a copy of it offline, but {} needs the live engine (the transport, a live tap, recording, or an edit worked \
             out against its media). Open the song to run it, or run it without a target song",
            song.file_name()
                .map_or_else(|| song.display().to_string(), |name| name.to_string_lossy().into_owned()),
            action.name()
        ),
    })
}

/// The same folder, as the disk names it.
pub(crate) fn same(a: &Path, b: &Path) -> bool {
    a == b || a.canonicalize().ok().zip(b.canonicalize().ok()).is_some_and(|(a, b)| a == b)
}

/// `title` as a person would say it: cased and spaced any way, with
/// typographic quotes as plain ones.
fn plain(title: &str) -> String {
    title
        .trim()
        .to_lowercase()
        .replace(['\u{2019}', '\u{2018}'], "'")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

impl Engine {
    /// The song `song` names: a session folder (or the `.session` file in
    /// one); a setlist entry's id; or a title, as a setlist's entry or its
    /// song folder calls it. The setlist being played is looked in first,
    /// then every other.
    pub fn find_song(&self, song: &str) -> Result<FoundSong, Refusal> {
        let target = |folder: PathBuf| {
            let open = self.session.folder().is_some_and(|open| same(&open, &folder));
            FoundSong { folder, open }
        };
        let path = Path::new(song.trim());
        if path.is_dir() {
            return Ok(target(path.to_path_buf()));
        }
        if path.is_file() && path.extension().is_some_and(|extension| extension == session_history::EXTENSION) {
            return Ok(target(path.parent().unwrap_or(Path::new(".")).to_path_buf()));
        }
        let store = self
            .setlist_store()
            .ok_or_else(|| not_found(song, "no songs or setlists are open to find it in: name its session folder"))?;
        let playing = self
            .performer()
            .and_then(|performer| performer.performance())
            .map(|performance| performance.setlist);
        let mut setlists: Vec<setlist::SetlistId> = store.setlists().setlists().map(|setlist| setlist.id.clone()).collect();
        if let Some(playing) = &playing {
            setlists.retain(|id| id != playing);
            setlists.insert(0, playing.clone());
        }
        let wanted = plain(song);
        let entry: Option<u64> = song.trim().trim_start_matches('#').parse().ok();
        let mut not_here = None;
        for id in setlists {
            let Ok(resolved) = store.resolve(id) else { continue };
            for (each, availability) in resolved.setlist.entries.iter().zip(&resolved.availability) {
                let setlist::Piece::Song { title, .. } = &each.piece else {
                    continue;
                };
                let folder = match availability {
                    setlist::Availability::Here { folder, .. } => Some(PathBuf::from(folder)),
                    _ => None,
                };
                let named = plain(title) == wanted
                    || folder
                        .as_deref()
                        .and_then(Path::file_name)
                        .is_some_and(|name| plain(&name.to_string_lossy()) == wanted);
                if !(named || entry == Some(each.id.0)) {
                    continue;
                }
                match folder {
                    Some(folder) => return Ok(target(folder)),
                    None => not_here = Some(title.clone()),
                }
            }
        }
        Err(match not_here {
            Some(title) => not_found(song, format!("{title} is in a setlist, but its session isn't on this machine")),
            None => not_found(
                song,
                "no setlist entry has that title or id: name the song as a setlist entry calls it, its entry's id, or its session folder",
            ),
        })
    }

    /// Run `request` on the song `song` names ([`find_song`](Self::find_song)):
    /// the open one as [`run`](Self::run) does; any other on its document
    /// alone (the module's docs), leaving the open song, the transport and
    /// an outside player as they are.
    pub fn run_on(&self, song: &str, request: actions::Request) -> Result<Option<serde_json::Value>, Refusal> {
        // A track's MIDI device by its number: this computer's, whichever
        // song it's for (as `run` keeps it).
        let request = actions::Request {
            action: self.name_ports(request.action),
            ..request
        };
        if let Some(why) = self.locked(&request.action) {
            return Err(why);
        }
        self.wait_its_turn(&request.action)?;
        // The effect library is the app's, the same whichever song is
        // open: a song's document alone has none.
        if matches!(request.action, Action::EffectLibrary(_)) {
            return self.run(request);
        }
        // A bounce finds its songs itself: this one, unless it names others.
        if let Action::Listen(render::ListenAction::StartBounce(asked)) = &request.action {
            let mut asked = asked.clone();
            if asked.songs == render::BounceSongs::Open {
                asked.songs = render::BounceSongs::Named(vec![song.into()]);
            }
            return self.run(actions::Request {
                action: Action::Listen(render::ListenAction::StartBounce(asked)),
                ..request
            });
        }
        if matches!(request.action, Action::Listen(render::ListenAction::ReadBounce { .. })) {
            return self.run(request);
        }
        let target = self.find_song(song)?;
        if target.open {
            return self.run_from_outside(request);
        }
        let opened = self.session.song(&target.folder).map_err(|why| not_found(song, why.to_string()))?;
        match opened {
            // The work going on is the engine's, whichever song it's for.
            Some(_) if matches!(request.action, Action::Jobs(_)) => self.run(request),
            Some(doc) => match &request.action {
                Action::Listen(listen) => {
                    crate::parts::render::beside_the_sound(|| self.listen_on_song(&doc, &target.folder, listen.clone()))
                }
                Action::Preview(asked) => {
                    let preview = self.preview(doc.state(), None, asked);
                    Ok(Some(serde_json::to_value(preview).expect("our own values serialize")))
                }
                // From outside the app, as every request on a song by name.
                action @ Action::Effects(_) => {
                    self.check_effects(&doc.state().effects, action)?;
                    run_document(&self.parts(), &doc, &target.folder, request)
                }
                _ => run_document(&self.parts(), &doc, &target.folder, request),
            },
            // Opened here while it was looked for.
            None => self.run_from_outside(request),
        }
    }

    /// A render or a listen of the song in `folder`, not open: played
    /// offline through a copy of the engine built from its document (as
    /// every render is, `mixdown`), its media found from its folder, its
    /// plug-ins from what its project holds (never the open song's). Made
    /// when first asked and kept while that document is the song's.
    fn listen_on_song(
        &self,
        doc: &session_history::SessionHistory,
        folder: &Path,
        listen: render::ListenAction,
    ) -> Result<Option<serde_json::Value>, Refusal> {
        use render::ListenAction as A;
        let action = Action::Listen(listen.clone());
        if matches!(listen, A::OpenLiveTap { .. } | A::CloseLiveTap { .. } | A::ReadLiveTaps(_)) {
            return Err(needs_the_song_open(&action, folder));
        }
        if render_engine::waiting(&action.name().to_string()).is_some() {
            return Err(Refusal::Action(ActionError::NotServed {
                name: action.name().to_string(),
            }));
        }
        if let Some(answer) = self.listen_to_trial(&self.song_mixdown(doc, folder), &listen) {
            return answer.map(Some).map_err(Refusal::Listen);
        }
        let listening = {
            let mut songs = self.song_listening.lock().unwrap_or_else(PoisonError::into_inner);
            songs.retain(|_, (held, _)| held.folder().is_some());
            match songs.get(folder).filter(|(held, _)| held.document() == doc.document()) {
                Some((_, listening)) => listening.clone(),
                None => {
                    let mixdown = self.song_mixdown(doc, folder);
                    let listening: render::ListeningRef = Arc::new(Traced(
                        render_engine::RenderEngine::new(Arc::new(mixdown)).with_jobs(self.jobs.clone()),
                    ));
                    songs.insert(folder.to_path_buf(), (doc.clone(), listening.clone()));
                    listening
                }
            }
        };
        crate::parts::render::listen_with(&listening, listen)
            .map(Some)
            .map_err(Refusal::Listen)
    }

    /// What the song in `folder`, not open, is rendered through: its
    /// document `doc` alone, its media from its folder, its plug-ins from
    /// what its project holds.
    pub(crate) fn song_mixdown(&self, doc: &session_history::SessionHistory, folder: &Path) -> mixdown::EngineMixdown {
        mixdown::EngineMixdown {
            device_busy: self.mixdown.device_busy.clone(),
            alerts: self.mixdown.alerts.clone(),
            mix: Arc::clone(&self.mix),
            slept: Arc::default(),
            project: Arc::new(Traced(doc.clone())),
            session: doc.clone(),
            media_folder: Arc::new(Mutex::new(folder.display().to_string())),
            config: self.config,
            live: false,
        }
    }

    /// The songs opened by a target while another is open: their folders.
    pub fn songs_edited(&self) -> Vec<PathBuf> {
        self.session.songs_edited()
    }
}

/// `request` on `doc`, the document of the song in `folder`, alone: what
/// reads or edits the document, its history and its files.
fn run_document(
    parts: &crate::parts::registered::Parts<'_>,
    doc: &session_history::SessionHistory,
    folder: &Path,
    request: actions::Request,
) -> Result<Option<serde_json::Value>, Refusal> {
    use history::HistoryStore as _;
    use project_file::ProjectFiles as _;
    let answer = |value: Result<serde_json::Value, serde_json::Error>| Ok(Some(value.expect("our own values serialize")));
    let by = history::By {
        person: request.by.person.0,
        device: request.by.device.0,
    };
    let action = request.action;
    match &action {
        // What needs the engine's state, sound or media: not here.
        Action::Transport(_)
        | Action::Recording(_)
        | Action::Edit(_)
        | Action::EffectSettings(_)
        | Action::MixCheck(_)
        | Action::EditRead(_)
        | Action::Arrange(_)
        | Action::ArrangeRead(_)
        | Action::CompAnalysis(_)
        | Action::Tuner(_)
        | Action::TuningRead(_) => Err(needs_the_song_open(&action, folder)),
        Action::Read(ReadAction::GetProject) => answer(serde_json::to_value(doc.state())),
        Action::Read(ReadAction::GetTracks) => answer(serde_json::to_value(doc.state().track_lines())),
        Action::Read(ReadAction::GetItems {
            tracks,
            from,
            to,
            limit,
            every_lane,
        }) => answer(serde_json::to_value(doc.state().items_between(
            tracks,
            *from,
            *to,
            *limit,
            *every_lane,
        ))),
        Action::Read(ReadAction::GetScore { item }) => crate::parts::score::score_of(&doc.state(), *item).map(Some),
        Action::Read(ReadAction::ListActions) => answer(Ok(catalog())),
        Action::MixRead(query) => {
            let state = doc.state();
            let mix = mix_snapshot::Mix {
                tracks: &state.tracks,
                mixer: &state.mixer,
                routing: &state.routing,
                effects: &state.effects,
            };
            let differences = query.answer(&state.mix_variants, &state.snapshots, mix).map_err(Refusal::MixRead)?;
            answer(serde_json::to_value(differences))
        }
        // Its own comments: nobody listening to it is waited for here.
        Action::Review(ask) => {
            let (id, actions) = super::review::said(ask, &doc.state())?;
            project::Project::execute_all(doc, actions).map_err(Refusal::from)?;
            Ok(super::review::done(&doc.state(), &id))
        }
        Action::ReviewRead(comment::ask::ReviewQuery::ListComments { done, brief }) => {
            answer(serde_json::to_value(mix_review::Review::of(&doc.state(), *done, *brief)))
        }
        Action::ProjectHistory(step) => {
            let revision = doc
                .apply(step.clone(), by, history::When(now_seconds()))
                .map_err(Refusal::ProjectHistory)?;
            answer(serde_json::to_value(revision))
        }
        Action::ProjectHistoryRead(query) => answer(serde_json::to_value(doc.answer(query.clone()))),
        // Its files: saved, checkpointed, backed up, a version gone back
        // to. Never another song opened in its place.
        Action::ProjectFile(
            project_file::ProjectFileAction::OpenSession { path: Some(_), .. }
            | project_file::ProjectFileAction::NewSession(_)
            | project_file::ProjectFileAction::OpenAsItsOwnSong { .. }
            | project_file::ProjectFileAction::CompareCopy { .. }
            | project_file::ProjectFileAction::MergeCopy { .. }
            | project_file::ProjectFileAction::ImportOldSession { .. }
            | project_file::ProjectFileAction::ImportShow { .. },
        ) => Err(needs_the_song_open(&action, folder)),
        Action::ProjectFile(file) => {
            let done = doc
                .run(file.clone(), project_file::When(now_seconds()))
                .map_err(Refusal::ProjectFile)?;
            answer(serde_json::to_value(done))
        }
        Action::ProjectFileRead(query) => answer(serde_json::to_value(doc.read(query.clone()))),
        other => {
            // An edit of the document: its own rule, as the open song's.
            let Some(engine_action) = engine_action_of(other) else {
                return Err(needs_the_song_open(other, folder));
            };
            doc.close_abandoned(history::When(now_seconds()));
            let state = doc.state();
            let report = other.project().and_then(|edit| super::project::edit_report(&state, &edit));
            let edits = document_actions(parts, &state, &engine_action).map_err(Refusal::from)?;
            let edits = super::project::with_following_edits(&state, edits);
            project::Project::execute_all(doc, edits).map_err(Refusal::from)?;
            let name = other.name().to_string();
            doc.record(history::NewStep {
                by,
                action: Some(name.clone()),
                label: name.clone(),
                kind: if name.starts_with("history.") {
                    history::ChangeKind::Undo
                } else {
                    history::ChangeKind::Song
                },
                when: history::When(now_seconds()),
                ..history::NewStep::default()
            });
            Ok(report)
        }
    }
}
