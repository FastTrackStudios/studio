//! The project and its actions: an engine action run as one step, a batch, the change log, the song as the editors read it, and the dispatch of the document's, the editing engine's and the history's actions.
//!
//! Part of [`Engine`]: moved out of `lib.rs` as it was (see the crate's
//! README for what goes where).

#[allow(unused_imports)]
use crate::parts::registered::Parts;
use crate::*;
#[allow(unused_imports)]
use account::Accounts as _;
#[allow(unused_imports)]
use room::RoomStore as _;
#[allow(unused_imports)]
use session::SessionHost as _;
#[allow(unused_imports)]
use set_playback::SetPlayback as _;

/// How many revisions back a batch may have read the song and still be told
/// what changed since: older, it's refused.
const VERSIONS_KEPT: usize = 500;

impl Engine {
    /// [`run`](Self::run)'s project actions (its arms, as they were).
    pub(crate) fn run_project(&self, action: &actions::Action, request: Asked) -> Result<Option<serde_json::Value>, actions::Refusal> {
        use actions::{Action, Refusal, read::ReadAction};
        let answer = |value: Result<serde_json::Value, serde_json::Error>| Some(value.expect("our own values serialize"));
        match action {
            // A snapshot put back says what it has that the song no longer
            // does (gone, or its number another's now) and what the song has
            // that it hadn't, both left alone; one compared, the effects added
            // since, which it switched off. A track added beside one of its
            // name says what it's called. An effect's key left with nothing
            // to do is said too.
            Action::MixSnapshot(_)
            | Action::Track(track::TrackAction::AddTrack { .. } | track::TrackAction::RemoveTrack { .. })
            | Action::Routing(_)
            | Action::Effects(_) => {
                let project = action.project().expect("each of these is a project action");
                let report = edit_report(&self.project.state(), &project);
                self.execute(EngineAction::Project(project))?;
                Ok(report)
            }
            Action::Track(_)
            | Action::Item(_)
            | Action::Tempo(_)
            | Action::Marker(_)
            | Action::Mixer(_)
            | Action::Automation(_)
            | Action::Comping(_)
            | Action::Takes(_)
            | Action::Recording(_)
            | Action::Group(_)
            | Action::Timebase(_)
            | Action::Editing(_)
            | Action::Fixture(_)
            | Action::Patch(_)
            | Action::Show(_)
            | Action::Grouped(_)
            | Action::EffectsMove(_)
            | Action::TrackMarks(_)
            | Action::PointsOfInterest(_)
            | Action::Comments(_)
            | Action::ScriptState(_)
            | Action::ClipGrid(_)
            | Action::MixVariants(_)
            | Action::CompHolds(_)
            | Action::SongKey(_)
            | Action::SongChart(_)
            | Action::LightSafety(_)
            | Action::LightingDeclared(_)
            | Action::SeekPreroll(_)
            | Action::MidiChase(_)
            | Action::SongTracks(_)
            | Action::Palette(_)
            | Action::Desk(_)
            | Action::VocalLeveling(_)
            | Action::AutomationItems(_)
            | Action::LiveTracks(_)
            | Action::NoteMap(_)
            | Action::Revert(_)
            | Action::History(_) => {
                // A ride going on is what was done last: it's taken back first.
                if matches!(action, Action::History(project::HistoryAction::Undo)) && self.take_back_rides(request.by) {
                    return Ok(None);
                }
                let project = action.project().expect("each of these is a project action");
                // Through `execute`, so an item linked to another takes it along.
                self.execute(EngineAction::Project(project)).map(|()| None).map_err(Refusal::from)
            }
            Action::AudioItem(action) => self
                .execute(EngineAction::AudioItem(action.clone()))
                .map(|()| None)
                .map_err(Refusal::from),
            Action::Tuning(action) => self
                .execute(EngineAction::Tuning(action.clone()))
                .map(|()| None)
                .map_err(Refusal::from),
            // A take heard: its notes, written down as one step; or it tuned, in a file.
            Action::Tuner(ask) => {
                let song = self.session.which().0;
                let before = self.project.state();
                let heard = self.tuner.request(played(&before), ask.clone());
                // Listening takes a while. A take tuned meanwhile, or playing
                // another recording by now, keeps what it has.
                let state = self.project.state();
                // Another song is open by now: its items may have the same
                // numbers, playing files of the same names. None of it is
                // its, nor why it couldn't be heard.
                if self.session.which().0 != song && matches!(ask, vocal_tuning::TuningRequest::AnalyseTakes { .. }) {
                    return Ok(Some(serde_json::json!({ "analysed": [], "another_song": true })));
                }
                let mut actions = heard?;
                let changed = drop_changed(&mut actions, &before, &state);
                let analysed: Vec<_> = actions
                    .iter()
                    .filter_map(|action| match action {
                        TuningAction::SetTunedNotes { id, notes } => Some(serde_json::json!({ "item": id, "notes": notes.len() })),
                        _ => None,
                    })
                    .collect();
                if !actions.is_empty() {
                    let edits = actions
                        .iter()
                        .map(|action| action.to_item_action(&state.items, takes_of(&state)).map(ProjectAction::Item))
                        .collect::<Result<_, _>>()?;
                    self.project.execute_all(edits).map_err(Refusal::from)?;
                    self.record(request.by, vec![action.name().to_string()], None);
                }
                let mut done = serde_json::json!({ "analysed": analysed });
                if let vocal_tuning::TuningRequest::AnalyseTakes { items, .. } = ask {
                    let now = self.project.state();
                    let tuned = |id: item::ItemId| take_of(&now, id).is_some_and(|(_, tuning)| tuning.is_some());
                    let (mut silent, mut unreadable) = (Vec::new(), Vec::new());
                    for id in items.iter().copied().filter(|id| !tuned(*id) && !changed.contains(id)) {
                        match self.tuner.answer(played(&now), vocal_tuning::TuningQuery::GetSungCurve { id }) {
                            Err(why) => unreadable.push(serde_json::json!({ "item": id, "why": why.to_string() })),
                            Ok(_) => silent.push(id),
                        }
                    }
                    if !silent.is_empty() {
                        done["silent"] = serde_json::json!(silent);
                    }
                    if !unreadable.is_empty() {
                        done["unreadable"] = serde_json::json!(unreadable);
                    }
                    if !changed.is_empty() {
                        done["changed_meanwhile"] = serde_json::json!(changed);
                    }
                }
                Ok(Some(done))
            }
            Action::TuningRead(query) => Ok(answer(serde_json::to_value(
                self.tuner.answer(played(&self.project.state()), query.clone())?,
            ))),
            Action::MidiItem(action) => {
                let state = self.project.state();
                let gone = action.gone(&state.items, &state.tempo);
                self.execute(EngineAction::MidiItem(action.clone()))?;
                Ok(notes_gone(&gone))
            }
            Action::Chart(action) => self
                .execute(EngineAction::Chart(action.clone()))
                .map(|()| None)
                .map_err(Refusal::from),
            Action::VideoItem(action) => self
                .execute(EngineAction::VideoItem(action.clone()))
                .map(|()| None)
                .map_err(Refusal::from),
            Action::LightingItem(action) => self
                .execute(EngineAction::LightingItem(action.clone()))
                .map(|()| None)
                .map_err(Refusal::from),
            Action::Read(ReadAction::GetProject) => Ok(answer(serde_json::to_value(self.project.state()))),
            Action::Read(ReadAction::GetTracks) => Ok(answer(serde_json::to_value(self.project.state().track_lines()))),
            Action::Read(ReadAction::GetItems {
                tracks,
                from,
                to,
                limit,
                every_lane,
            }) => Ok(answer(serde_json::to_value(self.project.state().items_between(
                tracks,
                *from,
                *to,
                *limit,
                *every_lane,
            )))),
            Action::Read(ReadAction::GetScore { item }) => crate::parts::score::score_of(&self.project.state(), *item).map(Some),
            Action::Read(ReadAction::ListSteps { offset, limit }) => Ok(answer(serde_json::to_value(
                self.project.steps(*offset, limit.unwrap_or(project::STEPS_PAGE)),
            ))),
            Action::Read(ReadAction::GetTransport) => Ok(answer(serde_json::to_value(self.transport.state()))),
            Action::Read(ReadAction::ListActions) => Ok(answer(Ok(catalog()))),
            // Two mixes compared: a variant's, a snapshot's, or the mix as it stands.
            Action::MixRead(query) => {
                let state = self.project.state();
                let mix = mix_snapshot::Mix {
                    tracks: &state.tracks,
                    mixer: &state.mixer,
                    routing: &state.routing,
                    effects: &state.effects,
                };
                let differences = query.answer(&state.mix_variants, &state.snapshots, mix).map_err(Refusal::MixRead)?;
                Ok(answer(serde_json::to_value(differences)))
            }
            // The history's own actions: a restore moves the document as one step.
            Action::ProjectHistory(step) => {
                use history::HistoryStore as _;
                let by = history::By {
                    person: request.by.person.0,
                    device: request.by.device.0,
                };
                let revision = self
                    .history
                    .apply(step.clone(), by, history::When(now_seconds()))
                    .map_err(Refusal::ProjectHistory)?;
                if matches!(step, history::HistoryAction::RestoreHistory { .. }) {
                    self.record_change(request.by, vec![action.name().to_string()], None);
                }
                Ok(answer(serde_json::to_value(revision)))
            }
            Action::ProjectHistoryRead(query) => {
                use history::HistoryStore as _;
                Ok(answer(serde_json::to_value(self.history.answer(query.clone()))))
            }
            // Comp analysis: worked out by the editing engine against the
            // project and its media; a proposal's comping actions answered,
            // for the caller to apply as one step.
            Action::CompAnalysis(analysis) => self.analyse_comps(self.project.state(), analysis, &Stop::default()).map(Some),
            // A computed edit: worked out against the project and its media,
            // applied as one step, answered with what it came to.
            Action::Edit(_) | Action::Arrange(_) | Action::EffectSettings(_) => {
                let worked = worked_out(
                    action,
                    || self.project.state(),
                    |song| self.work_out(song, action, &Stop::default()),
                )?;
                if !worked.actions.is_empty() {
                    allowed(&self.project.state(), &worked.actions)?;
                    self.project.execute_all(worked.actions).map_err(Refusal::from)?;
                    self.record(request.by, vec![action.name().to_string()], None);
                }
                Ok(Some(worked.answer))
            }
            Action::EditRead(_) | Action::ArrangeRead(_) => self.read_edit(self.project.state(), action).map(Some),
            // What happened since a revision: this engine's change log.
            Action::Watch(changes::WatchQuery::ChangesSince { since }) => Ok(answer(serde_json::to_value(self.changes().since(*since)))),
            // What some actions would do, tried on a copy (`parts::preview`).
            Action::Preview(asked) => {
                // Read first: the log isn't held while the actions are tried.
                let revision = self.changes().revision();
                Ok(answer(serde_json::to_value(self.preview(
                    self.project.state(),
                    Some(revision),
                    asked,
                ))))
            }
            _ => unreachable!("routed here by `run`"),
        }
    }

