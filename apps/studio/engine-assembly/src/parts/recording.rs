//! Recording: the recorder's steps, and what the tracks hear while it records.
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
    /// [`run`](Self::run)'s recording actions (its arms, as they were).
    pub(crate) fn run_recording(&self, action: &actions::Action, request: Asked) -> Result<Option<serde_json::Value>, actions::Refusal> {
        use actions::{Action, Refusal};
        match action {
            // Recording: started from where the transport is, stopped as one
            // step of takes.
            Action::Recorder(step) => self.run_recorder(*step, request.by).map_err(Refusal::Recording),
            _ => unreachable!("routed here by `run`"),
        }
    }

    /// Start, stop or toggle recording (`recording::RecorderAction`).
    /// Start records the armed tracks from the playhead (the punch's start,
    /// the loop's; playing from the pre-roll before it, the loop going
    /// round); stop stops the transport and puts the takes in the project
    /// as one step, moved earlier by the device's round trip and the
    /// project's own offset, on the lanes the take-lane policy gives. What
    /// it answers: the start (where playback went) or the takes.
    pub fn run_recorder(
        &self,
        action: recording::RecorderAction,
        by: session::Author,
    ) -> Result<Option<serde_json::Value>, recording::RecordingError> {
        if !self.recorder.state().recording() && !matches!(action, recording::RecorderAction::StopRecording) {
            self.home_before_recording();
        }
        let _step = self.recording_step();
        self.recorder_step(action, by)
    }

    /// Held from a stop's first look at which song is open until its takes
    /// are in it (and while takes left over are put back), and while another
    /// song takes the open one's place: two stops at once, or a song opened
    /// in the middle of one, each wait for it.
    pub(crate) fn recording_step(&self) -> std::sync::MutexGuard<'_, ()> {
        self.recording_step.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// [`run_recorder`](Self::run_recorder), [`recording_step`](Self::recording_step) held.
    fn recorder_step(
        &self,
        action: recording::RecorderAction,
        by: session::Author,
    ) -> Result<Option<serde_json::Value>, recording::RecordingError> {
        use recording::RecorderAction as A;
        let action = match (action, self.recorder.state().recording()) {
            (A::ToggleRecording, false) => A::StartRecording,
            (A::ToggleRecording, true) => A::StopRecording,
            (action, _) => action,
        };
        let state = self.project.state();
        let json = |value: Result<serde_json::Value, serde_json::Error>| Some(value.expect("our own values serialize"));
        match action {
            A::StartRecording | A::ToggleRecording => {
                let mode = state.recording.mode;
                Ok(json(serde_json::to_value(self.start_step(state, mode, by, false)?)))
            }
            A::StopRecording => {
                // The song it was recorded in, when another is open by now
                // (the setlist went on): the takes are that one's.
                let elsewhere = self.recorded_into_another();
                let home = if elsewhere { self.recorded_in() } else { None };
                let into = home.as_ref().map_or_else(|| state.clone(), SessionHistory::state);
                // The song's media folder: its own, when it isn't the one open.
                let folder = home
                    .as_ref()
                    .and_then(SessionHistory::folder)
                    .unwrap_or_else(|| self.media_folder_now());
                let compensation = self.compensation(into.recording.offset_frames);
                let stopped = self.placing(&into, (&folder, compensation), |context| self.recorder.stop(context));
                if !elsewhere {
                    let _ = self.move_transport(TransportAction::Stop);
                }
                self.hear_while_recording(false, &state);
                self.recording_by.lock().unwrap_or_else(PoisonError::into_inner).take();
                self.recording_in.lock().unwrap_or_else(PoisonError::into_inner).take();
                let done = stopped.map_err(recording::RecordingError::from)?;
                if elsewhere && home.is_none() {
                    // Never into the song open now. Its log stays: the takes
                    // go in when the song they're of opens.
                    return Err(recording::RecordingError::Write {
                        path: done.media.join(", "),
                        why: "the song it was recorded in is closed and doesn't open".into(),
                    });
                }
                self.put_in(&done, &into, home.as_ref(), by, "Record")?;
                if let Some(failed) = &done.failed {
                    // The takes up to there are in the song; that it stopped is said.
                    return Err(recording::RecordingError::Write {
                        path: failed.path.clone(),
                        why: failed.why.clone(),
                    });
                }
                Ok(Some(answer_of(&done)))
            }
        }
    }

    /// Start recording from a window with its own copy of the project, in
    /// `mode` whatever the project is set to: where playback goes, in
    /// seconds. The window ends it with
    /// [`finish_recording`](Self::finish_recording).
    ///
    /// # Errors
    /// The recorder's refusal; an input the open device hasn't got.
    pub fn start_recording(&self, mode: recording::RecordMode, by: session::Author) -> Result<f64, recording::RecordingError> {
        if !self.recorder.state().recording() {
            self.home_before_recording();
        }
        let _step = self.recording_step();
        self.start_step(self.project.state(), mode, by, true)
    }

    /// Recording started, [`recording_step`](Self::recording_step) held.
    fn start_step(
        &self,
        mut state: ProjectState,
        mode: recording::RecordMode,
        by: session::Author,
        window: bool,
    ) -> Result<f64, recording::RecordingError> {
        state.recording.mode = mode;
        let at = self.playhead();
        let ports = self.midi_ports();
        let armed: Vec<recorder::Armed> = state
            .mixer
            .strips()
            // Armed, and recording its input: monitor-only tracks
            // play through and write nothing.
            .filter(|(_, strip)| strip.records())
            .map(|(track, strip)| recorder::Armed {
                track,
                name: state.tracks.get(track).map(|track| track.name.clone()).unwrap_or_default(),
                // An armed track with no input chosen records the
                // sound card's first input (REAPER's default for a
                // new track): arming is enough to record.
                input: strip.input.unwrap_or(mixer::Input::Audio { channel: 0 }),
                port: state.mixer.ports(track).input.clone(),
                midi_slot: match strip.input {
                    Some(mixer::Input::Midi { device: Some(device), .. }) => {
                        midi_slot(ports.as_deref(), device, state.mixer.ports(track).input.as_ref())
                    }
                    _ => None,
                },
            })
            .collect();
        inputs_there(&armed, self.input_names().len())?;
        let signature = state.tempo.signature_at(time::Seconds(at));
        let bar_beats = f64::from(signature.numerator) * 4.0 / f64::from(signature.denominator.max(1));
        let beats = state.tempo.beats_at(time::Seconds(at));
        let measure_seconds = state.tempo.seconds_at(time::Beats(beats.0 + bar_beats)).0 - at;
        let (folder, song) = (self.media_folder_now(), self.session.folder());
        let mut named: Vec<String> = audio_item::sources(state.items.all()).map(str::to_owned).collect();
        named.extend(self.names_brought());
        let start = self
            .recorder
            .start(recorder::StartContext {
                settings: &state.recording,
                armed,
                at,
                measure_seconds,
                folder: &folder,
                song: song.as_deref(),
                named: &named,
                compensation: self.compensation(state.recording.offset_frames),
            })
            .map_err(recording::RecordingError::from)?;
        self.hear_while_recording(true, &state);
        *self.recording_in.lock().unwrap_or_else(PoisonError::into_inner) = Some((song, self.session.which().0));
        *self.recording_by.lock().unwrap_or_else(PoisonError::into_inner) = Some(RecordingBy { by, window, over_at: None });
        if let recording::RecordMode::Loop { start: from, end } = state.recording.mode {
            let _ = self.move_transport(TransportAction::SetLoopRange { start: from, end });
            let _ = self.move_transport(TransportAction::SetLooping { on: true });
        }
        use transport::Transport as _;
        let playing = self.transport.sent().playing;
        if !playing || start.play_from < at {
            let _ = self.move_transport(TransportAction::Seek { seconds: start.play_from });
        }
        if !playing {
            let _ = self.move_transport(TransportAction::Play);
        }
        Ok(start.play_from)
    }

    /// Stop the recording for a window with its own copy of the project,
    /// `project`: what its takes come to there, for the window to make as a
    /// step of its own (an undo is the copy's that made the step), and say so
    /// ([`takes_made`](Self::takes_made)); or that it couldn't
    /// ([`keep_handed`](Self::keep_handed)). What is another
    /// song's by now is put in that one, and nothing is left to make.
    ///
    /// # Errors
    /// Nothing recording; its files couldn't be read back.
    pub fn finish_recording(&self, project: &ProjectState, by: session::Author) -> Result<WorkedOut, recording::RecordingError> {
        let _step = self.recording_step();
        if self.recorded_into_another() {
            let answer = self.recorder_step(recording::RecorderAction::StopRecording, by)?;
            return Ok(WorkedOut {
                actions: Vec::new(),
                answer: answer.unwrap_or_default(),
            });
        }
        let folder = self.media_folder_now();
        let compensation = self.compensation(project.recording.offset_frames);
        let stopped = self.placing(project, (&folder, compensation), |context| self.recorder.stop(context));
        let _ = self.move_transport(TransportAction::Stop);
        self.hear_while_recording(false, &self.project.state());
        self.recording_by.lock().unwrap_or_else(PoisonError::into_inner).take();
        let song = self.recording_in.lock().unwrap_or_else(PoisonError::into_inner).take();
        let done = stopped.map_err(recording::RecordingError::from)?;
        if let Some(failed) = &done.failed {
            self.tell(format!("Recording stopped: {failed}. What was recorded until then is in its song."));
        }
        let (actions, answer) = (takes_of(&done, project), answer_of(&done));
        // The recording before this one: its step is here, or on its way.
        if let Err(why) = self.settle_handed(true) {
            tracing::error!(%why, "the takes before these couldn't be put in the song");
        }
        *self.handed.lock().unwrap_or_else(PoisonError::into_inner) = (!actions.is_empty()).then(|| Handed {
            done,
            by,
            song,
            at: std::time::Instant::now(),
            made: None,
        });
        Ok(WorkedOut { actions, answer })
    }

    /// The window has made the takes it was handed, its copy at `version`
    /// with them: they're in once this copy has that, undone since or not.
    pub fn takes_made(&self, version: sync::Version) {
        if let Some(handed) = self.handed.lock().unwrap_or_else(PoisonError::into_inner).as_mut() {
            handed.made = Some(version);
        }
    }

    /// The takes last handed to a window put in their song here: its copy
    /// refused them.
    ///
    /// # Errors
    /// The project's refusal.
    pub fn keep_handed(&self) -> Result<(), recording::RecordingError> {
        let _step = self.recording_step();
        self.settle_handed(true)
    }

    /// The log of the takes handed to a window let go once its step is in
    /// this copy; the takes put in their song when the window never made
    /// them. With `last` it's settled now: a step still on its way goes to
    /// its song by itself, whose log is there if it never comes.
    /// [`recording_step`](Self::recording_step) held.
    fn settle_handed(&self, last: bool) -> Result<(), recording::RecordingError> {
        let mut slot = self.handed.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(handed) = slot.as_ref() else { return Ok(()) };
        let elsewhere = handed.song.as_ref().is_some_and(|song| self.is_another(song));
        let made = handed
            .made
            .as_ref()
            .map(|version| !elsewhere && self.session.has(version) == std::task::Poll::Ready(true));
        let waits = match made {
            Some(here) => !here && !elsewhere,
            None => handed.at.elapsed() < HANDED_FOR,
        };
        if waits && !last {
            return Ok(());
        }
        let Some(Handed { done, by, song, .. }) = slot.take() else {
            return Ok(());
        };
        drop(slot);
        match made {
            Some(true) => self.session.once_written(move || done.placed()),
            Some(false) => {}
            None if elsewhere => {
                if let Some(home) = song.as_ref().and_then(|song| self.song_of(song)) {
                    self.put_in(&done, &home.state(), Some(&home), by, "Record")?;
                }
            }
            None => self.put_in(&done, &self.project.state(), None, by, "Record")?,
        }
        Ok(())
    }

    /// Before the song open is left for another: what a window was handed is
    /// settled, its step taken in first if it has come.
    pub(crate) fn settle_before_leaving(&self) {
        if self.handed.lock().unwrap_or_else(PoisonError::into_inner).is_none() {
            return;
        }
        self.session_host.receive(now_seconds() as f64 * 1_000.0);
        if let Err(why) = self.keep_handed() {
            tracing::error!(%why, "a recording's takes couldn't be put in the song being left");
        }
    }

    /// Whether the recording `by`'s window started is over (a punch's
    /// post-roll played out, its files can't be written): for the window to
    /// end now, as a stop would.
    pub fn recording_is_over(&self, by: session::Author) -> bool {
        let started = *self.recording_by.lock().unwrap_or_else(PoisonError::into_inner);
        let recording::Recorder::Recording { recording } = self.recorder.state() else {
            return false;
        };
        started.is_some_and(|started| started.window && started.by == by)
            && !self.recorder.is_cut()
            && !self.recorded_into_another()
            && (self.recorder.failed() || recording.post_roll_done(self.playhead()))
    }

    /// Whether a recording that is over is left to the window that started
    /// it for now: one that is closed or stuck has [`WINDOW_ENDS`].
    fn left_to_window(&self) -> bool {
        let at = self.playhead();
        let recording::Recorder::Recording { recording } = self.recorder.state() else {
            return false;
        };
        let since = recording.stop_at.filter(|_| recording.post_roll_done(at)).unwrap_or(at);
        let mut started = self.recording_by.lock().unwrap_or_else(PoisonError::into_inner);
        started.as_mut().filter(|started| started.window).is_some_and(|started| {
            let over = *started.over_at.get_or_insert(since);
            (at - over).abs() < WINDOW_ENDS
        })
    }

    /// How much earlier a take goes than it was heard. What was heard while
    /// recording came out late by the device's output latency and by the
    /// graph's (the plug-in latency it compensates): the take moves by both.
    fn compensation(&self, manual_frames: i32) -> recording::Compensation {
        let latency = self
            .device
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_device()
            .status()
            .latency;
        recording::Compensation {
            input_frames: latency.input_frames,
            output_frames: latency.output_frames.saturating_add(self.latency().unwrap_or(0)),
            manual_frames,
        }
    }

    fn media_folder_now(&self) -> PathBuf {
        PathBuf::from(self.media_folder.lock().unwrap_or_else(PoisonError::into_inner).clone())
    }

    /// `place` given what it takes to place takes in the project `into`,
    /// its media in `folder`.
    fn placing<T>(
        &self,
        into: &ProjectState,
        (folder, compensation): (&Path, recording::Compensation),
        place: impl FnOnce(recorder::StopContext<'_>) -> T,
    ) -> T {
        let mut next_item = into.items.all().iter().map(|item| item.id.0).max().unwrap_or(0);
        let mut next_lane = into
            .compings
            .all()
            .iter()
            .flat_map(|owned| owned.comping.lanes().iter().map(|lane| lane.id.0))
            .max()
            .unwrap_or(0);
        let mut next_comp = into
            .compings
            .all()
            .iter()
            .flat_map(|owned| owned.comping.comps().iter().map(|comp| comp.id.0))
            .max()
            .unwrap_or(0);
        // A MIDI device plugged in since the recording started.
        let ports = self.midi_ports();
        place(recorder::StopContext {
            folder,
            compensation,
            policy: into.recording.lanes,
            lanes: &|track| into.compings.get(Owner::Track(track)).cloned().unwrap_or_default(),
            items: &|track| into.items.on(track).cloned().collect(),
            next_item: &mut || {
                next_item += 1;
                item::ItemId(next_item)
            },
            next_lane: &mut || {
                next_lane += 1;
                comping::LaneId(next_lane)
            },
            next_comp: &mut || {
                next_comp += 1;
                comping::CompId(next_comp)
            },
            ticks: &|seconds| (into.tempo.beats_at(time::Seconds(seconds)).0 * midi_item::TICKS_PER_QUARTER as f64).round() as i64,
            midi_slot: &|device, port| midi_slot(ports.as_deref(), device, port),
        })
    }

    /// The song being recorded into, by its folder: to put its takes in
    /// while another is open.
    fn recorded_in(&self) -> Option<SessionHistory> {
        let song = self.recording_in.lock().unwrap_or_else(PoisonError::into_inner).clone()?;
        self.song_of(&song)
    }

    fn song_of(&self, (folder, _): &SongOf) -> Option<SessionHistory> {
        self.session.song(folder.as_ref()?).unwrap_or_else(|why| {
            tracing::error!(%why, "the song recorded in doesn't open: its takes are placed when it does");
            None
        })
    }

    /// A recording's takes put in its song (`home`, else the one open) as
    /// one step, and its log let go once the song's history has them on
    /// disk (never waited for here: a full or a slow disk). A track taken
    /// away while it recorded comes back for its take.
    fn put_in(
        &self,
        done: &recorder::Done,
        into: &ProjectState,
        home: Option<&SessionHistory>,
        by: session::Author,
        called: &str,
    ) -> Result<(), recording::RecordingError> {
        let actions = takes_of(done, into);
        if !actions.is_empty() {
            let refused = |why: ProjectError| recording::RecordingError::Write {
                path: done.media.join(", "),
                why: why.to_string(),
            };
            match home {
                Some(song) => {
                    song.execute_all(&actions).map_err(refused)?;
                }
                None => {
                    self.project.execute_all(actions).map_err(refused)?;
                    self.record(by, vec!["recorder.stop_recording".into()], Some(called.into()));
                }
            }
        }
        let done = done.clone();
        home.unwrap_or(&self.session).once_written(move || done.placed());
        Ok(())
    }

    /// The takes of recordings that never stopped (Studio ended while they
    /// ran), put in the song now open: asked as each opens.
    pub(crate) fn recover_recordings(&self) {
        let _step = self.recording_step();
        let Some(song) = self.session.folder().filter(|_| !self.recorder.state().recording()) else {
            return;
        };
        for left in recorder::left_over(&song) {
            let state = self.project.state();
            let folder = self.media_folder_now();
            // Its own compensation, from its log.
            let Some(done) = self.placing(&state, (&folder, recording::Compensation::default()), |context| left.place(context)) else {
                continue;
            };
            // The app ended between putting them in and letting the log go.
            // Or they're only in memory yet (a full disk).
            if is_in(&done, &state) {
                self.session.once_written(move || done.placed());
                continue;
            }
            match self.put_in(&done, &state, None, session::Author::LOCAL, "Recovered recording") {
                Ok(()) => {
                    tracing::warn!(
                        recording.takes = done.takes.len(),
                        recording.media = done.media.join(", "),
                        "a recording cut short by the app ending is back in its song"
                    );
                    self.tell(format!("A recording cut short is back in this song: {}.", done.media.join(", ")));
                }
                Err(why) => tracing::error!(%why, "a recording cut short by the app ending couldn't be put back in its song"),
            }
        }
    }

    /// Armed MIDI tracks on auto hear their input while recording.
    pub(crate) fn hear_while_recording(&self, recording: bool, state: &ProjectState) {
        let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        mix.live.recording = recording;
        mix.live.follow(state);
        mix.follow_inputs(state);
    }

    /// A recording that ends by itself, stopped as one step of whoever
    /// started it, as their stop would have: a punch's post-roll played
    /// out, the files can't be written any more (a full disk), or another
    /// song is open. Asked on every tick ([`link_tick`](Self::link_tick));
    /// nothing while it goes on.
    pub(crate) fn recording_over(&self) {
        // Another song taking this one's place sees to them itself.
        if let Ok(_step) = self.recording_step.try_lock()
            && let Err(why) = self.settle_handed(false)
        {
            tracing::error!(%why, "a recording's takes couldn't be put in the song");
        }
        let recording::Recorder::Recording { recording } = self.recorder.state() else {
            return;
        };
        // Cut where the next song lands: it records till then.
        if self.recorder.cutting() {
            return;
        }
        let elsewhere = self.recorded_into_another();
        let because = if elsewhere {
            "another song is open"
        } else if self.recorder.is_cut() {
            "its song was opened again"
        } else if recording.post_roll_done(self.playhead()) {
            "the post-roll played out"
        } else if self.recorder.failed() {
            "its files can't be written"
        } else {
            return;
        };
        // Ended by the window that started it, whose undo takes it back.
        if !elsewhere && !self.recorder.is_cut() && self.left_to_window() {
            return;
        }
        let expected = recording.post_roll_done(self.playhead());
        match self.stop_if_recording() {
            None => return,
            Some(Ok(_)) => {
                tracing::info!(recording.stop = because, "recording stopped by itself");
                if !expected {
                    self.tell(format!(
                        "Recording stopped: {because}. What was recorded until then is in its song."
                    ));
                }
            }
            Some(Err(why)) => {
                tracing::warn!(%why, recording.stop = because, "recording stopped by itself, not as it should");
                self.tell(format!("Recording stopped: {because}. {why}"));
            }
        }
        if elsewhere {
            // Not looked for as it opened, this one still recording.
            self.recover_recordings();
        }
    }

    /// Stop the recording under way, as whoever started it; none when there
    /// is none (stopped by somebody else just now).
    fn stop_if_recording(&self) -> Option<Result<Option<serde_json::Value>, recording::RecordingError>> {
        let _step = self.recording_step();
        if !self.recorder.state().recording() {
            return None;
        }
        let by = self
            .recording_by
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .map_or(session::Author::LOCAL, |started| started.by);
        Some(self.recorder_step(recording::RecorderAction::StopRecording, by))
    }

    fn recorded_into_another(&self) -> bool {
        // Neither waits for the session, which a save or an open holds: this
        // is asked every few milliseconds.
        let recorded = self.recording_in.lock().unwrap_or_else(PoisonError::into_inner);
        recorded.as_ref().is_some_and(|song| self.is_another(song))
    }

    fn is_another(&self, (folder, document): &SongOf) -> bool {
        self.session.which().0 != *document && (folder.is_none() || self.session.folder() != *folder)
    }

    /// Stop a recording under way, its takes put in the song: before this
    /// song is left for another, and before the app ends.
    pub(crate) fn stop_before_leaving(&self) {
        if let Some(Err(why)) = self.stop_if_recording() {
            tracing::warn!(%why, "recording stopped as the song was left, not as it should");
        }
        self.settle_before_leaving();
    }

    /// Whether a recording is under way, and where.
    pub fn recorder_state(&self) -> recording::Recorder {
        self.recorder.state()
    }
}

