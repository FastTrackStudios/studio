//! One person's Studio: what a window holds, outside any reactive state
//! (daw-lite's `Session`, the guide's `collaboration/one-session-every-device.md`).
//!
//! - **Document**: this person's own copy of the project. An action runs on
//!   it at once and its update goes to everyone else. Undo is this copy's,
//!   so it takes back this person's steps and nobody else's.
//! - **Presence**: this person's [`Timeline`] presence (selection, edit
//!   cursor, time selection) and pointer, sent at a steady rate; everyone
//!   else's in the [`Session`]. Never saved, never undone. Who is here, the
//!   frames, the lock and the connection are this person's session host
//!   (`session-host`, the same implementation the engine serves its
//!   session through).
//! - **View**: this window's zoom, scroll and folds (the timeline's `View`).
//! - **Room**: the engine's transport, read through its contract.
//!
//! Every edit, from every screen, is one named action ([`actions::Request`])
//! to [`Studio::execute`].

mod claims;
mod prediction;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use actions::{Action, ActionError, Refusal, Request, read::ReadAction};
use carrier::{CarrierRef, Connection, Invite};
use project::{Project, ProjectAction, ProjectRef, ProjectState};
use serde_json::Value;
use session::{Author, Device, DeviceKind, Pointer, Presence, Role, Session, SessionError, SessionHost};
use session_link::link::Arrived;
use studio_engine::{Me, SessionHost as Host};
use sync::{SharedDocument as _, SharedDocumentRef};
use timeline::Timeline;
use transport::{Transport, TransportRef};

use crate::screen::long::Long;
use studio_engine::Stop;

/// How far our playhead is from where the others work it out to be before
/// it's sent again, in seconds.
const PLAYHEAD_OFF: f64 = 0.05;

/// One person in the session, on one device.
#[derive(Debug, Clone, PartialEq)]
pub struct Who {
    pub author: Author,
    pub name: String,
    pub role: Role,
    pub device: DeviceKind,
}

/// What a Studio is made of: its copy of the project (one object, seen as
/// the project and as a shared document), the carrier into the session at
/// `invite`, and the engine's transport.
pub struct Parts {
    pub project: ProjectRef,
    pub shared: SharedDocumentRef,
    pub carrier: CarrierRef,
    pub invite: Invite,
    pub transport: TransportRef,
}

/// A history step open longer than this sends what it holds anyway.
const HOLD_AT_MOST: std::time::Duration = std::time::Duration::from_secs(60);

/// One person's Studio.
/// Where an action came from: what its `action.run` span says.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Source {
    /// A press in the window: a button, a panel, a mouse gesture.
    #[default]
    Window,
    /// A key, through the keymap.
    Key,
    /// The menu bar.
    Menu,
    /// The control socket: `session do`, MCP.
    Socket,
    /// An agent's pointer (`session point`), as the mouse.
    AgentPointer,
    /// A tool of yours (`crate::your_tools`), asking by name.
    YourTool,
}

impl Source {
    /// Its name in a span.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Source::Window => "window",
            Source::Key => "key",
            Source::Menu => "menu",
            Source::Socket => "socket",
            Source::AgentPointer => "agent_pointer",
            Source::YourTool => "your_tool",
        }
    }
}

/// Who edited in a history step open on this copy.
#[derive(Debug, Clone, Copy, Default)]
struct GroupedEdits {
    /// An agent, through the control socket.
    agents: bool,
    /// This window's person, by hand.
    persons: bool,
}

/// What runs apart from a window's frames, on any thread: edits the
/// engine works out from this window's copy of the project and made on
/// that copy, so each is this person's own step, theirs to undo.
#[derive(Clone)]
pub struct Apart {
    project: ProjectRef,
    shared: SharedDocumentRef,
    engine: std::sync::Arc<dyn Recording + Send + Sync>,
    by: Author,
    /// Who else is here, and what they're working on.
    host: Host,
    pub(crate) at_window: Arc<studio_engine::AtWindow>,
    /// The song this copy is of, and the one the window has open now
    /// ([`Studio::song`]).
    song: u64,
    open: Arc<AtomicU64>,
    preparation: prediction::Preparation,
    pub(crate) layout: timeline_view::builder::Planned,
    /// What it's run for, when that takes long and may be stopped.
    long: Option<Arc<Long>>,
}

/// Something run apart: its answer, the song it was run on, and the version
/// the copy was at when it took a step, for [`Studio::stepped_apart`].
pub struct RanApart {
    pub answer: Result<Option<Value>, Refusal>,
    pub stepped_from: Option<sync::Version>,
    pub song: u64,
    /// Whether it was an undo, a redo or a step of its own.
    pub way: crate::steps::Way,
    /// What the step is known by, a computed edit's (`Hits, Drums`).
    pub called: Option<String>,
    pub(crate) long: Option<Arc<Long>>,
}

/// What a step run apart answers, and the version it was made from.
type Stepped = (Option<Value>, Option<sync::Version>);

impl Apart {
    /// Run `action`: a computed edit or a project action as one step on
    /// this copy, a read of it, anything else on the engine's.
    pub fn run(&self, action: Action) -> RanApart {
        let way = crate::steps::Way::of(&action);
        let called = self.called(std::slice::from_ref(&action));
        RanApart {
            way,
            called,
            ..self.ran(self.run_steps(action))
        }
    }

    /// What `edits`, one step, are known by: the computed edit they end in.
    fn called(&self, edits: &[Action]) -> Option<String> {
        let request = edits.iter().rev().find_map(|edit| match edit {
            Action::Edit(request) => Some(request),
            _ => None,
        })?;
        // The group may be made by the first of them.
        let state = self.project.state();
        let made = edits.iter().find_map(|edit| match edit {
            Action::Editing(editing::EditingAction::AddEditGroup { group }) if group.id == request.group() => Some(group),
            _ => None,
        });
        let group = made.or_else(|| state.editing.group(request.group()));
        Some(request.called_on(group.map_or("", |group| &group.name)))
    }

    /// Run `edits` (computed edits and project actions), each on what the
    /// one before makes, as one step: all of them, or none when one is
    /// refused. The answer is the last one's.
    pub fn run_together(&self, edits: &[Action]) -> RanApart {
        let called = self.called(edits);
        let ran = self.ran(self.still_open().and_then(|()| {
            // A resolved batch (such as a copied track and its clips) needs
            // no intermediate song per action. Apply the same checks and
            // linked edits as Studio::execute_all, then publish one step.
            if !edits.is_empty()
                && let Some(actions) = edits.iter().map(Action::project).collect::<Option<Vec<_>>>()
            {
                let state = self.project.state();
                claims::allowed(&self.host, self.by, &state, &actions)?;
                let actions = studio_engine::with_following_edits(&state, actions);
                self.still_open()?;
                let before = self.shared.version();
                self.project.execute_all(actions)?;
                return Ok((Some(Value::Null), Some(before)));
            }
            self.work_out(edits)
        }));
        RanApart { called, ..ran }
    }

    pub(crate) fn hear(&self, state: Arc<ProjectState>) {
        if self.still_open().is_ok()
            && let Some(mut pair) = self.project.step_view()
        {
            if !Arc::ptr_eq(&pair.before, &state) && !Arc::ptr_eq(&pair.after, &state) {
                return;
            }
            pair.undone = Arc::ptr_eq(&pair.before, &state);
            self.engine.hear_step(pair);
        }
    }

    pub(crate) fn remember(
        &self,
        base: &sync::Version,
        state: &ProjectState,
        target: Option<&sync::Version>,
    ) -> std::io::Result<Option<studio_engine::Pending>> {
        if self.still_open().is_err() {
            return Ok(None);
        }
        self.engine.remember(base, state, target)
    }

    pub(crate) fn confirmed(&self, version: &sync::Version) -> bool {
        self.still_open().is_ok() && self.engine.confirmed(version) && self.still_open().is_ok()
    }

    pub(crate) fn cancelled(&self) -> RanApart {
        self.ran(Ok((None, None)))
    }

    fn ran(&self, stepped: Result<Stepped, Refusal>) -> RanApart {
        if stepped.is_err() && self.still_open().is_ok() && self.project.step_view().is_none() {
            self.engine.dismiss_step();
        }
        let (answer, stepped_from) = match stepped {
            Ok((answer, stepped_from)) => (Ok(answer), stepped_from),
            Err(why) => (Err(why), None),
        };
        RanApart {
            answer,
            stepped_from,
            song: self.song,
            way: crate::steps::Way::New,
            called: None,
            long: self.long.clone(),
        }
    }

    /// The same copy, for what takes `long`.
    pub(crate) fn taking(&self, long: Option<Arc<Long>>) -> Apart {
        Apart { long, ..self.clone() }
    }

    /// What tells the engine it's no longer wanted.
    fn stop(&self) -> Stop {
        let (long, open, song) = (self.long.clone(), self.open.clone(), self.song);
        let stop = Stop::when(move || long.as_ref().is_some_and(|long| long.stopped()) || open.load(Ordering::Acquire) != song);
        match self.long.clone() {
            Some(long) => stop.telling(move |job| long.begins(job)),
            None => stop,
        }
    }

    pub(crate) fn stopped(&self) -> bool {
        self.long.as_ref().is_some_and(|long| long.stopped())
    }

    fn run_steps(&self, action: Action) -> Result<Stepped, Refusal> {
        self.still_open()?;
        match action {
            Action::Edit(_)
            | Action::Arrange(_)
            | Action::EffectSettings(_)
            | Action::Tuner(vocal_tuning::TuningRequest::AnalyseTakes { again: false, .. }) => self.work_out(std::slice::from_ref(&action)),
            Action::GainStaging(gain_staging::GainStagingAction::MatchLoudness(mut asked)) => {
                // Only measure on the engine. The same check as the staging
                // panel skips controls moved while it was listening.
                let apply = !asked.dry_run;
                asked.dry_run = true;
                let answer = self.engine.serve(Request {
                    by: self.by,
                    action: gain_staging::GainStagingAction::MatchLoudness(asked).into(),
                })?;
                if !apply {
                    return Ok((answer, None));
                }
                self.still_open()?;
                let mut staged: gain_staging::Staged = answer
                    .and_then(|value| serde_json::from_value(value).ok())
                    .ok_or_else(|| refused("No loudness measurement was returned"))?;
                let changes = studio_engine::gain_staged(&staged, &self.project.state());
                let before = if changes.is_empty() {
                    None
                } else {
                    claims::unclaimed(&self.host, self.by, || self.project.state(), &changes)?;
                    let before = self.shared.version();
                    self.project.execute_all(changes)?;
                    Some(before)
                };
                staged.done = true;
                Ok((Some(serde_json::json!(staged)), before))
            }
            Action::ProjectHistory(history::HistoryAction::RestoreHistory { to }) => {
                let before = self.shared.version();
                let revision = self.engine.restore_window(to, self.by, &self.project, &self.shared)?;
                Ok((
                    Some(serde_json::json!(revision)),
                    (before != self.shared.version()).then_some(before),
                ))
            }
            Action::Read(ReadAction::GetProject) => {
                let _span = tracing::info_span!("project.encode").entered();
                let project = self.project.state();
                Ok((Some(serde_json::to_value(project).expect("our own values serialize")), None))
            }
            Action::CompAnalysis(analysis) => Ok((
                Some(self.engine.analyse_comps(self.project.state(), &analysis, &self.stop())?),
                None,
            )),
            Action::EditRead(_) | Action::ArrangeRead(_) => Ok((Some(self.engine.read_edit(self.project.state(), &action)?), None)),
            Action::ReviewRead(query) => {
                let still_open = || self.still_open();
                Ok((
                    Some(self.engine.read_comments(&query, &self.project, &self.shared, &still_open)?),
                    None,
                ))
            }
            action => match action.project() {
                Some(step) => {
                    // Only item actions can change a compared take. Reading
                    // the previous undo to validate the next one forces a
                    // full read on the serial writer between reversals.
                    if matches!(step, ProjectAction::Item(_)) {
                        studio_engine::unless_compared(&self.project.state(), std::slice::from_ref(&step))?;
                    }
                    if !matches!(step, ProjectAction::History(_) | ProjectAction::Revert(_)) {
                        claims::unclaimed(&self.host, self.by, || self.project.state(), std::slice::from_ref(&step))?;
                    }
                    let before = self.shared.version();
                    self.project.execute(step)?;
                    Ok((None, Some(before)))
                }
                None => Ok((self.engine.serve(Request { by: self.by, action })?, None)),
            },
        }
    }