    /// Restore through the requesting window so its next undo takes the step back.
    ///
    /// # Errors
    /// A missing mark, unavailable revision or a window behind the song.
    pub fn restore_window(
        &self,
        to: history::RestoreTo,
        author: session::Author,
        copy: &dyn project::Project,
        shared: &dyn sync::SharedDocument,
    ) -> Result<history::Revision, actions::Refusal> {
        let by = history::By {
            person: author.person.0,
            device: author.device.0,
        };
        let revision = self
            .session
            .restore_window(to, by, history::When(now_seconds()), copy, shared)
            .map_err(actions::Refusal::ProjectHistory)?;
        self.record_change(author, vec!["project_history.restore_history".to_owned()], None);
        Ok(revision)
    }

    /// Run any action. **Every** front end comes through here: the HTTP
    /// route, MCP, the command line, a test. An audio item's own action
    /// becomes the item action its contract says it is.
    pub fn execute(&self, action: EngineAction) -> Result<(), EngineError> {
        if let EngineAction::Transport(action) = action {
            return Ok(self.move_transport(action)?);
        }
        let state = self.project.state();
        let mut actions = document_actions(&self.parts(), &state, &action)?;
        allowed(&state, &actions).map_err(|why| EngineError::Refused(Box::new(why)))?;
        actions = with_following_edits(&state, actions);
        match actions.len() {
            1 => Ok(self.project.execute(actions.remove(0))?),
            _ => Ok(self.project.execute_all(actions)?),
        }
    }