/// Who started the recording under way, and whether from a window with its
/// own copy of the project, which is to end it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RecordingBy {
    by: session::Author,
    window: bool,
    /// The playhead when it was first seen to be over.
    over_at: Option<f64>,
}

/// Takes handed to a window to put in, not seen in this copy yet.
pub(crate) struct Handed {
    done: recorder::Done,
    by: session::Author,
    /// The song they're of.
    song: Option<SongOf>,
    at: std::time::Instant,
    /// The window's copy once it made them.
    made: Option<sync::Version>,
}

/// The song a recording is of: its folder, if it has one, and its document.
pub(crate) type SongOf = (Option<PathBuf>, u64);

/// How long after its recording is over a window has to end it, in seconds
/// played: one that is closed or stuck must not leave it running.
const WINDOW_ENDS: f64 = 0.5;

/// How long a window has to make the takes it was handed.
const HANDED_FOR: std::time::Duration = std::time::Duration::from_secs(3);

/// What `done`'s takes come to in the project `into`. A track taken away
/// while it recorded comes back for its take.
fn takes_of(done: &recorder::Done, into: &ProjectState) -> Vec<ProjectAction> {
    let of_take = |action: &recorder::TakeAction| match action {
        recorder::TakeAction::Lanes { track, action } => ProjectAction::Lanes(project::lanes::LaneAction {
            owner: Owner::Track(*track),
            action: action.clone(),
        }),
        recorder::TakeAction::Item(action) => ProjectAction::Item(action.clone()),
    };
    let taken: std::collections::BTreeSet<TrackId> = done.takes.iter().map(|take| take.track).collect();
    let gone = done
        .tracks
        .iter()
        .filter(|(track, _)| taken.contains(track) && into.tracks.get(*track).is_none());
    gone.map(|(track, name)| {
        ProjectAction::Track(track::TrackAction::AddTrack {
            track: track::Track::new(*track, name.clone()),
        })
    })
    .chain(done.actions.iter().map(of_take))
    .collect()
}