    /// `edits` worked out and made as one step.
    fn work_out(&self, edits: &[Action]) -> Result<Stepped, Refusal> {
        let Some((last, before)) = edits.split_last() else {
            return Ok((None, None));
        };
        if let Some(why) = edits.iter().find_map(|edit| self.engine.locked(edit)) {
            return Err(why);
        }
        let stop = self.stop();
        let one = |song: ProjectState, edit: &Action| match edit.project() {
            Some(step) => Ok(studio_engine::WorkedOut {
                actions: vec![step],
                answer: Value::Null,
            }),
            None => self
                .prepared(&song, edit)
                .map_or_else(|| self.engine.work_out(song, edit, &stop), Ok),
        };
        let worked = studio_engine::worked_out(
            last,
            || self.project.state(),
            |mut song| {
                let mut actions = Vec::new();
                for edit in before {
                    let worked = one(song.clone(), edit)?;
                    song = song.apply_all(&worked.actions)?;
                    actions.extend(worked.actions);
                }
                let mut worked = one(song.clone(), last)?;
                if before.is_empty() {
                    self.prepare_plan(&song, last);
                }
                actions.append(&mut worked.actions);
                worked.actions = actions;
                self.still_open().map(|()| worked)
            },
        )?;
        if worked.actions.is_empty() {
            return Ok((Some(worked.answer), None));
        }
        claims::allowed(&self.host, self.by, &self.project.state(), &worked.actions)?;
        if self.long.as_ref().is_some_and(|long| !long.lands()) {
            return Err(refused("It was stopped"));
        }
        let before = self.shared.version();
        self.project.execute_all(worked.actions)?;
        self.anticipate(last);
        Ok((Some(worked.answer), Some(before)))
    }

    /// Refused once the window has another song open, or it was stopped.
    fn still_open(&self) -> Result<(), Refusal> {
        if self.stopped() {
            Err(refused("It was stopped"))
        } else if self.open.load(Ordering::Acquire) == self.song {
            Ok(())
        } else {
            Err(refused("Another song was opened before this was done"))
        }
    }
}

/// `why`, as an edit's refusal in its own words.
fn refused(why: &str) -> Refusal {
    Refusal::Arrange(item_editing::ArrangeError::NothingToDo { why: why.into() })
}

pub struct Studio {
    /// Local to this song and window. Playback never changes it.
    copied_points: Option<timeline_view_model::envelope::Copied>,
    pub(crate) touched_control: Option<parameters::Address>,
    /// Where the action running now came from (`Screen::from` sets it).
    pub source: std::cell::Cell<Source>,
    /// The agent asking, by its name, while what it asked is done.
    pub(crate) agent: Option<std::sync::Arc<str>>,
    who: Who,
    /// Whom a comment written in this window is by, when its account says.
    pub(crate) signed_in: Option<comment::Writer>,
    /// Held for this window across song changes. A second instance takes a
    /// different slot, never the first one's personal undo stack.
    undo_owner: Option<(u64, std::fs::File)>,
    project: ProjectRef,
    /// The same document as the session sees it: its version says, in a
    /// few bytes, whether the project changed (reading the project is a
    /// copy of all of it).
    shared: SharedDocumentRef,
    /// How many songs this window has gone on to: which one is open. Shared
    /// with what runs apart, which stops at another.
    song: Arc<AtomicU64>,
    preparation: prediction::Preparation,
    pub(crate) layout: timeline_view::builder::Planned,
    /// This person's part in the session: frames, who is here, the lock,
    /// the connection.
    host: Host,
    /// This copy as the engine takes in what's done in it before it writes
    /// the song.
    at_window: Arc<studio_engine::AtWindow>,
    transport: TransportRef,
    timeline: Timeline,
    /// How the arrangement draws items and the page it frames: this
    /// window's own, never sent.
    arrangement: timeline::Arrangement,
    /// What this window's MIDI editor shows (grid, snap, lane, camera):
    /// its own, never sent.
    midi_view: midi_editor::MidiView,
    /// The notes this person has selected in the MIDI editor: presence,
    /// sent to everyone with the pointer.
    midi_selection: midi_selection::MidiSelection,
    pointer: Option<Pointer>,
    /// What this person is doing in the MIDI editor, while one is open.
    in_midi: Option<session::in_midi::InMidi>,
    /// The tool our pointer would take up, and what we're in the middle of
    /// in the arrangement.
    tool: timeline::Tool,
    gesture: Option<timeline::Gesture>,
    /// This window's workspace: its screensets and which is shown. View
    /// state: never in the project, never sent to anyone, gone with the
    /// window.
    workspace: workspace::Workspace,
    /// Our presence changed since it was last sent.
    presence_changed: bool,
    /// How many times this window has changed what's selected in it.
    picks: u64,
    mixer_hands: Vec<automation_writing::UnderWay>,
    /// What of it the others have, and when each part was last said.
    pace: session::pace::Pace,
    follower: session::follow::Follower,
    /// How wide the arrangement is drawn, pixels; 0 before it is.
    drawn: f64,
    open: Vec<session::Open>,
    claims: claims::Claims,
    private_selection: Option<timeline::Presence>,
    /// Our playhead as it was last sent: who has our song's chart open
    /// follows it, and works out where it is between sends.
    playhead: Option<session::Playhead>,
    /// The folders the template shows shut on open that this window has
    /// seen: each is shut the first time it's here, then left as you leave it.
    shut_once: std::collections::HashSet<track::TrackId>,
    /// The project's version when the folders to shut were last looked for.
    shut_looked: Option<sync::Version>,
    /// How many songs it has followed the engine to.
    songs: u64,
    /// The project wasn't read yet when last pruned against: prune again.
    prune_behind: bool,
    /// The loop range the transport had when this window came to its song:
    /// a stretch of the song before, never this one's.
    pub(crate) left_loop: Option<transport::LoopRange>,
    /// While a history step is open on this copy (an agent's batch, a
    /// script's run): the version it opened at, and when. Its steps are
    /// sent to everyone once, when it closes, so the engine takes the
    /// batch in (and rebuilds) once, not once a step.
    grouped: Option<(sync::Version, std::time::Instant)>,
    /// Whose hand's drag is on ([`Studio::drag`]).
    hand: Option<crate::steps::By>,
    /// The step that drag holds open: the version it began at.
    dragging: Option<sync::Version>,
    /// Whose edits the open step holds: one undo of it takes back all of them.
    grouped_edits: GroupedEdits,
    /// Every step made here, with who made it.
    steps: crate::steps::Steps,
    /// Which way the action running now goes through the undo.
    way: crate::steps::Way,
    /// Whether the last step here was an undo.
    taken_back: bool,
    /// What was selected before each new track made here was.
    selected_before: std::collections::HashMap<track::TrackId, Vec<track::TrackId>>,
    /// What the step made next is known by.
    called: Option<String>,
    /// The time last heard, seconds: when a step was made.
    clock: i64,
    /// Where steps are told to the engine's history, off this thread.
    telling: Option<std::sync::mpsc::Sender<(Author, sync::Version, history::NewStep)>>,
    /// Which step that is, by the history's own rule (no steps kept here):
    /// another isn't begun over it, nor it ended by another's name, and one
    /// left open ends by itself, or the next undo takes a person's own work
    /// with what a client that forgot it did.
    named: history::History,
    /// Frames taken in and joins seen, ever: whether anyone's presence may
    /// have changed since last looked.
    heard: u64,
    /// The engine's recorder, where this window can record
    /// ([`Studio::set_recorder`]); none, and recording is refused as not served.
    recorder: Option<std::sync::Arc<dyn Recording + Send + Sync>>,
}

/// Recording, as a window drives it: the engine's recorder
/// (`studio_engine::Engine::run_recorder`), in this process.
pub trait Recording {
    fn remember(
        &self,
        _base: &sync::Version,
        _state: &ProjectState,
        _target: Option<&sync::Version>,
    ) -> std::io::Result<Option<studio_engine::Pending>> {
        Ok(None)
    }

    /// Wait off the window thread for the engine to persist this version.
    fn confirmed(&self, _version: &sync::Version) -> bool {
        false
    }

    /// In-process playback of a validated window edit, before publication.
    fn prepare_players(&self, _pair: project::StepView) {}
    fn hear_step(&self, _pair: project::StepView) {}
    fn dismiss_step(&self) {}

    /// Start a recording in `mode`, whatever the project is set to: where
    /// playback goes. The window ends it with [`finish`](Self::finish).
    fn start(&self, mode: recording::RecordMode, by: Author, confirmed: bool) -> Result<f64, recording::RecordingError>;
    /// What's being recorded thrown away and recorded again from where it
    /// began: where playback goes.
    fn restart(&self, _by: Author) -> Result<f64, recording::RecordingError> {
        Err(recording::RecordingError::NotRecording)
    }
    /// Whether a recording is under way.
    fn recording(&self) -> bool;
    /// Whether the recording `by`'s window started is over (its post-roll
    /// played out, its disk full): it is to be ended.
    fn over(&self, by: Author) -> bool;
    /// End the recording: what its takes come to on `project`, the window's
    /// copy of `document`, given to `make` for the window to make there (its
    /// undo's then), which says the copy's version with them. None: it
    /// refused them, and they're put in the recorder's own copy. A take is
    /// never lost.
    fn finish(
        &self,
        project: (ProjectState, Option<u64>),
        by: Author,
        make: &mut dyn FnMut(Vec<ProjectAction>) -> Option<sync::Version>,
    ) -> Result<Value, recording::RecordingError>;
    /// What was just played on a MIDI input, though nothing recorded it, as
    /// [`finish`](Self::finish) a recording.
    fn capture(
        &self,
        _project: (ProjectState, Option<u64>),
        _track: Option<track::TrackId>,
        _by: Author,
        _make: &mut dyn FnMut(Vec<ProjectAction>) -> Option<sync::Version>,
    ) -> Result<Value, recording::RecordingError> {
        Err(recording::RecordingError::NothingCaptured)
    }
    /// What only the engine serves (it listens to the audio: hits, comp
    /// analysis, quantising), run on its own copy; its answer, if any.
    fn serve(&self, request: Request) -> Result<Option<Value>, Refusal>;
    /// Clips launched as one, all on the same beat.
    fn launch_clips(&self, _actions: &[clip_grid::ClipLaunchAction], _by: Author) -> Result<(), Refusal> {
        Err(clip_grid::ClipLaunchError::Elsewhere.into())
    }
    /// What a computed edit comes to for `project`, for the window to make
    /// on its own copy (its undo's then).
    /// Until `stop`.
    fn work_out(&self, project: ProjectState, edit: &Action, stop: &Stop) -> Result<studio_engine::WorkedOut, Refusal>;
    /// What `project`'s takes are found to be, listened to until `stop`.
    fn analyse_comps(&self, _project: ProjectState, _analysis: &actions::CompAnalysisRequest, _stop: &Stop) -> Result<Value, Refusal> {
        Err(refused("Nothing listens to takes here"))
    }
    /// Keep a restore on the same copy as ordinary edits.
    fn restore_window(
        &self,
        _to: history::RestoreTo,
        _author: Author,
        _copy: &dyn project::Project,
        _shared: &dyn sync::SharedDocument,
    ) -> Result<history::Revision, Refusal> {
        Err(refused("No local history"))
    }
    /// What a read of `project` answers.
    fn read_edit(&self, project: ProjectState, query: &Action) -> Result<Value, Refusal>;
    /// Why `action` isn't done now: the show is on.
    fn locked(&self, _action: &Action) -> Option<Refusal> {
        None
    }
    /// The comments on a window's copy, or a wait for the next of them:
    /// never on the window's thread.
    fn read_comments(
        &self,
        _query: &comment::ask::ReviewQuery,
        _copy: &ProjectRef,
        _shared: &SharedDocumentRef,
        _still_open: &dyn Fn() -> Result<(), Refusal>,
    ) -> Result<Value, Refusal> {
        Err(refused("Nothing reads the comments here"))
    }
    /// What an agent says about the mix, said on a window's copy; and what
    /// it's answered.
    fn review_on(&self, _ask: &comment::ask::ReviewAction, _copy: &ProjectRef) -> Result<Option<Value>, Refusal> {
        Err(refused("Nothing takes comments here"))
    }
    /// The sound card's open input channels, by name, the first the
    /// engine's input 1: what a track can record from.
    fn input_names(&self) -> Vec<String>;
    fn monitor_description(&self, _track: track::TrackId) -> Option<String> {
        None
    }
    /// A step this window made on its own copy, for the song's history and
    /// whoever reads it (an agent: what changed since it looked). Waits for
    /// the engine's copy to have it: never call it on the window's thread.
    fn tell_step(&self, _by: Author, _version: &sync::Version, _step: history::NewStep) {}
    /// The devices a track can record from, each with whether it's open.
    fn input_devices(&self) -> Vec<(String, bool)>;
    /// The computer's MIDI ports in device order (a track's
    /// `mixer::Input::Midi` device, its `mixer::MidiOutput`'s): the
    /// hardware, the virtual keyboard aside. Listed `again`, or as last
    /// listed; none before they open.
    fn midi_ports(&self, again: bool) -> Option<mixer::ListedPorts>;
}

impl Recording for studio_engine::Engine {
    fn remember(
        &self,
        base: &sync::Version,
        state: &ProjectState,
        target: Option<&sync::Version>,
    ) -> std::io::Result<Option<studio_engine::Pending>> {
        self.remember_pending(base, state, target)
    }