    /// Run a batch: every step checked against the document the ones
    /// before it leave, then all of them as one step (one undo), or none
    /// and the step that was refused. `if_revision` guards it against a
    /// document that moved on.
    pub fn run_batch(&self, batch: actions::Batch) -> Result<u64, actions::BatchError> {
        use actions::{BatchError, Refusal};
        batch.check()?;
        history::HistoryStore::close_abandoned(&*self.history, history::When(now_seconds()));
        let now = self.changes().revision();
        let before = self.project.state();
        let mut state = before.clone();
        let mut all: Vec<ProjectAction> = Vec::new();
        let refused = |step: usize, why: Refusal| BatchError::Refused { step, why: Box::new(why) };
        for (step, action) in batch.actions.iter().enumerate() {
            let action = &self.name_ports(action.clone());
            if let Some(why) = self.locked(action) {
                return Err(refused(step, why));
            }
            let engine_action = engine_action_of(action).ok_or(BatchError::NotADocumentEdit {
                step,
                name: action.name().to_string(),
            })?;
            // A batch comes from outside the app only (`parts::outside`).
            self.check_effects(&state.effects, action).map_err(|why| refused(step, why))?;
            let mine = document_actions(&self.parts(), &state, &engine_action).map_err(|why| refused(step, why.into()))?;
            unless_compared(&state, &mine).map_err(|why| refused(step, why))?;
            state = state.apply_all(&mine).map_err(|why| refused(step, why.into()))?;
            all.extend(mine);
        }
        if let Some(expected) = batch.if_revision {
            self.unless_changed_since(expected, now, &before, &state)?;
        }
        let last = batch.actions.len() - 1;
        marks_kept(&before, &all).map_err(|why| refused(last, why))?;
        // Once, over the whole: a step that moves the notes themselves is one of them.
        let all = with_following_edits(&before, all);
        self.project.execute_all(all).map_err(|why| refused(last, why.into()))?;
        let names = batch.actions.iter().map(|action| action.name().to_string());
        Ok(self.record(batch.by, names.collect(), batch.label))
    }

    /// Whether taking the song from `before` to `after` may go ahead for who
    /// read it at revision `expected`: not when it changes something that
    /// was changed since. What changed elsewhere is no matter.
    ///
    /// # Errors
    /// `Stale`, with what both change; and when the song can't be read as it
    /// was then (a restart, a revision long past), with nothing named.
    pub(super) fn unless_changed_since(
        &self,
        expected: u64,
        now: u64,
        before: &ProjectState,
        after: &ProjectState,
    ) -> Result<(), actions::BatchError> {
        if expected == now {
            return Ok(());
        }
        let stale = |changed| Err(actions::BatchError::Stale { expected, now, changed });
        let then = {
            let versions = self.versions.lock().unwrap_or_else(PoisonError::into_inner);
            versions
                .iter()
                .find(|(revision, _)| *revision == expected)
                .map(|(_, version)| version.clone())
        };
        let Some(then) = then.and_then(|version| self.session.state_at(&version)) else {
            return stale(Vec::new());
        };
        let [then, before, after] = [&then, before, after].map(super::preview::written);
        let theirs = super::preview::diff::touched(&then, &before);
        let mine = super::preview::diff::touched(&before, &after);
        let same =
            |one: &changes::Touched, other: &changes::Touched| (&one.kind, &one.id, &one.inside) == (&other.kind, &other.id, &other.inside);
        let both: Vec<String> = mine
            .iter()
            .filter(|mine| theirs.iter().any(|theirs| same(mine, theirs)))
            .map(ToString::to_string)
            .collect();
        if both.is_empty() { Ok(()) } else { stale(both) }
    }