/// What a stop answers.
fn answer_of(done: &recorder::Done) -> serde_json::Value {
    serde_json::json!({
        "takes": done.takes,
        "media": done.media,
        "dropped_frames": done.dropped,
        "lost": done.lost,
    })
}

/// Every armed track's input is one of the `there` the open device has; a
/// device that doesn't name its inputs is taken at its word.
fn inputs_there(armed: &[recorder::Armed], there: usize) -> Result<(), recording::RecordingError> {
    let there = u32::try_from(there).unwrap_or(u32::MAX);
    let last = |armed: &recorder::Armed| match armed.input {
        mixer::Input::Audio { channel } => Some(channel + 1),
        mixer::Input::Stereo { channel } => Some(channel + 2),
        mixer::Input::Midi { .. } => None,
    };
    let missing = armed
        .iter()
        .find_map(|armed| last(armed).filter(|input| there > 0 && *input > there).map(|input| (armed, input)));
    match missing {
        Some((armed, input)) => Err(recording::RecordingError::NoSuchInput {
            track: armed.name.clone(),
            input,
            there,
        }),
        None => Ok(()),
    }
}

/// Whether `done`'s takes are in the song already: an item plays one of its
/// files, or has the same notes in the same place.
fn is_in(done: &recorder::Done, state: &ProjectState) -> bool {
    let plays = audio_item::sources(state.items.all()).any(|source| done.media.iter().any(|file| file == source));
    let placed = done.actions.iter().filter_map(|action| match action {
        recorder::TakeAction::Item(item::ItemAction::AddItem { item }) if item.kind == midi_item::KIND => Some(item),
        _ => None,
    });
    plays
        || placed.into_iter().any(|take| {
            state
                .items
                .on(take.track)
                .any(|item| (&item.kind, item.position, &item.data) == (&take.kind, take.position, &take.data))
        })
}

/// How long the recorder's writer may fall behind, in seconds of every
/// input recording at once.
pub(crate) const RECORD_HEADROOM: f64 = 10.0;

/// The input slot MIDI input `device` (kept as `port`) is open on, as the
/// recorder names it; none while it isn't there, or no ports are open.
fn midi_slot(ports: Option<&midi_ports::MidiPorts>, device: u8, port: Option<&mixer::MidiPort>) -> Option<u16> {
    crate::parts::midi::input_slot(ports?, device, port).and_then(|slot| u16::try_from(slot).ok())
}