    fn confirmed(&self, version: &sync::Version) -> bool {
        self.wait_for_history(version, std::time::Duration::from_secs(30)).is_ok()
    }

    fn prepare_players(&self, pair: project::StepView) {
        self.prepare_players(pair);
    }

    fn hear_step(&self, pair: project::StepView) {
        self.hear_step(pair);
    }
    fn dismiss_step(&self) {
        self.dismiss_step();
    }

    fn start(&self, mode: recording::RecordMode, by: Author, confirmed: bool) -> Result<f64, recording::RecordingError> {
        self.start_recording(mode, by, confirmed)
    }

    fn restart(&self, by: Author) -> Result<f64, recording::RecordingError> {
        self.restart_recording(by)
    }

    fn over(&self, by: Author) -> bool {
        self.recording_is_over(by)
    }

    fn finish(
        &self,
        (project, document): (ProjectState, Option<u64>),
        by: Author,
        make: &mut dyn FnMut(Vec<ProjectAction>) -> Option<sync::Version>,
    ) -> Result<Value, recording::RecordingError> {
        self.finish_recording((&project, document), by, make)
    }

    fn capture(
        &self,
        (project, document): (ProjectState, Option<u64>),
        track: Option<track::TrackId>,
        by: Author,
        make: &mut dyn FnMut(Vec<ProjectAction>) -> Option<sync::Version>,
    ) -> Result<Value, recording::RecordingError> {
        self.capture_recent((&project, document), track, by, make)
    }

    fn recording(&self) -> bool {
        self.recorder_state().recording()
    }

    fn tell_step(&self, by: Author, version: &sync::Version, step: history::NewStep) {
        self.tell_step(by, version, step);
    }

    fn serve(&self, request: Request) -> Result<Option<Value>, Refusal> {
        self.run(request)
    }

    fn launch_clips(&self, actions: &[clip_grid::ClipLaunchAction], by: Author) -> Result<(), Refusal> {
        Ok(self.launch_clips(actions, by)?)
    }

    fn read_comments(
        &self,
        query: &comment::ask::ReviewQuery,
        copy: &ProjectRef,
        shared: &SharedDocumentRef,
        still_open: &dyn Fn() -> Result<(), Refusal>,
    ) -> Result<Value, Refusal> {
        self.read_comments(query, copy, shared, still_open)
    }

    fn review_on(&self, ask: &comment::ask::ReviewAction, copy: &ProjectRef) -> Result<Option<Value>, Refusal> {
        let id = self.review_on(ask, copy)?;
        Ok(self.reviewed(copy, &id))
    }

    fn analyse_comps(&self, project: ProjectState, analysis: &actions::CompAnalysisRequest, stop: &Stop) -> Result<Value, Refusal> {
        self.listens_here(&Action::CompAnalysis(analysis.clone()))?;
        studio_engine::Engine::analyse_comps(self, project, analysis, stop)
    }

    fn work_out(&self, project: ProjectState, edit: &Action, stop: &Stop) -> Result<studio_engine::WorkedOut, Refusal> {
        // Find notes on the same copy as the subsequent note gestures.
        // Apart checks the source items and open song again before commit.
        if let Action::Tuner(request @ vocal_tuning::TuningRequest::AnalyseTakes { items, again: false }) = edit {
            let takes = |item| project.compings.get(project::lanes::Owner::Item(item));
            let played = audio_item::comp::played_items(&project.items, takes);
            use vocal_tuning::Tuner as _;
            let found = self.tuner.request(played.clone(), request.clone())?;
            let mut actions = Vec::new();
            let mut analysed = Vec::new();
            for action in &found {
                if let vocal_tuning::TuningAction::SetTunedNotes { id, notes } = action {
                    analysed.push(serde_json::json!({"item":id, "notes":notes.len()}));
                }
                actions.push(ProjectAction::Item(action.to_item_action(&project.items, takes)?));
            }
            let mut silent = Vec::new();
            let mut unreadable = Vec::new();
            for &id in items {
                if found.iter().any(|action| action.item() == id)
                    || played
                        .get(id)
                        .is_some_and(|item| vocal_tuning::Tuning::from_data(&item.data).is_some())
                {
                    continue;
                }
                match self.tuner.answer(played.clone(), vocal_tuning::TuningQuery::GetSungCurve { id }) {
                    Err(why) => unreadable.push(serde_json::json!({"item":id, "why":why.to_string()})),
                    Ok(_) => silent.push(id),
                }
            }
            return Ok(studio_engine::WorkedOut {
                actions,
                answer: serde_json::json!({"analysed":analysed,"silent":silent,"unreadable":unreadable}),
            });
        }
        studio_engine::Engine::work_out(self, project, edit, stop)
    }

    fn restore_window(
        &self,
        to: history::RestoreTo,
        author: Author,
        copy: &dyn project::Project,
        shared: &dyn sync::SharedDocument,
    ) -> Result<history::Revision, Refusal> {
        studio_engine::Engine::restore_window(self, to, author, copy, shared)
    }

    fn read_edit(&self, project: ProjectState, query: &Action) -> Result<Value, Refusal> {
        studio_engine::Engine::read_edit(self, project, query)
    }

    fn locked(&self, action: &Action) -> Option<Refusal> {
        studio_engine::Engine::locked(self, action)
    }

    fn monitor_description(&self, track: track::TrackId) -> Option<String> {
        studio_engine::Engine::monitor_description(self, track)
    }
    fn input_names(&self) -> Vec<String> {
        studio_engine::Engine::input_names(self)
    }

    fn input_devices(&self) -> Vec<(String, bool)> {
        studio_engine::Engine::input_devices(self)
    }

    fn midi_ports(&self, again: bool) -> Option<mixer::ListedPorts> {
        if again {
            self.midi_state();
        }
        self.listed_midi_ports()
    }
}

/// The screenset the app adds to the shipped seven: the arrangement with a
/// thin track panel over the mixer, for working with others. Named, with
/// no number key of its own.
pub const COLLABORATE: &str = "Collaborate";

/// The window's own screenset for the picture: the video over the arrangement.
pub const VIDEO: &str = "Video";

/// The window's own screenset for a performer: the chart alone, following
/// the song.
pub const MUSIC_STAND: &str = "Music Stand";

/// The window's own screenset for the lights alone: the stage, for a
/// lighting operator's second screen.
pub const STAGE: &str = "Stage";

/// The window's own screenset for lighting: the stage and the cue editor
/// over the lighting timeline.
pub const IGNITION: &str = "Ignition";

/// The window's own screenset for testing a fixture of the rig channel by
/// channel against the stage (`fixture_test_pane`).
pub const FIXTURE_TEST: &str = "Fixture Test";

/// The window's own screenset for playing live: Signal Live, the bass rig
/// on this engine (the profile, the block view, the switches, the tuner).
pub const SIGNAL_LIVE: &str = "Signal Live";
/// The window's own screenset for reading a score: the arrangement alone
/// under the progress bar, every row's height for the staves (no mixer).
pub const SCORE: &str = "Score";

/// The window's own screenset for the mixer alone: a studio project's
/// right-hand window on the stage desk (`crate::stage`).
pub const MIXER_ALONE: &str = "Mixer";

/// The window's own screenset for a performer's portrait screen: the chart
/// (0.67 of the height) over the lyrics, both following the song: the stage
/// desk's left-hand window (`crate::stage`).
pub const CHART_AND_LYRICS: &str = "Chart and Lyrics";

/// The window's own screenset for running a show at the venue, one window
/// full screen: the progress bar and the transport along the top, the
/// arrangement on the left and the 3D stage on the right.
pub const VENUE: &str = "Venue";

/// The window's own screenset for finding a sound: the browser, wide, and the
/// arrangement it goes into.
pub const BROWSER: &str = "Browser";

/// The screensets a window beside the arrangement shows: no song tabs there.
pub const BESIDE_THE_ARRANGEMENT: [&str; 4] = [CHART_AND_LYRICS, IGNITION, MUSIC_STAND, MIXER_ALONE];

/// The window's own screenset for MIDI: the arrangement over the MIDI
/// editor, which edits the MIDI item selected in it.
pub const MIDI: &str = "MIDI";

/// The window's workspace as it starts: the contract's shipped screensets
/// (old Studio's seven, by number), [`COLLABORATE`], [`VIDEO`], [`MIDI`],
/// [`MUSIC_STAND`], [`STAGE`], [`IGNITION`], [`SIGNAL_LIVE`], [`SCORE`],
/// [`MIXER_ALONE`], [`CHART_AND_LYRICS`], [`VENUE`] and [`BROWSER`].
pub fn starting_workspace() -> workspace::Workspace {
    use workspace::{ScreensetId, WorkspaceAction};
    let shipped = workspace::Workspace::default();
    let first = shipped.active().map(|set| set.id);
    let with_ours = shipped
        .apply(&WorkspaceAction::SaveScreensetAs {
            id: ScreensetId(workspace::BUILT_IN_SCREENSETS.len() as u64 + 1),
            name: Some(COLLABORATE.into()),
        })
        .expect("Collaborate is a new name and a new id")
        .apply(&WorkspaceAction::SaveScreensetAs {
            id: ScreensetId(workspace::BUILT_IN_SCREENSETS.len() as u64 + 2),
            name: Some(VIDEO.into()),
        })
        .expect("Video is a new name and a new id")
        .apply(&WorkspaceAction::SaveScreensetAs {
            id: ScreensetId(workspace::BUILT_IN_SCREENSETS.len() as u64 + 3),
            name: Some(MIDI.into()),
        })
        .expect("MIDI is a new name and a new id")
        .apply(&WorkspaceAction::SaveScreensetAs {
            id: ScreensetId(workspace::BUILT_IN_SCREENSETS.len() as u64 + 4),
            name: Some(MUSIC_STAND.into()),
        })
        .expect("Music Stand is a new name and a new id")
        .apply(&WorkspaceAction::SaveScreensetAs {
            id: ScreensetId(workspace::BUILT_IN_SCREENSETS.len() as u64 + 5),
            name: Some(STAGE.into()),
        })
        .expect("Stage is a new name and a new id")
        .apply(&WorkspaceAction::SaveScreensetAs {
            id: ScreensetId(workspace::BUILT_IN_SCREENSETS.len() as u64 + 6),
            name: Some(IGNITION.into()),
        })
        .expect("Ignition is a new name and a new id")
        .apply(&WorkspaceAction::SaveScreensetAs {
            id: ScreensetId(workspace::BUILT_IN_SCREENSETS.len() as u64 + 7),
            name: Some(SIGNAL_LIVE.into()),
        })
        .expect("Signal Live is a new name and a new id")
        .apply(&WorkspaceAction::SaveScreensetAs {
            id: ScreensetId(workspace::BUILT_IN_SCREENSETS.len() as u64 + 8),
            name: Some(SCORE.into()),
        })
        .expect("Score is a new name and a new id")
        .apply(&WorkspaceAction::SaveScreensetAs {
            id: ScreensetId(workspace::BUILT_IN_SCREENSETS.len() as u64 + 9),
            name: Some(MIXER_ALONE.into()),
        })
        .expect("Mixer is a new name and a new id")
        .apply(&WorkspaceAction::SaveScreensetAs {
            id: ScreensetId(workspace::BUILT_IN_SCREENSETS.len() as u64 + 10),
            name: Some(CHART_AND_LYRICS.into()),
        })
        .expect("Chart and Lyrics is a new name and a new id")
        .apply(&WorkspaceAction::SaveScreensetAs {
            id: ScreensetId(workspace::BUILT_IN_SCREENSETS.len() as u64 + 11),
            name: Some(crate::launcher::LAUNCHER.into()),
        })
        .expect("Home is a new name and a new id")
        .apply(&WorkspaceAction::SaveScreensetAs {
            id: ScreensetId(workspace::BUILT_IN_SCREENSETS.len() as u64 + 12),
            name: Some(FIXTURE_TEST.into()),
        })
        .expect("Fixture Test is a new name and a new id")
        .apply(&WorkspaceAction::SaveScreensetAs {
            id: ScreensetId(workspace::BUILT_IN_SCREENSETS.len() as u64 + 13),
            name: Some(VENUE.into()),
        })
        .expect("Venue is a new name and a new id")
        .apply(&WorkspaceAction::SaveScreensetAs {
            id: ScreensetId(workspace::BUILT_IN_SCREENSETS.len() as u64 + 14),
            name: Some(BROWSER.into()),
        })
        .expect("Browser is a new name and a new id");
    match first {
        // Saving it as a new set shows it: back to what was shown.
        Some(id) => with_ours
            .apply(&WorkspaceAction::RecallScreenset {
                screenset: workspace::ScreensetRef::Id(id),
            })
            .expect("a shipped set"),
        None => with_ours,
    }
}