    pub(crate) fn changes(&self) -> std::sync::MutexGuard<'_, changes::ChangeLog> {
        self.changes.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// One document step by `by` that ran `names`: numbered, kept, told to
    /// every subscriber. Its revision.
    pub(crate) fn record(&self, by: session::Author, names: Vec<String>, label: Option<String>) -> u64 {
        use history::HistoryStore as _;
        self.history.record(history::NewStep {
            by: history::By {
                person: by.person.0,
                device: by.device.0,
            },
            action: names.first().cloned(),
            label: label.clone().unwrap_or_else(|| names.join(", ")),
            kind: if names.iter().any(|name| name.starts_with("history.")) {
                history::ChangeKind::Undo
            } else {
                history::ChangeKind::Song
            },
            when: history::When(now_seconds()),
            ..history::NewStep::default()
        });
        self.record_change(by, names, label)
    }

    /// A step a window made on its own copy: in the history and the change
    /// log as the engine's own are, once this copy has it (`version`). Waits
    /// for that, so not for a window's thread.
    pub fn tell_step(&self, by: session::Author, version: &sync::Version, step: history::NewStep) {
        use history::HistoryStore as _;
        const WITHIN: std::time::Duration = std::time::Duration::from_secs(5);
        if let Err(why) = self.wait_for_history(version, WITHIN) {
            // It's listed all the same; going back to it may come out a step later.
            tracing::debug!(%why, "a window's step listed before the engine has it");
        }
        let label = Some(step.label.clone());
        self.log_action(step.action.as_deref().unwrap_or(&step.label), by, None, true);
        self.history.record(step);
        self.record_change(by, vec![changes::BY_HAND.to_owned()], label);
    }

    /// A document step in the engine's change log only: one the history
    /// has kept itself (a restore).
    pub(crate) fn record_change(&self, by: session::Author, names: Vec<String>, label: Option<String>) -> u64 {
        let version = sync::SharedDocument::version(&self.session);
        let mut log = self.changes();
        let revision = log.revision();
        let (next, applied) = log.record(by, names, label);
        *log = next;
        let mut versions = self.versions.lock().unwrap_or_else(PoisonError::into_inner);
        versions.push_back((log.revision(), version));
        if versions.len() > VERSIONS_KEPT {
            versions.pop_front();
        }
        drop(versions);
        for one in applied {
            // Nobody subscribed is not a failure.
            let _ = self.applied.send(one);
        }
        revision
    }

    /// What `analysis` comes to for `project`, its takes listened to until
    /// `stop`: the answer, and the actions of a proposal beside it.
    ///
    /// # Errors
    /// What the editing engine refuses.
    pub fn analyse_comps(
        &self,
        project: ProjectState,
        analysis: &actions::CompAnalysisRequest,
        stop: &Stop,
    ) -> Result<serde_json::Value, actions::Refusal> {
        analysis.action.check().map_err(actions::Refusal::CompAnalysis)?;
        let holds = project.comp_holds.get(&analysis.group).cloned();
        let analysed = self
            .edits(stop)
            .analyse_comps(&song_of(project), Some(analysis.group), holds.as_ref(), &analysis.action)
            .map_err(actions::Refusal::Edit)?;
        let actions: Vec<serde_json::Value> = analysed
            .actions
            .into_iter()
            .map(|(track, action)| {
                serde_json::to_value(project::lanes::LaneAction {
                    owner: Owner::Track(track),
                    action,
                })
                .expect("our own values serialize")
            })
            .collect();
        let mut value = serde_json::to_value(analysed.answer).expect("our own values serialize");
        value["actions"] = serde_json::Value::Array(actions);
        Ok(value)
    }

    /// What works out an edit, until `stop`.
    fn edits(&self, stop: &Stop) -> editing_engine::EditingEngine {
        editing_engine::EditingEngine::new(self.media.clone()).with_jobs(stop.among(&self.jobs))
    }

    /// What works out an edit of items that listens to them, until `stop`.
    fn arranger(&self, stop: &Stop) -> editing_engine::EditingEngine {
        let editor = self.edits(stop);
        let editor = match &self.peak_builder.analysis {
            Some(worker) => editor.with_preparation(worker.preparation.clone()),
            None => editor,
        };
        editor.with_glue(
            self.config.rate,
            self.media_folder.lock().unwrap_or_else(PoisonError::into_inner).clone().into(),
            strip_fader::strips::item_envelopes,
            audio_item_player::glue::render,
        )
    }