/// The first few of `what`, and how many more.
fn short(what: &[String]) -> String {
    const SHOWN: usize = 3;
    let more = what.len().saturating_sub(SHOWN);
    let shown = what[..what.len() - more].join(", ");
    if more == 0 { shown } else { format!("{shown} and {more} more") }
}

impl Drop for Studio {
    fn drop(&mut self) {
        self.at_window.goes();
    }
}

impl Studio {
    /// The MIDI editor's kept panels, as this device has them.
    pub(crate) fn take_midi_presets(&mut self, presets: Vec<midi_editor::MidiPreset>) {
        self.midi_view.presets = presets;
    }

    pub(crate) fn edit_defaults(&mut self, prefs: &device_settings::EditingDefaults, previous: Option<&device_settings::EditingDefaults>) {
        let view = &mut self.timeline.view;
        if previous.is_none_or(|old| old.snap != prefs.snap) {
            view.snap = prefs.snap
        }
        if previous.is_none_or(|old| old.ripple != prefs.ripple) {
            view.ripple = match prefs.ripple {
                1 => timeline::Ripple::Track,
                2 => timeline::Ripple::All,
                _ => timeline::Ripple::Off,
            };
        }
        view.fades = timeline::FadeDefaults {
            split_ms: prefs.fade_ms,
            crossfade_ms: prefs.crossfade_ms,
            automatic: prefs.auto_crossfade,
            shape: Some(match prefs.shape {
                1 => item::FadeShape::Linear,
                2 => item::FadeShape::SlowStartEnd,
                _ => item::FadeShape::EqualPower,
            }),
        };
    }

    pub(crate) fn keep_undo(&mut self, owner: u64, file: std::fs::File) {
        self.project.remember_as(owner);
        self.undo_owner = Some((owner, file));
    }

    /// Join the session as `who`, at `now_ms` on this machine's clock.
    pub fn new(who: Who, parts: Parts, now_ms: f64) -> Studio {
        let me = Me {
            author: who.author,
            name: who.name.clone(),
            role: who.role,
            device: who.device,
        };
        let shared = parts.shared.clone();
        let host = studio_engine::window_host(parts.shared, me, now_ms, studio_assembly::window_network());
        host.attach(parts.carrier, Connection::Joined { invite: parts.invite });
        let mut studio = Studio {
            touched_control: None,
            copied_points: None,
            project: parts.project,
            at_window: studio_engine::AtWindow::new(host.clone(), shared.clone()),
            shared,
            host,
            transport: parts.transport,
            recorder: None,
            timeline: Timeline::default(),
            pointer: None,
            in_midi: None,
            tool: timeline::Tool::Pointer,
            gesture: None,
            song: Arc::default(),
            preparation: Default::default(),
            layout: Default::default(),
            workspace: starting_workspace(),
            arrangement: timeline::Arrangement::default(),
            midi_view: midi_editor::MidiView::default(),
            midi_selection: midi_selection::MidiSelection::default(),
            presence_changed: false,
            picks: 0,
            mixer_hands: Vec::new(),
            pace: session::pace::Pace::default(),
            follower: session::follow::Follower::default(),
            drawn: 0.0,
            open: Vec::new(),
            claims: claims::Claims::default(),
            private_selection: None,
            playhead: None,
            shut_once: std::collections::HashSet::new(),
            shut_looked: None,
            songs: 0,
            prune_behind: false,
            left_loop: None,
            grouped: None,
            hand: None,
            dragging: None,
            grouped_edits: GroupedEdits::default(),
            steps: Default::default(),
            way: Default::default(),
            taken_back: false,
            selected_before: Default::default(),
            called: None,
            clock: (now_ms / 1_000.0) as i64,
            telling: None,
            named: history::History::default(),
            heard: 0,
            source: std::cell::Cell::default(),
            agent: None,
            signed_in: None,
            undo_owner: None,
            who,
        };
        studio.prune();
        studio.heartbeat(now_ms);
        studio
    }

    /// Follow another session the engine opened (a song of the setlist
    /// switched to, another folder opened): this window's copy of the old
    /// one is dropped with its carrier, and it takes `parts` (an empty copy
    /// and a carrier of its own into the same session), which the engine
    /// fills on the next exchange. Its view (screenset, zoom, tool) stays.
    /// Never merged into the old copy: two songs' documents would become one.
    pub fn follow_session(&mut self, parts: Parts, now_ms: f64) {
        let me = Me {
            author: self.who.author,
            name: self.who.name.clone(),
            role: self.who.role,
            device: self.who.device,
        };
        // A step still open was of that song: what it holds goes there, with
        // what was made apart and not looked at since.
        self.end_step();
        self.host.last_words();
        (self.named, self.hand) = (history::History::default(), None);
        // History rows are scoped to the song.
        self.steps = Default::default();
        // What's still worked out for the old song is for nobody now.
        self.touched_control = None;
        self.copied_points = None;
        self.selected_before.clear();
        self.song.fetch_add(1, Ordering::AcqRel);
        self.preparation = Default::default();
        // The old host, its link and its carrier go here, before the new one connects.
        self.host = studio_engine::window_host(parts.shared.clone(), me, now_ms, studio_assembly::window_network());
        self.host.attach(parts.carrier, Connection::Joined { invite: parts.invite });
        self.project = parts.project;
        if let Some((owner, _)) = &self.undo_owner {
            self.project.remember_as(*owner);
        }
        self.shared = parts.shared;
        self.at_window.is_on(self.host.clone(), self.shared.clone());
        self.transport = parts.transport;
        // Stretches of the song before: Loop pressed in this one goes round its own bars.
        self.left_loop = self.transport.state().loop_range;
        if self.private_selection.take().is_some() {
            self.timeline.presence = timeline::Presence::default();
        }
        self.mixer_hands.clear();
        self.open.clear();
        self.claims = claims::Claims::default();
        self.timeline.presence.time_selection = None;
        self.gesture = None;
        self.shut_once.clear();
        self.shut_looked = None;
        self.songs += 1;
        self.prune();
        // Who we are, now; what we have (nothing) waits for the next
        // heartbeat: the engine sends the song to everyone as it opens it,
        // and a version said before our carrier's arrival reaches it would
        // be answered to a peer it doesn't know yet.
        let ours = self.told_presence();
        self.host.set_presence(self.pace.all(&ours, now_ms), now_ms);
    }

    /// Whether the computer whose session this window is in refuses what it
    /// has: it isn't of the song there.
    pub fn is_refused(&self) -> bool {
        self.host.is_refused()
    }

    /// Whether something done here may never have got into the session: the
    /// line to it dropped before it was known to be there.
    pub fn is_lost(&self) -> bool {
        self.host.is_lost()
    }

    /// Whether who shares the session this window joined went, and isn't back.
    pub fn is_on_its_own(&self) -> bool {
        self.host.is_on_its_own()
    }

    /// How many steps made here wait for that line.
    pub fn waiting(&self) -> u32 {
        self.host.waiting()
    }

    /// All this window has, and whose copy it is; none for nothing.
    pub fn held(&self) -> Option<(u64, sync::Update)> {
        let all = self.shared.updates_since(sync::Version::NOTHING);
        Some((self.who.author.peer(), all.ok()??))
    }

    /// This window's copy is of `document` (the engine's song, as the hub
    /// says): frames of another document are dropped, never merged.
    pub fn set_document(&self, document: Option<u64>) {
        self.host.set_document(document);
    }

    /// This window's copy, for the engine to take in what's done in it.
    pub(crate) fn at_window(&self) -> Arc<studio_engine::AtWindow> {
        self.at_window.clone()
    }

    /// Which song this window is on, counted from the one it opened with:
    /// what's kept by the name of a song's recording is that song's only.
    pub fn songs(&self) -> u64 {
        self.songs
    }

    /// Frames of another document (another song) this window dropped.
    pub fn foreign(&self) -> u64 {
        self.host.foreign()
    }

    pub fn who(&self) -> &Who {
        &self.who
    }

    /// Whom a comment written in this window is by while nobody is signed
    /// in: whoever is at this computer.
    pub(crate) fn signed_out(&self) -> comment::Writer {
        comment::Writer::signed_out(&crate::agent_devices::host_name(), &self.who.name)
    }

    /// The project as it is now, read now if it must be (a test's, a
    /// harness's: never a window's frame).
    pub fn state(&self) -> ProjectState {
        self.project.state()
    }

    /// The project as last read: at once, a moment behind a change from
    /// elsewhere while its read is made ([`Studio::latest`]).
    pub fn project(&self) -> ProjectState {
        self.project.latest().project
    }

    /// The project as last read, and whether it's the project as it is now
    /// (when not, its read is under way: ask again next frame).
    pub fn latest(&self) -> project::Latest {
        self.project.latest()
    }

    pub(crate) fn step_view(&self) -> Option<project::StepView> {
        self.project.step_view()
    }

    /// Which of the songs this window has opened is open: another number,
    /// another document.
    pub fn song(&self) -> u64 {
        self.song.load(Ordering::Acquire)
    }

    /// The project's version: what it has seen, a few bytes. The same
    /// version, the same project: no need to read it again.
    pub fn version(&self) -> sync::Version {
        self.shared.version()
    }

    /// The version a socket edit has sent to the engine. An explicit
    /// batch is published as a whole when its history step ends.
    pub(crate) fn published_version(&self) -> Option<sync::Version> {
        self.grouped.is_none().then(|| self.version())
    }

    /// This window's workspace: its screensets and which is shown.
    pub fn workspace(&self) -> &workspace::Workspace {
        &self.workspace
    }

    /// This window's view and workspace as they were before a look was
    /// framed on a copy of it (`crate::framed`).
    pub(crate) fn show_as(&mut self, view: timeline::View, workspace: workspace::Workspace) {
        self.timeline.view = view;
        self.workspace = workspace;
    }

    /// The arrangement's item style and page: this window's own.
    pub fn arrangement(&self) -> &timeline::Arrangement {
        &self.arrangement
    }

    /// What this window's MIDI editor shows.
    pub fn midi_view(&self) -> &midi_editor::MidiView {
        &self.midi_view
    }

    /// The notes this person has selected in the MIDI editor.
    pub fn midi_selection(&self) -> &midi_selection::MidiSelection {
        &self.midi_selection
    }

    /// The arrangement as it was left the last time this song was open
    /// here: this person's view of it, no action and no history step, and
    /// what they had selected is told to nobody till they select again.
    #[cfg(feature = "window")]
    pub(crate) fn arrange_as(&mut self, left: &song_view::Arrangement) {
        // The folders that open shut first, then those opened by hand.
        self.shut_on_open(&self.project());
        left.put_on(&mut self.timeline);
        self.prune();
        self.private_selection = Some(self.timeline.presence.clone());
    }

    /// The folders that open shut, those this window has seen.
    #[cfg(feature = "window")]
    pub(crate) fn folders_met(&self) -> &std::collections::HashSet<track::TrackId> {
        &self.shut_once
    }

    pub fn timeline(&self) -> &Timeline {
        &self.timeline
    }

    /// Who is here and what each is doing, now.
    /// Frames taken in, joins seen and session actions of our own so far (more since: someone's
    /// presence may have changed).
    pub fn heard(&self) -> u64 {
        self.heard
    }

    pub fn session(&self) -> Session {
        self.host.session()
    }

    /// This person's session host: the lock and the connection.
    pub fn host(&self) -> &Host {
        &self.host
    }

    pub fn transport(&self) -> &TransportRef {
        &self.transport
    }

    /// The range Loop had in this song, seconds, if it had one here.
    pub fn loop_range(&self) -> Option<(f64, f64)> {
        let state = self.transport.state();
        let range = state.loop_range.filter(|range| Some(*range) != self.left_loop)?;
        Some((state.rate.seconds(range.start).0, state.rate.seconds(range.end).0))
    }

    /// Everyone else's devices, and what each is doing.
    pub fn others(&self) -> Vec<Device> {
        self.host
            .session()
            .devices()
            .iter()
            .filter(|device| device.author != self.who.author)
            .cloned()
            .collect()
    }

    /// Record through `recorder` (the engine's) from now on.
    pub fn set_recorder(&mut self, recorder: std::sync::Arc<dyn Recording + Send + Sync>) {
        let (tell, told) = std::sync::mpsc::channel::<(Author, sync::Version, history::NewStep)>();
        let engine = recorder.clone();
        // Ends with this window. Without it the engine's history has no
        // steps of this window's; nothing else waits for it.
        let telling = std::thread::Builder::new()
            .name("steps-told".into())
            .spawn(move || told.iter().for_each(|(by, version, step)| engine.tell_step(by, &version, step)));
        self.telling = telling.is_ok().then_some(tell);
        self.recorder = Some(recorder);
    }

    /// How many steps an undo could take back, since the song was opened.
    pub(crate) fn depth(&self) -> i64 {
        self.steps.depth()
    }

    /// Every step made in this window, oldest first.
    #[must_use]
    pub fn steps(&self) -> &[crate::steps::Line] {
        self.steps.lines()
    }