    /// What a computed edit comes to for `project`, with nothing changed:
    /// for whoever holds that copy to make as one step of their own (an
    /// undo belongs to the copy the step was made on). Until `stop`.
    ///
    /// # Errors
    /// What the editing engine refuses, or hasn't built.
    pub fn work_out(&self, project: ProjectState, action: &actions::Action, stop: &Stop) -> Result<WorkedOut, actions::Refusal> {
        use editing::Editor as _;
        let edit = match action {
            actions::Action::Arrange(request) => {
                let outcome = self.arranger(stop).arrange(&project, request).map_err(actions::Refusal::Arrange)?;
                let actions = outcome.items.into_iter().map(ProjectAction::Item).chain(outcome.carried);
                return Ok(WorkedOut {
                    answer: serde_json::to_value(outcome.report).expect("our own values serialize"),
                    actions: with_following_edits(&project, actions.collect()),
                });
            }
            actions::Action::Presets(preset) if preset.loads() => return self.preset_loaded(&project, preset),
            actions::Action::EffectSettings(asked) => return self.settings_set(&project, asked),
            actions::Action::Edit(edit) => edit,
            other => {
                return Err(actions::ActionError::NotServed {
                    name: other.name().to_string(),
                }
                .into());
            }
        };
        served_here(action)?;
        let song = song_of(project.clone());
        let outcome = Traced(self.edits(stop))
            .edit(song.clone(), edit.clone())
            .map_err(actions::Refusal::Edit)?;
        let mut actions = outcome_actions(&outcome);
        if matches!(edit, editing::EditRequest::PutBack { .. }) {
            // Moved as a hand moves them: what goes with them goes along.
            item_editing::carry_plain_moves(&project, &mut actions);
        }
        if matches!(edit, editing::EditRequest::Level { .. }) {
            actions.extend(editing_engine::levels::level_actions(&project, &song, &outcome.levels).map_err(actions::Refusal::Edit)?);
        }
        // Laid out afresh from the recording, a slice is as recorded.
        let afresh = matches!(
            edit,
            editing::EditRequest::Revert { .. }
                | editing::EditRequest::Requantize { .. }
                | editing::EditRequest::SetUpKit { .. }
                | editing::EditRequest::SetUpLanes { .. }
        );
        actions.extend(super::rides::carried(&project, &song, &outcome, !afresh).map_err(actions::Refusal::Edit)?);
        Ok(WorkedOut {
            answer: answer_of(&outcome),
            actions,
        })
    }

    /// What `query` reads of `project`.
    ///
    /// # Errors
    /// What the editing engine refuses, or hasn't built.
    pub fn read_edit(&self, project: ProjectState, action: &actions::Action) -> Result<serde_json::Value, actions::Refusal> {
        use editing::Editor as _;
        let query = match action {
            actions::Action::ArrangeRead(query) => {
                return self
                    .arranger(&Stop::default())
                    .arrange_read(&project, query)
                    .map_err(actions::Refusal::Arrange);
            }
            actions::Action::EditRead(query) => query,
            other => {
                return Err(actions::ActionError::NotServed {
                    name: other.name().to_string(),
                }
                .into());
            }
        };
        served_here(action)?;
        let answered = self.editor.read(song_of(project), query.clone()).map_err(actions::Refusal::Edit)?;
        Ok(serde_json::to_value(answered).expect("our own values serialize"))
    }
}

/// A computed edit, worked out and not made: the document actions it is,
/// all one step, and what to tell whoever asked.
#[derive(Debug, Clone)]
pub struct WorkedOut {
    pub actions: Vec<ProjectAction>,
    pub answer: serde_json::Value,
}

/// What `action` comes to on the song as it is once that is known (`work` on
/// `song`): an edit takes seconds to listen for, and the song may be edited
/// meanwhile, by hand, by an agent, by someone else. Then it is worked out
/// again on the song as it is now, or it would put back what was there.
///
/// # Errors
/// What `work` refuses; a song that changed each time.
pub fn worked_out(
    action: &actions::Action,
    song: impl Fn() -> ProjectState,
    mut work: impl FnMut(ProjectState) -> Result<WorkedOut, actions::Refusal>,
) -> Result<WorkedOut, actions::Refusal> {
    /// How often it is worked out before it is refused.
    const TRIES: usize = 3;
    let mut on = song();
    for _ in 0..TRIES {
        let worked = work(on.clone())?;
        let now = song();
        if cut_alike(&on, &now) {
            return Ok(worked);
        }
        on = now;
    }
    Err(actions::Refusal::Edit(editing::RequestError::Refused {
        why: format!("the song kept changing while {} was worked out: try again", action.name()),
    }))
}

/// Whether an edit worked out on `before` is the same on `after`: nothing it
/// is made of (the items, their lanes and takes, what the edit groups keep,
/// the time they are counted in, their envelopes) has changed.
fn cut_alike(before: &ProjectState, after: &ProjectState) -> bool {
    before.items == after.items
        && before.compings == after.compings
        && before.editing == after.editing
        && before.tempo == after.tempo
        && before.timebases == after.timebases
        && before.tracks == after.tracks
        && before.marks == after.marks
        && before.automation == after.automation
        && before.automation_items == after.automation_items
        && effects(before).eq(effects(after))
}

/// Every effect's id, which a copy's must not have, with an item's whole
/// chain, which its copies get. A knob turned on a track's changes none.
fn effects(project: &ProjectState) -> impl Iterator<Item = (Vec<&str>, Option<&effect_chains::OwnedChain>)> {
    project.effects.chains().iter().map(|owned| {
        let blocks = owned.chain.lanes.iter().flat_map(|layer| layer.blocks.iter());
        let items = matches!(owned.owner, effect_chains::Owner::Item(_));
        (blocks.map(|block| block.id.as_str()).collect(), items.then_some(owned))
    })
}

/// What the editing engine doesn't work out yet is refused by name (each
/// with its reason there).
fn served_here(action: &actions::Action) -> Result<(), actions::Refusal> {
    let name = action.name().to_string();
    match editing_engine::waiting(&name) {
        Some(_) => Err(actions::Refusal::Action(actions::ActionError::NotServed { name })),
        None => Ok(()),
    }
}