    /// The last of everyone's steps in the song's shared history.
    #[must_use]
    pub fn everyones_steps(&self) -> Vec<project::SharedStep> {
        self.project.steps(0, 2 * project::STEPS_PAGE).steps
    }

    /// What the last undo or redo here left alone, and whose it is now, in a
    /// line: `Kept Carter's Kick volume`.
    #[must_use]
    pub fn kept_theirs(&self) -> Option<String> {
        let project::Skipped { by, what } = self.project.skipped()?;
        let whose = self
            .name_of(by)
            .map_or_else(|| "somebody else's".to_owned(), |name| format!("{name}'s"));
        let what = if what.is_empty() { "newer change".to_owned() } else { short(&what) };
        Some(format!("Kept {whose} {what}"))
    }

    /// What of this window's work somebody else's took the place of since
    /// this was last asked, in a line.
    #[must_use]
    pub fn take_replaced(&self) -> Option<String> {
        let project::Replaced { by, what, deleted } = self.project.take_replaced().pop()?;
        let who = self.name_of(by).unwrap_or_else(|| "Somebody else".to_owned());
        let what = short(&what);
        Some(if deleted {
            format!("{what} is back: {who} was working on it")
        } else {
            format!("{who} changed the same: {what}")
        })
    }

    /// Whoever is here whose copy writes as `peer`.
    pub(crate) fn name_of(&self, peer: u64) -> Option<String> {
        let session = self.host.session();
        let device = session.devices().iter().find(|device| device.author.peer() == peer)?;
        Some(session.person(device.author.person)?.name.clone())
    }

    /// The time steps are made by, seconds.
    #[must_use]
    pub fn clock(&self) -> i64 {
        self.clock
    }

    /// What runs apart from the window's frames, for a thread to hold.
    /// None without an engine in this process.
    pub fn apart(&self) -> Option<Apart> {
        self.recorder.clone().map(|engine| self.apart_on(engine))
    }

    /// Whether the session's rule lets this window's person do what needs
    /// `needed`.
    ///
    /// # Errors
    /// The rule's refusal.
    pub fn may(&self, needed: Option<session::Permission>) -> Result<(), Refusal> {
        needed.map_or(Ok(()), |needed| Ok(self.host.session().check(self.who.author, needed)?))
    }

    /// Whether `action` may be done while the show is on, if it is.
    fn unlocked(&self, action: &Action) -> Result<(), Refusal> {
        let locked = self.recorder.as_ref().and_then(|engine| engine.locked(action));
        locked.map_or(Ok(()), Err)
    }

    /// The same, with the engine given (a control socket's, whose window
    /// may hold none).
    pub fn apart_on(&self, engine: std::sync::Arc<dyn Recording + Send + Sync>) -> Apart {
        Apart {
            project: self.project.clone(),
            shared: self.shared.clone(),
            engine,
            by: self.who.author,
            host: self.host.clone(),
            at_window: self.at_window.clone(),
            song: self.song(),
            open: self.song.clone(),
            preparation: self.preparation.clone(),
            layout: self.layout.clone(),
            long: None,
        }
    }

    /// A step made apart ([`Apart::run`]) on `song` since `before`: sent to
    /// everyone, as one made here is. Of a song no longer open, nothing is.
    /// `called`: what it's known by, when not by what it changed.
    pub fn stepped_apart(&mut self, song: u64, before: sync::Version, way: crate::steps::Way, called: Option<String>) {
        if song == self.song() {
            self.way = way;
            self.known_by(called);
            self.stepped(before);
            self.known_by(None);
        }
    }

    /// What the next step made is known by; none: by what it changes.
    pub(crate) fn known_by(&mut self, called: Option<String>) {
        self.called = called;
    }

    /// Run what only the engine serves (`edit.*`, `comp_analysis.*`, or a
    /// project edit it must have first) on the engine in this process, as
    /// this person. Refused as not served without one.
    pub fn serve(&self, action: Action) -> Result<Option<Value>, Refusal> {
        match &self.recorder {
            Some(engine) => engine.serve(Request {
                by: self.who.author,
                action,
            }),
            None => Err(ActionError::NotServed {
                name: action.name().to_string(),
            }
            .into()),
        }
    }

    /// Clips launched as one (a shut folder's): all on the same beat, or
    /// none of them.
    pub(crate) fn launch_clips(&self, actions: &[clip_grid::ClipLaunchAction]) -> Result<(), Refusal> {
        for action in actions.iter().map(|action| Action::from(*action)) {
            self.may(action.needs())?;
            self.unlocked(&action)?;
        }
        let engine = self.recorder.as_ref().ok_or(clip_grid::ClipLaunchError::Elsewhere)?;
        engine.launch_clips(actions, self.who.author)
    }

    /// The route the player hears on this input, with its delay.
    pub fn monitor_description(&self, track: track::TrackId) -> Option<String> {
        self.recorder.as_ref()?.monitor_description(track)
    }

    /// The sound card's open input channels, by name: none without the
    /// engine's recorder here.
    pub fn input_names(&self) -> Vec<String> {
        self.recorder.as_ref().map(|recorder| recorder.input_names()).unwrap_or_default()
    }

    /// The devices a track can record from, each with whether it's open:
    /// none without the engine's recorder here.
    pub fn input_devices(&self) -> Vec<(String, bool)> {
        self.recorder.as_ref().map(|recorder| recorder.input_devices()).unwrap_or_default()
    }

    /// The computer's MIDI ports in device order, listed `again` or as
    /// last listed: none before they open, or without the engine's
    /// recorder here.
    pub fn midi_ports(&self, again: bool) -> Option<mixer::ListedPorts> {
        self.recorder.as_ref().and_then(|recorder| recorder.midi_ports(again))
    }

    /// `action`, a MIDI input or output set by its number alone with the
    /// port at that number beside it: the engine's rule
    /// (`studio_engine::Engine::run`), for what this copy does itself.
    pub(crate) fn name_ports(&self, action: Action) -> Action {
        match action {
            Action::Mixer(
                change @ (mixer::MixerAction::SetInput { port: None, .. } | mixer::MixerAction::SetMidiOutput { port: None, .. }),
            ) => Action::Mixer(self.midi_ports(false).unwrap_or_default().named(change)),
            other => other,
        }
    }

    /// Whether the engine's recorder is recording.
    pub fn recording(&self) -> bool {
        self.recorder.as_ref().is_some_and(|recorder| recorder.recording())
    }

    /// Frames this Studio has sent, ever.
    pub fn sent(&self) -> u64 {
        self.host.sent()
    }

    pub(crate) fn hold_mixer(&mut self, hands: Vec<automation_writing::UnderWay>) {
        if self.mixer_hands != hands {
            self.mixer_hands = hands;
            self.presence_changed = true;
        }
    }

    /// What this person has open outside the arrangement, for the others.
    pub(crate) fn show_open(&mut self, open: Vec<session::Open>) {
        if self.open != open {
            self.open = open;
            self.presence_changed = true;
        }
    }

    /// Our presence as it is now.
    pub fn presence(&self) -> Presence {
        Presence {
            timeline: self.timeline.presence.clone(),
            mixer: self.mixer_hands.clone(),
            pointer: self.pointer.map(|pointer| Pointer {
                tool: self.tool,
                ..pointer
            }),
            playhead: self.playhead,
            gesture: self.gesture.clone(),
            midi: self.midi_selection.clone(),
            // Studio has no chart page of its own: Keyflow's are theirs.
            chart: session::chart_presence::ChartPresence::default(),
            looking: session::follow::Looking::at(&self.timeline.view, self.drawn),
            in_midi: self.in_midi.clone(),
            open: self.open.clone(),
            // Given by its own action, and kept by the session.
            seat: None,
            claims: self.claims.said(),
        }
    }

    // ── the one way anything is done ─────────────────────────────────────

    /// Run one named action, as this person: a project action on our copy
    /// (its update to everyone), a timeline action on our presence and
    /// view, a transport action on the engine, a session action on who is
    /// here. A read answers with what it read. The session's rule decides
    /// first whether this person may.
    /// Every action is one `action.run` span: its name, where it came
    /// from and whether it was done.
    pub fn execute(&mut self, request: Request, now_ms: f64) -> Result<Option<Value>, Refusal> {
        self.execute_timed(None, request, now_ms)
    }

    pub(crate) fn execute_timed(
        &mut self,
        edit: Option<crate::meter::EditTime>,
        request: Request,
        now_ms: f64,
    ) -> Result<Option<Value>, Refusal> {
        let span = tracing::info_span!("action.run", action = %request.action.name(), source = self.source.get().word(), outcome = tracing::field::Empty);
        let _entered = span.enter();
        // Undo in the middle of a drag takes back what the drag has done so
        // far: that's its step, and what the hand does next is another.
        let steps_back = matches!(request.action, Action::History(_));
        if steps_back && self.grouped.is_none() {
            self.let_go();
        }
        self.keep_apart(|| {
            if steps_back {
                return false;
            }
            let opens = matches!(
                request.action,
                Action::ProjectHistory(history::HistoryAction::BeginHistoryStep { .. })
            );
            opens || request.action.is_document_edit() || matches!(request.action, Action::Review(_))
        });
        let done = self.execute_here(edit, request, now_ms);
        span.record("outcome", if done.is_ok() { "done" } else { "refused" });
        done
    }

    fn execute_here(&mut self, edit: Option<crate::meter::EditTime>, request: Request, now_ms: f64) -> Result<Option<Value>, Refusal> {
        let Request { by, action } = request;
        if by != self.who.author {
            // A window acts as its own person only.
            return Err(SessionError::NotHere { author: by }.into());
        }
        self.may(action.needs())?;
        self.unlocked(&action)?;
        let now = history::When((now_ms / 1_000.0) as i64);
        self.clock = now.0;
        self.way = crate::steps::Way::of(&action);
        if self.named.is_abandoned(now) {
            self.named = self.named.expire(now);
            self.end_step();
        }
        // Synchronous callers can read or undo the change immediately.
        if matches!(
            action,
            Action::Tuner(vocal_tuning::TuningRequest::AnalyseTakes { again: false, .. })
                | Action::ProjectHistory(history::HistoryAction::RestoreHistory { .. })
        ) && let Some(apart) = self.apart()
        {
            let ran = apart.run(action);
            if let Some(before) = ran.stepped_from {
                self.named = self.named.joined(now);
                self.stepped_apart(ran.song, before, ran.way, ran.called);
            }
            return ran.answer;
        }
        // What this copy has before a step of its own: the step alone is
        // sent to everyone after it.
        let before = self.shared.version();
        let action = self.name_ports(action);
        if let Some(project) = action.project() {
            let state = self.project.state();
            self.may_edit(&state, std::slice::from_ref(&project))?;
            let worked = claims::one_at_a_time(std::slice::from_ref(&project));
            let is_said = matches!(&project, ProjectAction::Comments(said) if said.is_an_agents());
            // The window owns this undo step. Give its caller the same
            // report as a standalone engine.
            let report = studio_engine::edit_report(&state, &project);
            let mut actions = studio_engine::with_following_edits(&state, vec![project]);
            if let Some(edit) = edit {
                edit.mark("document");
            }
            match actions.len() {
                1 => self.project.execute(actions.remove(0))?,
                _ => self.project.execute_all(actions)?,
            }
            if let Some(edit) = edit {
                edit.mark("document done");
            }
            self.named = self.named.joined(now);
            self.has_worked_on(&worked, now_ms);
            if is_said {
                self.said(before);
            } else {
                self.stepped(before);
            }
            return Ok(report);
        }
        let answer = |value: Result<Value, serde_json::Error>| Ok(Some(value.expect("our own values serialize")));
        match action {
            // A named tuning edit belongs to this copy's undo history,
            // just like a note dragged in the editor.
            Action::Tuning(action) => {
                let state = self.project.state();
                let edit = action.to_item_action(&state.items, |item| state.compings.get(project::lanes::Owner::Item(item)))?;
                let edit = project::ProjectAction::Item(edit);
                self.may_edit(&state, std::slice::from_ref(&edit))?;
                self.project.execute(edit)?;
                self.named = self.named.joined(now);
                self.stepped(before);
                Ok(None)
            }
            // Lower item commands against this person's copy. Sending them
            // to the engine would give the undo step to another author.
            Action::AudioItem(_) | Action::VideoItem(_) | Action::MidiItem(_) | Action::LightingItem(_) => {
                let state = self.project.state();
                let gone = match &action {
                    Action::MidiItem(edit) => edit.gone(&state.items, &state.tempo),
                    _ => Vec::new(),
                };
                let edits = match action {
                    Action::AudioItem(edit) => edit.to_item_actions(&state.items)?,
                    Action::VideoItem(edit) => edit.to_item_actions(&state.items)?,
                    Action::MidiItem(edit) => edit.to_item_actions(&state.items, &state.tempo)?,
                    Action::LightingItem(edit) => edit.to_item_actions(&state.items)?,
                    _ => unreachable!(),
                };
                let changes: Vec<_> = edits.into_iter().map(ProjectAction::from).collect();
                self.may_edit(&state, &changes)?;
                self.project.execute_all(studio_engine::with_following_edits(&state, changes))?;
                self.named = self.named.joined(now);
                self.stepped(before);
                Ok(studio_engine::notes_gone(&gone))
            }
            // What an agent says about the mix: said on this copy, under
            // its own name, and no step of this person's undo.
            Action::Review(ref ask) => {
                let engine = self.recorder.clone().ok_or_else(|| ActionError::NotServed {
                    name: action.name().to_string(),
                })?;
                let answer = engine.review_on(ask, &self.project)?;
                self.said(before);
                Ok(answer)
            }
            // The cue list by hand and the desk's presses: the engine's,
            // where the lights are played (and what's live there, read).
            // A preset loaded: read from the engine's library, and made as a
            // step of this copy, so this person's undo takes it back.
            Action::Presets(ref preset) if preset.loads() && self.recorder.is_some() => {
                let engine = self.recorder.as_ref().expect("looked at just now");
                let loaded = engine.work_out(self.project.state(), &action, &Stop::default())?;
                if !loaded.actions.is_empty() {
                    let actions = effect_keying::loaded(&self.project.state(), loaded.actions);
                    claims::unclaimed(&self.host, by, || self.project.state(), &actions)?;
                    self.project.execute_all(actions)?;
                    self.stepped(before);
                }
                Ok(Some(loaded.answer))
            }
            // Presets otherwise: the engine keeps the library.
            // So is where the lights go out, and what they're sent.
            Action::Hand(_)
            | Action::Playback(_)
            | Action::PlaybackRead(_)
            | Action::Presets(_)
            | Action::DmxOutputRead(_)
            | Action::LightsRead(_) => self.serve(action),
            // A chart edit is its chart item's MIDI written again (the song
            // laid out by it), as the engine does it: one step.
            Action::Chart(action) => {
                let edits = chart_editing::edit_song(&self.project.state(), &action)?;
                claims::unclaimed(&self.host, by, || self.project.state(), &edits)?;
                self.project.execute_all(edits)?;
                self.stepped(before);
                Ok(None)
            }
            Action::Timeline(timeline::TimelineAction::EditAutomationItem { edit }) => {
                let edits = timeline_view_model::automation_items::plan(&self.project.state(), &self.timeline.presence, edit)
                    .ok_or(timeline::TimelineError::NoItemCurve)?;
                self.execute_all(by, edits.into_iter().map(Action::AutomationItems).collect(), now_ms)?;
                Ok(None)
            }
            Action::Timeline(timeline::TimelineAction::CopyEnvelopePoints) => {
                let set = self
                    .timeline
                    .presence
                    .envelope_points
                    .as_ref()
                    .ok_or(timeline::TimelineError::NoEnvelopePoints)?;
                self.copied_points = Some(
                    timeline_view_model::envelope::Copied::of(&self.project.state(), set)
                        .ok_or(timeline::TimelineError::NoEnvelopePoints)?,
                );
                Ok(None)
            }
            Action::Timeline(timeline::TimelineAction::PasteEnvelopePoints) => {
                let copy = self.copied_points.as_ref().ok_or(timeline::TimelineError::NoEnvelopePoints)?;
                let action = copy
                    .paste_into(
                        &self.project.state(),
                        self.timeline.presence.envelope_points.as_ref().map_or(copy.id, |set| set.envelope),
                        self.timeline.presence.edit_cursor,
                    )
                    .ok_or(timeline::TimelineError::NoEnvelopePoints)?;
                self.execute_here(
                    edit,
                    Request {
                        by,
                        action: Action::Automation(action),
                    },
                    now_ms,
                )
            }
            Action::Timeline(timeline::TimelineAction::ShowLastTouched) => {
                let address = self.touched_control.clone().ok_or(timeline::TimelineError::NoTouchedControl)?;
                let state = self.project.state();
                let master = state.mode_owner(&address) == Some(automation::ModeOwner::Master);
                let parameter = crate::screen::parameter_at(&state, &address);
                let unwritten = state.unwritten(&address, parameter.as_ref());
                let action = timeline_view_model::envelope::reveal(&state, address, unwritten);
                if let Some(action) = action {
                    self.execute_here(
                        edit,
                        Request {
                            by,
                            action: Action::Automation(action),
                        },
                        now_ms,
                    )?;
                }
                self.timeline.view.automation = true;
                if master {
                    self.timeline.view.master = Some(true);
                }
                self.presence_changed = true;
                Ok(None)
            }
            Action::Timeline(action) => {
                let now = self.timeline.apply(&action)?;
                let was = std::mem::replace(&mut self.timeline, now);
                self.picks += u64::from(was.presence != self.timeline.presence);
                self.presence_changed = true;
                Ok(None)
            }
            // Stopping while recording ends the recording, its takes in (the
            // engine's rule for its own stop, kept for the window's).
            Action::Transport(transport::TransportAction::Stop) if self.recording() => {
                let stopped = self.record(recording::RecorderAction::StopRecording, by);
                // What still plays: a song gone on to, an outside player.
                let _ = self.transport.execute(transport::TransportAction::Stop);
                stopped
            }
            Action::Transport(action) => {
                // A range given here is this song's, the same seconds or not.
                if matches!(action, transport::TransportAction::SetLoopRange { .. }) {
                    self.left_loop = None;
                }
                Ok(self.transport.execute(action).map(|()| None)?)
            }
            Action::Recorder(step) => self.record(step, by),
            // The window's own: not the project's, not sent to anyone.
            // A history step is this person's undo, so it's kept on this
            // window's own copy: what it groups (an agent's batch, a
            // script's run) its undo takes back as one. Its name, marks and
            // restores are the session's (the engine's).
            Action::ProjectHistory(begin @ history::HistoryAction::BeginHistoryStep { .. }) => {
                self.named = self.named.apply(&begin, history::By::default(), now)?;
                let group = self.named.open_step().expect("a step just begun");
                self.project.begin_named_group(&group.name);
                self.grouped.get_or_insert_with(|| (before, std::time::Instant::now()));
                Ok(None)
            }
            Action::ProjectHistory(end @ history::HistoryAction::EndHistoryStep { discard_if_exclusive, .. }) => {
                self.named = self.named.apply(&end, history::By::default(), now)?;
                // Said to the agent ending it: whether an undo now takes back
                // its edits and nothing else.
                let GroupedEdits { agents, persons } = self.grouped_edits;
                self.end_step();
                // No window gesture can land between ending this step and its undo.
                let discarded = discard_if_exclusive && agents && !persons;
                if discarded {
                    self.way = crate::steps::Way::Undo;
                    self.project.execute(ProjectAction::History(project::HistoryAction::Undo))?;
                    self.stepped(before);
                }
                Ok(Some(
                    serde_json::json!({ "undo_is_this_step": agents && !persons, "discarded": discarded }),
                ))
            }
            Action::Workspace(action) => {
                self.workspace = self.workspace.apply(&action)?;
                Ok(None)
            }
            Action::Arrangement(action) => {
                self.arrangement = self.arrangement.apply(&action)?;
                Ok(None)
            }
            Action::MidiEditor(action) => {
                self.midi_view = self.midi_view.apply(&action)?;
                // The roll moved by our own hand: it follows no longer.
                if let midi_editor::MidiEditorAction::SetMidiCamera { camera } = action
                    && camera.map_or_else(
                        || self.host.followed_in_midi(by.person).is_some(),
                        |camera| self.followed_in_midi(camera.item).is_some(),
                    )
                {
                    self.does_here(by, session::SessionAction::Follow { whom: None })?;
                }
                Ok(None)
            }
            // A selection is made against the item it names, as the
            // engine's rule makes it, and sent as our presence.
            Action::MidiSelection(action) => {
                self.midi_selection = select_midi(&self.midi_selection, &self.project.state().items, &action)?;
                self.presence_changed = true;
                Ok(None)
            }
            Action::Session(action) => {
                let _ = now_ms;
                match action {
                    session::SessionAction::Claim { .. }
                    | session::SessionAction::ReleaseClaim { .. }
                    | session::SessionAction::BreakClaim { .. } => self.act_on_claims(action)?,
                    action => self.does_here(by, action)?,
                }
                Ok(None)
            }
            Action::Sync(action) => Ok(self.host.sync(action).map(|()| None)?),
            Action::Connection(action) => {
                self.host.connect(action)?;
                answer(serde_json::to_value(self.host.status()))
            }
            Action::Read(ReadAction::GetProject) => answer(serde_json::to_value(self.project.state())),
            Action::Read(ReadAction::GetTracks) => answer(serde_json::to_value(self.project.state().track_lines())),
            Action::Read(ReadAction::GetItems {
                tracks,
                from,
                to,
                limit,
                every_lane,
            }) => answer(serde_json::to_value(
                self.project.state().items_between(&tracks, from, to, limit, every_lane),
            )),
            Action::Read(ReadAction::ListSteps { offset, limit }) => answer(serde_json::to_value(
                self.project.steps(offset, limit.unwrap_or(project::STEPS_PAGE)),
            )),
            Action::Read(ReadAction::GetTransport) => answer(serde_json::to_value(self.transport.state())),
            Action::Read(ReadAction::GetSession) => answer(serde_json::to_value(self.host.session())),
            Action::Read(ReadAction::ListActions) => answer(Ok(studio_engine::catalog())),
            other => Err(ActionError::NotServed {
                name: other.name().to_string(),
            }
            .into()),
        }
    }

    fn record(&mut self, step: recording::RecorderAction, by: Author) -> Result<Option<Value>, Refusal> {
        let Some(recorder) = self.recorder.clone() else {
            return Err(ActionError::NotServed {
                name: Action::Recorder(step).name().to_string(),
            }
            .into());
        };
        let starts = match step {
            recording::RecorderAction::CaptureRecent { track } => {
                return self.placed_here(|copy, make| recorder.capture(copy, track, by, make));
            }
            recording::RecorderAction::RestartRecording => {
                let from = recorder.restart(by).map_err(Refusal::Recording)?;
                return Ok(Some(from.into()));
            }
            recording::RecorderAction::StartRecording | recording::RecorderAction::RecordAnyway => true,
            recording::RecorderAction::StopRecording => false,
            recording::RecorderAction::ToggleRecording => !recorder.recording(),
        };
        if !starts {
            return self.end_recording(&*recorder, by);
        }
        let mode = mode_of_start(
            self.project.state().recording.mode,
            self.transport.state().looping,
            self.timeline.presence.time_selection,
        );
        let from = recorder
            .start(mode, by, step == recording::RecorderAction::RecordAnyway)
            .map_err(Refusal::Recording)?;
        Ok(Some(from.into()))
    }

    /// End the recording, its takes in as one step on this window's own
    /// copy: the next undo takes back the recording, not the edit before
    /// it. A copy that refuses them leaves them to the engine's.
    fn end_recording(&mut self, recorder: &(dyn Recording + Send + Sync), by: Author) -> Result<Option<Value>, Refusal> {
        self.placed_here(|copy, make| recorder.finish(copy, by, make))
    }

    /// What `places` has recorded, made on this window's own copy as one
    /// step of its undo.
    fn placed_here(
        &mut self,
        places: impl FnOnce(
            (ProjectState, Option<u64>),
            &mut dyn FnMut(Vec<ProjectAction>) -> Option<sync::Version>,
        ) -> Result<Value, recording::RecordingError>,
    ) -> Result<Option<Value>, Refusal> {
        let copy = (self.project.state(), self.host.document());
        let before = self.shared.version();
        let make = &mut |actions| match self.project.execute_all(actions) {
            Ok(()) => {
                // Told before a song switch that waits for this goes on.
                self.stepped(before.clone());
                Some(self.shared.version())
            }
            Err(why) => {
                tracing::warn!(%why, "this window's copy refused the takes: put in the engine's");
                None
            }
        };
        let answer = places(copy, make);
        answer.map(Some).map_err(Refusal::Recording)
    }

    /// Run several named project actions as this person, as one step (one
    /// update, one undo). One action is [`Studio::execute`]; any action
    /// that isn't the project's is refused as not served together.
    pub fn execute_all(&mut self, by: Author, actions: Vec<Action>, now_ms: f64) -> Result<(), Refusal> {
        if actions.len() == 1 {
            let action = actions.into_iter().next().expect("one");
            return self.execute(Request { by, action }, now_ms).map(drop);
        }
        if by != self.who.author {
            return Err(SessionError::NotHere { author: by }.into());
        }
        let mut project = Vec::with_capacity(actions.len());
        let session = self.host.session();
        for action in actions {
            if let Some(needed) = action.needs() {
                session.check(by, needed)?;
            }
            self.unlocked(&action)?;
            let name = action.name().to_string();
            let action = self.name_ports(action);
            project.push(action.project().ok_or(ActionError::NotServed { name })?);
        }
        if project.is_empty() {
            return Ok(());
        }
        self.keep_apart(|| true);
        let state = self.project.state();
        self.may_edit(&state, &project)?;
        let worked = claims::one_at_a_time(&project);
        let project = studio_engine::with_following_edits(&state, project);
        let before = self.shared.version();
        self.project.execute_all(project)?;
        self.has_worked_on(&worked, now_ms);
        self.clock = (now_ms / 1_000.0) as i64;
        self.way = crate::steps::Way::New;
        self.stepped(before);
        Ok(())
    }