/// What an edit is answered with: what it came to, and how many actions
/// it was. The actions themselves (25,000 for a song's kit) are in
/// `edit_read.preview` for whoever wants them.
fn answer_of(outcome: &EditOutcome) -> serde_json::Value {
    serde_json::json!({
        "report": outcome.report,
        "notes": outcome.notes,
        "levels": outcome.levels,
        "mark": outcome.mark,
        "made": { "comping": outcome.comping.len(), "items": outcome.items.len(), "editing": outcome.editing.len() },
    })
}

/// A project as the editor reads it: each track's lanes, its regions as
/// the sections a `where` names.
pub(super) fn song_of(state: ProjectState) -> editing::Song {
    editing::Song {
        lanes: state
            .compings
            .all()
            .iter()
            .filter_map(|owned| match owned.owner {
                Owner::Track(track) => Some((track, owned.comping.clone())),
                Owner::Item(_) => None,
            })
            .collect(),
        takes: state
            .compings
            .all()
            .iter()
            .filter_map(|owned| match owned.owner {
                Owner::Item(item) => Some((item, owned.comping.clone())),
                Owner::Track(_) => None,
            })
            .collect(),
        ridden: super::rides::ridden(&state),
        sections: state
            .marks
            .regions()
            .iter()
            .filter(|region| !region.name.is_empty())
            .map(|region| editing::Section {
                name: region.name.clone(),
                span: editing::Span {
                    from: region.start,
                    to: region.end,
                },
            })
            .collect(),
        editing: state.editing,
        tracks: state.tracks,
        items: state.items,
        tempo: state.tempo,
    }
}

/// A refusal of [`Engine::execute`], naming its contract.
impl From<EngineError> for actions::Refusal {
    fn from(why: EngineError) -> actions::Refusal {
        match why {
            EngineError::Transport(why) => why.into(),
            EngineError::Project(why) => why.into(),
            EngineError::AudioItem(why) => why.into(),
            EngineError::Tuning(why) => why.into(),
            EngineError::MidiItem(why) => why.into(),
            EngineError::Refused(why) => *why,
            EngineError::VideoItem(why) => why.into(),
            EngineError::LightingItem(why) => why.into(),
        }
    }
}

/// An edit's outcome as the project's actions, in the order the editing
/// contract applies them: comping, then items, then editing, then tracks.
pub(crate) fn outcome_actions(outcome: &EditOutcome) -> Vec<ProjectAction> {
    let comping = outcome.comping.iter().map(|(track, action)| {
        ProjectAction::Lanes(project::lanes::LaneAction {
            owner: Owner::Track(*track),
            action: action.clone(),
        })
    });
    let items = outcome.items.iter().cloned().map(ProjectAction::Item);
    let editing = outcome.editing.iter().cloned().map(ProjectAction::Editing);
    let tracks = outcome.tracks.iter().cloned().map(ProjectAction::Track);
    comping.chain(items).chain(editing).chain(tracks).collect()
}

/// What whoever asks for `action` is told of it, when it does otherwise
/// than it says: a snapshot's ([`snapshot_report`]), the name a track took
/// when its folder has one of the name it was added with, and the effects'
/// keys it leaves with nothing to hear or no one to hear them.
#[must_use]
pub fn edit_report(state: &ProjectState, action: &ProjectAction) -> Option<serde_json::Value> {
    match action {
        ProjectAction::Snapshot(snapshot) => snapshot_report(state, snapshot),
        ProjectAction::Track(track::TrackAction::AddTrack { track: asked }) => {
            let mut numbered = [action.clone()];
            state.number_new_tracks(&mut numbered);
            let [ProjectAction::Track(track::TrackAction::AddTrack { track })] = &numbered else {
                return None;
            };
            (track.name != asked.name).then(|| serde_json::json!({ "id": track.id, "name": track.name }))
        }
        // Told to listen to a key nothing feeds, or what fed it gone: said
        // now, by whoever did it, not found by ear later.
        ProjectAction::Effects(_) | ProjectAction::Routing(_) | ProjectAction::Track(track::TrackAction::RemoveTrack { .. }) => {
            let keys = super::settings::keys_left(state, core::slice::from_ref(action))?;
            Some(serde_json::json!({ "keys": keys }))
        }
        _ => None,
    }
}