    /// Counted up each time something was selected in this window: not when
    /// what was selected went from the song, nor for [`Studio::take_selection`].
    pub(crate) const fn picks(&self) -> u64 {
        self.picks
    }

    /// Whether `selected` is of a song this window has nothing of yet: its
    /// copy is empty until the engine's first exchange.
    pub(crate) fn awaits_song_of(&self, selected: &timeline::Presence) -> bool {
        let selects = !selected.tracks.is_empty() || !selected.items.is_empty();
        selects && self.project().tracks.all().is_empty()
    }

    /// `selected` in another of this person's windows, here too. False when
    /// it was already.
    pub(crate) fn take_selection(&mut self, selected: timeline::Presence) -> bool {
        let is_new = self.timeline.presence != selected;
        if is_new {
            self.timeline.presence = selected;
            self.presence_changed = true;
        }
        is_new
    }

    /// `made`, a new track, is to be the one selected: what is now is again
    /// once an undo takes it back.
    pub fn leave_selection_for(&mut self, made: track::TrackId) {
        self.selected_before.insert(made, self.timeline.presence.tracks.clone());
    }

    /// Where our pointer is, or none when it's left the arrangement. Not
    /// an action: it changes many times a frame and is sent at a steady
    /// rate ([`Studio::send_presence`]).
    pub fn point(&mut self, pointer: Option<Pointer>) {
        if self.pointer != pointer {
            self.pointer = pointer;
            self.presence_changed = true;
        }
    }

    /// What this person is doing in the MIDI editor: sent with the pointer,
    /// at its rate; none while no editor is open.
    pub fn is_in_midi(&mut self, doing: Option<session::in_midi::InMidi>) {
        if self.in_midi != doing {
            self.in_midi = doing;
            self.presence_changed = true;
        }
    }

    /// The part of MIDI item `item` that whoever this person follows sees:
    /// what our roll shows too. None when they've another item open.
    #[must_use]
    pub fn followed_in_midi(&self, item: item::ItemId) -> Option<session::in_midi::Looks> {
        let theirs = self.host.followed_in_midi(self.who.author.person)?;
        theirs.looks.filter(|looks| theirs.item == item && looks.is_somewhere())
    }

    /// Whether a hand is dragging in the arrangement.
    #[must_use]
    pub fn gesturing(&self) -> bool {
        self.gesture.is_some()
    }

    /// The tool our pointer would take up and what we're in the middle of
    /// in the arrangement: sent with the pointer, at its rate.
    pub fn hold(&mut self, tool: timeline::Tool, gesture: Option<timeline::Gesture>) {
        if (self.tool, &self.gesture) != (tool, &gesture) {
            self.tool = tool;
            self.gesture = gesture;
            self.presence_changed = true;
        }
    }

    /// Shut every top-level folder (old Studio's window: a session opens as
    /// its families, one row each, `daw-view/src/folds.rs` `tops: true` at
    /// 6985ad98f), the folders the golden template shows shut on open at
    /// any depth (each drum's mics, the bass, the keys…), and a chart's
    /// folder (its row the whole chart, its tracks its parts: #1139), each
    /// the first time this window sees it: opened by hand, it stays open.
    fn shut_on_open(&mut self, project: &ProjectState) {
        let version = self.shared.version();
        if self.shut_looked.as_ref() == Some(&version) {
            return;
        }
        self.shut_looked = Some(version);
        let shut = shut_on_open(project, &SHUT_ON_OPEN, &mut self.shut_once);
        if !shut.is_empty() {
            let mut view = self.timeline.clone();
            for track in shut {
                if let Ok(next) = view.apply(&timeline::TimelineAction::FoldTrack { track, folded: true }) {
                    view = next;
                }
            }
            self.timeline = view;
            self.presence_changed = true;
        }
    }

    /// A finger's drag begins or ends: what it sets is one undo, and each
    /// move is still sent at once, so it's heard as it goes (a history step
    /// holds its edits back until it closes). In a step open already it's
    /// that step's.
    pub fn drag(&mut self, on: bool) {
        if on {
            self.hand.get_or_insert(crate::steps::By::of(self.source.get()));
            self.keep_apart(|| true);
        } else {
            self.let_go();
            self.hand = None;
        }
    }

    /// Whether a hand holds something now: a drag, or a key that nudges.
    pub(crate) fn in_hand(&self) -> bool {
        self.hand.is_some()
    }

    /// An edit is about to be made (`edits`). In the middle of a drag, one of
    /// the hand's joins its step; an agent's is a step of its own, and what
    /// the hand does after it another: one undo would take back both.
    pub(crate) fn keep_apart(&mut self, edits: impl FnOnce() -> bool) {
        let Some(hand) = self.hand else { return };
        let hands = hand == crate::steps::By::of(self.source.get());
        // The hand's next move, in the step it holds open: nothing to do.
        if self.grouped.is_some() || hands == self.dragging.is_some() || !edits() {
            return;
        }
        if hands {
            self.dragging = Some(self.shared.version());
            self.project.begin_group();
        } else {
            self.let_go();
        }
    }

    /// The step a drag holds open ends. A knob only pressed has changed
    /// nothing: it's no step, as it's no undo.
    fn let_go(&mut self) {
        let (Some(began), Some(hand)) = (self.dragging.take(), self.hand) else {
            return;
        };
        self.project.end_group();
        if self.shared.version() == began {
            return;
        }
        self.way = crate::steps::Way::New;
        self.made(hand);
        let project::Latest { project, current } = self.project.latest();
        // Read later, it's described when that's done ([`Studio::prune`]).
        self.prune_behind |= !current;
        if current {
            self.read_steps(&project);
        }
    }

    /// The history step open on this copy ended: one undo from here, and
    /// sent to everyone.
    fn end_step(&mut self) {
        self.project.end_group();
        // A drag still on goes on after it in a step of its own.
        self.dragging = None;
        let GroupedEdits { agents, persons } = std::mem::take(&mut self.grouped_edits);
        if let Some((opened, _)) = self.grouped.take() {
            if agents || persons {
                self.way = crate::steps::Way::New;
                self.made(if agents { crate::steps::By::Agent } else { crate::steps::By::You });
            }
            self.host.announce_since(opened);
            self.prune();
        }
    }

    /// A step of our own made since `before`: sent to everyone and the
    /// timeline pruned to it; while a history step is open, held, and sent
    /// with the rest when it closes (or once it's been open
    /// [`HOLD_AT_MOST`], so one never closed doesn't keep it from them).
    fn stepped(&mut self, before: sync::Version) {
        if self.grouped.is_some() && self.shared.version() != before {
            match self.source.get() {
                Source::Socket | Source::AgentPointer => self.grouped_edits.agents = true,
                Source::Window | Source::Key | Source::Menu | Source::YourTool => self.grouped_edits.persons = true,
            }
        }
        match self.grouped.clone() {
            Some((_, since)) if since.elapsed() < HOLD_AT_MOST => return,
            Some((opened, _)) => {
                self.host.announce_since(opened);
                self.grouped = Some((self.shared.version(), std::time::Instant::now()));
            }
            None => {
                if self.dragging.is_none() && self.shared.version() != before {
                    self.made(crate::steps::By::of(self.source.get()));
                    if let Some(called) = self.called.take() {
                        self.steps.last_is_called(called);
                    }
                }
                self.host.announce_since(before);
            }
        }
        self.prune();
    }

    /// An agent said something about the mix since `before`: sent to
    /// everyone, and no step of this window's (its undo doesn't take it back).
    fn said(&mut self, before: sync::Version) {
        // While a history step is open it's sent with the rest of it.
        if self.grouped.is_none() {
            self.host.announce_since(before);
        }
        self.prune();
    }

    /// `by` made a step, or went through the undo: listed when the song
    /// after it is read ([`Studio::read_steps`]).
    fn made(&mut self, by: crate::steps::By) {
        let way = std::mem::take(&mut self.way);
        self.taken_back = way == crate::steps::Way::Undo;
        self.steps.made(by, way, self.clock);
        self.steps.last_is_agents(self.agent.clone());
    }

    /// Whose step `way` would go through ([`crate::steps::Steps::ahead`]).
    pub(crate) fn step_ahead(&self, way: &crate::steps::Way) -> Option<Option<std::sync::Arc<str>>> {
        self.steps.ahead(way)
    }

    /// The steps made since the song was last read, described by what they
    /// changed, and told to the engine's history.
    fn read_steps(&mut self, project: &ProjectState) {
        // What an open step holds is one step, when it ends.
        if self.grouped.is_some() || self.dragging.is_some() {
            return;
        }
        let told = self.steps.read(project, self.clock);
        let Some(telling) = self.telling.as_ref().filter(|_| !told.is_empty()) else {
            return;
        };
        let (person, device) = (self.who.author.person.0, self.who.author.device.0);
        for crate::steps::Told {
            by,
            agent,
            words,
            kind,
            track,
        } in told
        {
            let agents = by == crate::steps::By::Agent;
            let step = history::NewStep {
                by: history::By { person, device },
                label: match agent {
                    Some(name) => format!("{words} ({name})"),
                    None if agents => format!("{words} (agent)"),
                    None => words,
                },
                kind,
                track,
                when: history::When(self.clock),
                ..history::NewStep::default()
            };
            // Its thread is gone only with this window.
            let _ = telling.send((self.who.author, self.shared.version(), step));
        }
    }

    /// Drop from our selection and view what's no longer in the project.
    fn prune(&mut self) {
        let project::Latest { project, current } = self.project.latest();
        self.prune_behind = !current;
        if current {
            self.shut_on_open(&project);
            self.read_steps(&project);
        }
        // An undo took back the new track selected: what was before it.
        if current && self.taken_back {
            while let [gone] = self.timeline.presence.tracks[..]
                && project.tracks.get(gone).is_none()
                && let Some(before) = self.selected_before.remove(&gone)
            {
                self.timeline.presence.tracks = before;
                self.presence_changed = true;
            }
        }
        let mut pruned = self.timeline.prune(
            |track| project.tracks.get(track).is_some(),
            |item| project.items.get(item).is_some(),
            |mark| project.marks.markers().iter().any(|m| m.id == mark) || project.marks.regions().iter().any(|r| r.id == mark),
        );
        if current && let Some(set) = &mut pruned.presence.envelope_points {
            let env = project.automation.get(set.envelope);
            let known: std::collections::BTreeSet<_> = env
                .filter(|env| env.visible)
                .into_iter()
                .flat_map(|env| env.point_ids.iter())
                .collect();
            set.ids.retain(|id| known.contains(id));
            if set.ids.is_empty() {
                pruned.presence.envelope_points = None;
            }
        }
        if pruned != self.timeline {
            self.timeline = pruned;
            self.presence_changed = true;
        }
    }

    // ── frames ───────────────────────────────────────────────────────────

    /// Take in what arrived: changes to the project, versions to answer,
    /// others' presence. Someone new is told who we are.
    pub fn receive(&mut self, now_ms: f64) -> Arrived {
        self.clock = (now_ms / 1_000.0) as i64;
        let arrived = self.host.receive(now_ms);
        self.end_recording_over();
        self.heard += (arrived.frames + arrived.joined.len()) as u64;
        if arrived.changed || self.prune_behind {
            self.prune();
        }
        arrived
    }

    /// This window's recording once it's over by itself (a punch's
    /// post-roll played out, a disk full) ends here, as a stop would.
    fn end_recording_over(&mut self) {
        let by = self.who.author;
        let Some(recorder) = self.recorder.clone().filter(|recorder| recorder.over(by)) else {
            return;
        };
        if let Err(why) = self.end_recording(&*recorder, by) {
            tracing::warn!(%why, "a recording that was over wasn't ended as it should be");
        }
    }

    /// Our presence as the others are told it.
    fn told_presence(&mut self) -> Presence {
        let mut presence = self.presence();
        if self.private_selection.as_ref() == Some(&presence.timeline) {
            presence.timeline = timeline::Presence::default();
        } else {
            self.private_selection = None;
        }
        presence
    }

    /// Send of our presence what changed and has its turn
    /// ([`session::pace`]). Called at a steady rate (some sixty times a
    /// second), however often the pointer moves.
    pub fn send_presence(&mut self, now_ms: f64) {
        self.look_at_playhead(now_ms);
        self.look_at_claims(now_ms);
        self.keep_up();
        if !self.presence_changed {
            return;
        }
        let ours = self.told_presence();
        if let Some(presence) = self.pace.next(&ours, self.host.people(), now_ms) {
            self.host.set_presence(presence, now_ms);
        }
        self.presence_changed = !self.pace.has_said(&ours);
    }