/// What a snapshot `action` leaves otherwise than its mix alone would say:
/// what it has that `state` doesn't (`missing`), what was made since and
/// stays as it is (`newer`: tracks, sends, effects), and each effect a compare
/// switches off (`switched_off`), what the song keeps from it (`safe`), and
/// what follows its envelope whatever it sets (`automated`). Nothing when there's none of it, when it's
/// refused, or puts nothing back.
fn snapshot_report(state: &ProjectState, action: &mix_snapshot::SnapshotAction) -> Option<serde_json::Value> {
    if !matches!(
        action,
        mix_snapshot::SnapshotAction::RecallSnapshot { .. } | mix_snapshot::SnapshotAction::CompareSnapshot { .. }
    ) {
        return None;
    }
    let (_, recall) = state.snapshots.apply(action, state.mix()).ok()?;
    let mut report = serde_json::Map::new();
    if !recall.missing.is_empty() {
        report.insert("missing".into(), serde_json::json!(recall.missing));
    }
    let effects = |ids: &[effect_chains::BlockId]| -> Vec<serde_json::Value> {
        let named = ids.iter().filter_map(|id| {
            let (owner, _, block) = state.effects.block(id.0)?;
            Some(serde_json::json!({ "effect": id, "owner": owner, "name": block.name }))
        });
        named.collect()
    };
    if !recall.newer.is_empty() {
        let tracks = recall.newer.tracks.iter().filter_map(|id| state.tracks.get(*id));
        // While comparing, one isn't in the mix that's heard: it's put back.
        let put_back = |id: routing::SendId| {
            recall.changes.iter().find_map(|change| match change {
                mix_snapshot::Change::Routing(routing::RoutingAction::AddSend { send }) if send.id == id => Some(send),
                _ => None,
            })
        };
        let sends = recall.newer.sends.iter();
        let sends = sends.filter_map(|id| state.routing.send(*id).or_else(|| put_back(*id)));
        report.insert(
            "newer".into(),
            serde_json::json!({
                "tracks": tracks.map(|track| serde_json::json!({ "track": track.id, "name": track.name })).collect::<Vec<_>>(),
                "sends": sends.map(|send| serde_json::json!({ "send": send.id, "from": send.from, "to": send.to })).collect::<Vec<_>>(),
                "effects": effects(&recall.newer.effects),
            }),
        );
    }
    let off = effects(&recall.switched_off);
    if !off.is_empty() {
        report.insert("switched_off".into(), off.into());
    }
    if let mix_snapshot::SnapshotAction::RecallSnapshot { id, scope, only } = action {
        if !state.snapshots.safes().is_empty() {
            report.insert("safe".into(), serde_json::json!(state.snapshots.safes()));
        }
        // As it will be: the recall may bring its own envelopes back.
        let after = state.apply(&action.clone().into()).ok()?;
        let automated = after.heard_over(*id, scope.as_ref(), only.as_ref());
        if !automated.is_empty() {
            report.insert("automated".into(), serde_json::json!(automated));
        }
    }
    (!report.is_empty()).then(|| report.into())
}

/// The comping of an item's own takes, by the item: which of them is heard.
fn takes_of<'s>(state: &'s ProjectState) -> impl Fn(item::ItemId) -> Option<&'s comping::Comping> {
    move |item| state.compings.get(project::lanes::Owner::Item(item))
}

/// The items, each as the take heard in it: what the tuner listens to.
fn played(state: &ProjectState) -> item::Items {
    audio_item::comp::played_items(&state.items, takes_of(state))
}

/// The recording heard in an item, and what's asked of its notes.
fn take_of(state: &ProjectState, id: item::ItemId) -> Option<(media::MediaId, Option<vocal_tuning::Tuning>)> {
    let item = state.items.get(id).filter(|item| item.kind == audio_item::KIND)?;
    let data = audio_item::comp::played_data(item, takes_of(state)(id));
    Some((
        audio_item::AudioItem::from_data(data)?.source,
        vocal_tuning::Tuning::from_data(data),
    ))
}

/// The items whose take isn't `now` what it was `before`: what was heard in
/// it is taken out of `actions`.
pub(crate) fn drop_changed(actions: &mut Vec<TuningAction>, before: &ProjectState, now: &ProjectState) -> Vec<item::ItemId> {
    let mut changed = Vec::new();
    actions.retain(|action| {
        let same = take_of(before, action.item()) == take_of(now, action.item());
        if !same {
            changed.push(action.item());
        }
        same
    });
    changed
}

/// What whoever edited notes is told when some of them had been deleted by
/// someone else meanwhile (`MidiItemAction::gone`): which; nothing else.
#[must_use]
pub fn notes_gone(gone: &[midi_item::NoteId]) -> Option<serde_json::Value> {
    (!gone.is_empty()).then(|| serde_json::json!({ "gone": gone }))
}

/// Refused when one of `actions` would change a recording that is on only to
/// compare a kit's edit with it: the edit wouldn't have it.
///
/// # Errors
/// That one.
pub fn unless_compared(state: &ProjectState, actions: &[ProjectAction]) -> Result<(), actions::Refusal> {
    if actions.iter().any(|action| state.changes_compared(action)) {
        let why = "the drums are heard as recorded: turn the drum editor back to Edited to edit them".to_owned();
        return Err(editing::RequestError::Refused { why }.into());
    }
    Ok(())
}

/// What an edit by anyone, from anywhere, may not do to the song it's made
/// in: change a compared take ([`unless_compared`]), or leave the song two
/// starts or sections over each other. `actions` are one step, judged
/// together.
///
/// # Errors
/// The first of those it does.
pub fn allowed(state: &ProjectState, actions: &[ProjectAction]) -> Result<(), actions::Refusal> {
    unless_compared(state, actions)?;
    marks_kept(state, actions)
}

/// [`marker::Marks::kept_by`], over the mark edits among `actions`.
fn marks_kept(state: &ProjectState, actions: &[ProjectAction]) -> Result<(), actions::Refusal> {
    let marks = actions.iter().filter_map(|action| match action {
        ProjectAction::Marker(action) => Some(action),
        _ => None,
    });
    state.marks.kept_by(marks).map_err(actions::Refusal::Marker)
}

/// Whether `action` may change where a kit's hits are heard: it adds,
/// removes, moves or trims what one of its mics plays, or changes its hits.
fn changes_places(state: &ProjectState, action: &ProjectAction) -> bool {
    use item::ItemAction;
    let on_a_kit = |track| state.editing.group_of(track).is_some();
    let is_kits = |id: &item::ItemId| state.items.get(*id).is_some_and(|item| on_a_kit(item.track));
    match action {
        ProjectAction::Tempo(_) => true,
        ProjectAction::Editing(
            editing::EditingAction::RemoveEditEvents { .. }
            | editing::EditingAction::AddEvent { .. }
            | editing::EditingAction::MoveEvent { .. }
            | editing::EditingAction::MarkEvents { .. }
            | editing::EditingAction::ReplaceFound { .. }
            | editing::EditingAction::RenameEvents { .. }
            | editing::EditingAction::ForgetEvents { .. },
        ) => true,
        ProjectAction::Lanes(action) => matches!(action.owner, Owner::Track(track) if on_a_kit(track)),
        ProjectAction::Item(action) => match action {
            ItemAction::AddItem { item } => on_a_kit(item.track),
            ItemAction::MoveItem { id, track, .. } | ItemAction::PlaceItem { id, track, .. } => on_a_kit(*track) || is_kits(id),
            ItemAction::RemoveItem { id }
            | ItemAction::TrimItem { id, .. }
            | ItemAction::SplitItem { id, .. }
            | ItemAction::SlipItem { id, .. }
            | ItemAction::SetItemOffset { id, .. }
            | ItemAction::SetRate { id, .. }
            | ItemAction::SetReverse { id, .. }
            | ItemAction::SetItemLane { id, .. } => is_kits(id),
            _ => false,
        },
        _ => false,
    }
}

/// Changes that must follow the edit in the same undo step on any copy.
/// Track and section colours follow names and written notes follow the kit's hits, and a
/// track added beside one of the same name is numbered.
#[must_use]
pub fn with_following_edits(state: &ProjectState, mut actions: Vec<ProjectAction>) -> Vec<ProjectAction> {
    state.number_new_tracks(&mut actions);
    item_editing::carry_plain_moves(state, &mut actions);
    track_colours::follow_renames(state, &mut actions);
    chart_apply::colours::follow_renames(state, &mut actions);
    let moves_hits = |action: &ProjectAction| changes_places(state, action);
    if !actions.iter().any(moves_hits) || !editing_engine::follow::any_written(&state.items) {
        return actions;
    }
    // One that's refused is refused where it is made.
    if let Ok(next) = state.apply_all(&actions) {
        let along = editing_engine::follow::all_follow(&song_of(state.clone()), &song_of(next));
        actions.extend(along.into_iter().map(ProjectAction::Item));
    }
    actions
}

/// The document actions an engine action is, against `state`: an item
/// linked to another takes it along; an item kind's edit is the item
/// actions its contract says. (A transport action isn't one.)
pub(crate) fn document_actions(parts: &Parts<'_>, state: &ProjectState, action: &EngineAction) -> Result<Vec<ProjectAction>, EngineError> {
    Ok(match action {
        EngineAction::Transport(_) => Vec::new(),
        // An item linked to another (a picture and its sound) takes it along.
        EngineAction::Project(ProjectAction::Item(action)) => keep_linked(&state.items, action).into_iter().map(Into::into).collect(),
        EngineAction::Project(action) => vec![action.clone()],
        EngineAction::AudioItem(action) => action.to_item_actions(&state.items)?.into_iter().map(ProjectAction::from).collect(),
        EngineAction::Tuning(action) => vec![action.to_item_action(&state.items, takes_of(state))?.into()],
        // A MIDI edit is the item actions its contract says, against the
        // items and the tempo map as they are.
        EngineAction::MidiItem(action) => action
            .to_item_actions(&state.items, &state.tempo)?
            .into_iter()
            .map(ProjectAction::from)
            .collect(),
        // A chart edit is the chart part's to lay out (`chart-part`).
        EngineAction::Chart(edit) => {
            let edit = actions::Action::Chart(edit.clone());
            let part = parts
                .get(engine_part::CHART)
                .ok_or_else(|| EngineError::Refused(Box::new(engine_part::not_in_this_app(&edit, engine_part::CHART))))?;
            part.document_actions(state, &edit)
                .map_err(|why| EngineError::Refused(Box::new(why)))?
        }
        EngineAction::VideoItem(action) => action.to_item_actions(&state.items)?.into_iter().map(Into::into).collect(),
        // A lighting item's edit is its item's data, as its contract says.
        EngineAction::LightingItem(action) => action.to_item_actions(&state.items)?.into_iter().map(Into::into).collect(),
    })
}

/// The engine action a batch's step is, when it edits the document.
pub(crate) fn engine_action_of(action: &actions::Action) -> Option<EngineAction> {
    use actions::Action;
    Some(match action {
        Action::AudioItem(action) => EngineAction::AudioItem(action.clone()),
        Action::Tuning(action) => EngineAction::Tuning(action.clone()),
        Action::MidiItem(action) => EngineAction::MidiItem(action.clone()),
        Action::Chart(action) => EngineAction::Chart(action.clone()),
        Action::VideoItem(action) => EngineAction::VideoItem(action.clone()),
        Action::LightingItem(action) => EngineAction::LightingItem(action.clone()),
        other => EngineAction::Project(other.project()?),
    })
}

/// The engine is a follower of its own document.
impl changes::Changes for Engine {
    fn since(&self, since: Option<u64>) -> changes::Happened {
        self.changes().since(since)
    }

    fn applied(&self) -> architect::Subscription<changes::Applied> {
        use tokio_stream::StreamExt;
        Box::pin(tokio_stream::wrappers::BroadcastStream::new(self.applied.subscribe()).filter_map(Result::ok))
    }
}