    /// The arrangement is drawn this many pixels wide.
    pub fn is_drawn(&mut self, width: f64) {
        if self.drawn != width {
            self.drawn = width;
            self.presence_changed = true;
        }
    }

    /// Our own part in the session, which the window looks at again at once,
    /// as it does what others say.
    fn does_here(&mut self, by: Author, action: session::SessionAction) -> Result<(), SessionError> {
        self.host.act(by, action)?;
        self.heard += 1;
        Ok(())
    }

    /// The view kept to whoever this person follows, until they move it.
    fn keep_up(&mut self) {
        use session::follow::Next;
        let by = self.who.author;
        let (follows, theirs) = self.host.followed(by.person);
        let actions = match self.follower.next(follows, theirs, &self.timeline.view, self.drawn) {
            Next::Stay => return,
            Next::Go(actions) => actions,
            Next::LetGo(actions) => {
                // They're here, and following nobody goes round in no circle.
                let _: Result<(), _> = self.does_here(by, session::SessionAction::Follow { whom: None });
                actions
            }
        };
        for action in actions {
            if let Ok(next) = self.timeline.apply(&action) {
                self.timeline = next;
            }
        }
        self.presence_changed = true;
    }

    fn playhead_now(&self, now_ms: f64) -> session::Playhead {
        let state = self.transport.state();
        let time::Seconds(seconds) = state.rate.seconds(state.position_at(self.transport.now()));
        session::Playhead {
            playing: state.playing,
            seconds,
            at_ms: now_ms,
            rate: state.play_rate,
        }
    }

    /// Our playhead, sent when it isn't where everyone works it out to be:
    /// started, stopped, moved, or at another speed.
    fn look_at_playhead(&mut self, now_ms: f64) {
        let here = self.playhead_now(now_ms);
        let expected = self.playhead.unwrap_or(session::Playhead {
            playing: false,
            seconds: 0.0,
            at_ms: now_ms,
            rate: here.rate,
        });
        if here.playing != expected.playing
            || here.rate != expected.rate
            || (here.seconds - expected.seconds_at(now_ms)).abs() > PLAYHEAD_OFF
        {
            self.playhead = Some(here);
            self.presence_changed = true;
        }
    }

    /// Now and then (every two seconds): say who we are and what we have,
    /// so newcomers see us and anything lost is sent again, and forget
    /// whoever has gone quiet. Playing, where we are now: who has just
    /// come, or has another clock, goes by when it reaches them.
    pub fn heartbeat(&mut self, now_ms: f64) {
        self.playhead = Some(self.playhead_now(now_ms)).filter(|here| here.playing).or(self.playhead);
        let ours = self.told_presence();
        self.host.set_presence(self.pace.all(&ours, now_ms), now_ms);
        self.host.heartbeat(now_ms);
    }
}

/// How a recording started from the window goes, the project set to `set`:
/// round the time selection with the transport repeating over one, a take a
/// pass (REAPER's loop recording); punched in on the time selection as it is
/// now (where it was set, with none) when a punch is asked for; otherwise
/// from where it starts.
pub(crate) fn mode_of_start(set: recording::RecordMode, repeating: bool, selection: Option<timeline::Range>) -> recording::RecordMode {
    use recording::RecordMode as M;
    match (set, selection) {
        (_, Some(timeline::Range { start, end })) if repeating => M::Loop { start, end },
        (M::Punch { .. }, Some(timeline::Range { start, end })) => M::Punch { start, end },
        (M::Punch { start, end }, None) => M::Punch { start, end },
        (M::Normal | M::Loop { .. }, _) => M::Normal,
    }
}

/// `selection` after `action`, made against the content of the item it
/// names (`midi_selection`'s rule; nothing selected needs no item).
fn select_midi(
    selection: &midi_selection::MidiSelection,
    items: &item::Items,
    action: &midi_selection::SelectionAction,
) -> Result<midi_selection::MidiSelection, Refusal> {
    let content = match action.item() {
        Some(id) => {
            let found = items.get(id).ok_or(midi_item::MidiItemError::NoSuchItem { id })?;
            midi_item::MidiItem::of(found).ok_or(midi_item::MidiItemError::NotMidi { id })?
        }
        None => midi_item::MidiItem::new(),
    };
    Ok(selection.apply(&content, action)?)
}

/// A project action as the named action it is, for [`Studio::execute`].
/// `None` for an old slot action (`fx`): the table names effects as
/// `effects.*` now, and no screen sends one.
pub fn named(action: ProjectAction) -> Option<Action> {
    Some(match action {
        ProjectAction::Track(action) => action.into(),
        ProjectAction::Item(action) => action.into(),
        ProjectAction::Tempo(action) => action.into(),
        ProjectAction::Marker(action) => action.into(),
        ProjectAction::Routing(action) => action.into(),
        ProjectAction::Mixer(action) => action.into(),
        ProjectAction::Group(action) => action.into(),
        ProjectAction::Snapshot(action) => action.into(),
        ProjectAction::Fx(_) => return None,
        ProjectAction::Effects(action) => action.into(),
        ProjectAction::EffectsMove(action) => action.into(),
        ProjectAction::Automation(action) => action.into(),
        ProjectAction::Lanes(action) => action.into(),
        ProjectAction::Takes(action) => action.into(),
        ProjectAction::Recording(action) => action.into(),
        ProjectAction::Timebase(action) => action.into(),
        ProjectAction::History(action) => action.into(),
        ProjectAction::Revert(action) => action.into(),
        ProjectAction::Editing(action) => action.into(),
        ProjectAction::Fixture(action) => action.into(),
        ProjectAction::Patch(action) => action.into(),
        ProjectAction::Show(action) => action.into(),
        ProjectAction::TrackMarks(action) => action.into(),
        ProjectAction::PointsOfInterest(action) => action.into(),
        ProjectAction::Comments(action) => action.into(),
        ProjectAction::ScriptState(action) => action.into(),
        ProjectAction::ClipGrid(action) => action.into(),
        ProjectAction::MixVariants(action) => action.into(),
        ProjectAction::CompHolds(action) => action.into(),
        ProjectAction::SongKey(action) => action.into(),
        ProjectAction::SongChart(action) => action.into(),
        ProjectAction::Safety(action) => action.into(),
        ProjectAction::Declared(action) => action.into(),
        ProjectAction::SeekPreroll(action) => action.into(),
        ProjectAction::MidiChase(action) => action.into(),
        ProjectAction::SongTracks(action) => action.into(),
        ProjectAction::Palette(action) => action.into(),
        ProjectAction::Desk(action) => action.into(),
        ProjectAction::Levelers(action) => action.into(),
        ProjectAction::AutomationItems(action) => action.into(),
        ProjectAction::LiveTracks(action) => action.into(),
        ProjectAction::NoteMap(action) => action.into(),
        ProjectAction::Grouped { grouped } => Action::Grouped(project::Gesture::Gang { grouped }),
    })
}

/// The top-level folders the golden template shows shut on open, by name.
static SHUT_ON_OPEN: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| golden_template::golden().mix.order.shut);

/// Folders at the top level or one level down, named in `names` (any case,
/// at any depth), or holding the whole of a chart (an item of their own
/// with its text), that `seen` hasn't had yet, now in it. A folder with the
/// whole song in it stays open, and those in it are the top level: shut, the
/// song would be one row.
fn shut_on_open(project: &ProjectState, names: &[String], seen: &mut std::collections::HashSet<track::TrackId>) -> Vec<track::TrackId> {
    let tracks = project.tracks.all();
    let holds_chart = |track: track::TrackId| {
        project
            .items
            .on(track)
            .any(|item| item.data.contains_key(midi_conventions::chart::SOURCE))
    };
    let inside = |folder: Option<track::TrackId>| tracks.iter().filter(move |track| track.parent == folder);
    let mut top = None;
    loop {
        let mut rows = inside(top);
        let (Some(only), None) = (rows.next(), rows.next()) else { break };
        // A chart's row is the whole chart. Seen before, what's made in it
        // since isn't for this to shut.
        if inside(Some(only.id)).next().is_none() || holds_chart(only.id) || !seen.insert(only.id) {
            break;
        }
        top = Some(only.id);
    }
    let first_families: std::collections::HashSet<_> = inside(top).filter(|t| !seen.contains(&t.id)).map(|t| t.id).collect();
    tracks
        .iter()
        .filter(|track| inside(Some(track.id)).next().is_some())
        .filter(|track| {
            track.parent == top
                || track.parent.is_some_and(|id| first_families.contains(&id))
                || names.iter().any(|name| name.eq_ignore_ascii_case(track.name.trim()))
                || holds_chart(track.id)
        })
        .filter(|track| seen.insert(track.id))
        .map(|track| track.id)
        .collect()
}

#[cfg(test)]
mod shut_tests {
    use super::*;

    #[test]
    fn the_templates_shut_folders_shut_once_each() {
        let mut project = ProjectState::default();
        let (mix, inst, refs, drums, kick, sum) = (
            track::TrackId(1),
            track::TrackId(2),
            track::TrackId(3),
            track::TrackId(4),
            track::TrackId(5),
            track::TrackId(6),
        );
        project.tracks = track::Tracks::from_tracks(vec![
            track::Track::new(mix, "MIX BUS"),
            track::Track {
                parent: Some(mix),
                ..track::Track::new(inst, "INST BUS")
            },
            track::Track::new(refs, "References"),
            track::Track::new(drums, "Drums"),
            track::Track {
                parent: Some(drums),
                ..track::Track::new(kick, "Kick")
            },
            track::Track {
                parent: Some(kick),
                ..track::Track::new(sum, "Sum")
            },
        ]);
        let names = vec!["MIX BUS".to_owned(), "REFERENCES".to_owned()];
        let mut seen = std::collections::HashSet::new();
        assert_eq!(
            shut_on_open(&project, &names, &mut seen),
            [mix, drums, kick],
            "families and their main parts shut even when unnamed; leaves never fold"
        );
        assert!(
            shut_on_open(&project, &names, &mut seen).is_empty(),
            "once: opened again, it stays open"
        );
        for name in ["MIX BUS", "Kick", "Lead Harm", "Keys"] {
            assert!(
                SHUT_ON_OPEN.iter().any(|shut| shut == name),
                "the template's list has {name}: {:?}",
                *SHUT_ON_OPEN
            );
        }
    }

    /// A mix with one folder over all of it (a REAPER project's output
    /// headroom) opened as one row.
    #[test]
    fn a_folder_with_the_whole_song_in_it_stays_open() {
        let inside = |id: u64, name: &str, parent: Option<u64>| track::Track {
            parent: parent.map(track::TrackId),
            ..track::Track::new(track::TrackId(id), name)
        };
        let mut tracks = vec![
            inside(1, "Headroom", None),
            inside(2, "Drums", Some(1)),
            inside(3, "Kick", Some(2)),
            inside(4, "Vocals", Some(1)),
            inside(5, "Lead", Some(4)),
            inside(6, "Guide", Some(1)),
        ];
        let mut project = ProjectState {
            tracks: track::Tracks::from_tracks(tracks.clone()),
            ..ProjectState::default()
        };
        let mut seen = std::collections::HashSet::new();
        assert_eq!(
            shut_on_open(&project, &[], &mut seen),
            [track::TrackId(2), track::TrackId(4)],
            "a row for each family in it"
        );
        tracks.push(inside(7, "Snare", Some(6)));
        project.tracks = track::Tracks::from_tracks(tracks.clone());
        assert!(shut_on_open(&project, &[], &mut seen).is_empty(), "one made in it later stays open");
        tracks.push(inside(8, "Another", None));
        project.tracks = track::Tracks::from_tracks(tracks);
        assert!(
            shut_on_open(&project, &[], &mut seen).is_empty(),
            "nor does it shut when it isn't the only one any more"
        );
    }

    #[test]
    fn a_folder_holding_a_whole_chart_shuts_once() {
        let mut next = 100;
        let mut fresh = || {
            next += 1;
            next
        };
        let applied = chart_apply::apply(
            "Shut Test - Nobody\n#C 120bpm 4/4\n\nVS 2\n>C_4 r2.\nG\n",
            "Shut Test",
            &ProjectState::default(),
            &mut fresh,
        )
        .expect("lays out");
        let project = ProjectState::default().apply_all(&applied.actions).expect("takes it");
        let folder = project
            .tracks
            .all()
            .iter()
            .find(|track| track.name == chart_apply::midi::FOLDER)
            .expect("the chart's folder")
            .id;
        let mut seen = std::collections::HashSet::new();
        assert_eq!(shut_on_open(&project, &[], &mut seen), [folder], "shut: its row the whole chart");
        assert!(shut_on_open(&project, &[], &mut seen).is_empty(), "once");
    }
}
