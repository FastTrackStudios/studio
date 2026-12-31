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

/// How long a measure is over the `measures` (one at least) before
/// `record_from`, seconds: the bars counted in, at their own tempo and
/// meter. Near the song's start, at the tempo there.
fn measure_before(tempo: &tempo_map::TempoMap, record_from: f64, measures: f64) -> f64 {
    use time::{Beats, Seconds};
    let measures = if measures > 0.0 { measures } else { 1.0 };
    let before = Seconds((record_from - 1e-6).max(0.0));
    let signature = tempo.signature_at(before);
    let quarters = f64::from(signature.numerator) * 4.0 / f64::from(signature.denominator.max(1)) * measures;
    let from = tempo.beats_at(Seconds(record_from)).0 - quarters;
    let seconds = if from < 0.0 {
        quarters * 60.0 / tempo.tempo_at(before)
    } else {
        record_from - tempo.seconds_at(Beats(from)).0
    };
    seconds / measures
}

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
        use recording::RecorderAction as A;
        if !self.recorder.state().recording() && !matches!(action, A::StopRecording | A::CaptureRecent { .. }) {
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
            (A::RestartRecording, _) => {
                let from = self.restart_step(by)?;
                return Ok(Some(from.into()));
            }
            (action, _) => action,
        };
        let state = self.project.state();
        let json = |value: Result<serde_json::Value, serde_json::Error>| Some(value.expect("our own values serialize"));
        match action {
            A::StartRecording | A::ToggleRecording | A::RecordAnyway | A::RestartRecording => {
                let mode = state.recording.mode;
                Ok(json(serde_json::to_value(self.start_step(
                    state,
                    (mode, None),
                    by,
                    false,
                    action == A::RecordAnyway,
                )?)))
            }
            A::CaptureRecent { track } => self.just_played(&state, track, by, &mut |_| None).map(Some),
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
                let ended = self.recorder.failed() || self.recorder.is_cut();
                let stopped = self.placing(&into, (&folder, compensation), |context| self.recorder.stop(context));
                // It had ended by itself (a full disk, a next song that didn't
                // open): the band plays on.
                if !elsewhere && !ended {
                    let _ = self.move_transport(TransportAction::Stop);
                }
                self.hear_while_recording(false, &state);
                self.click_as_set();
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

    /// What was just played on a track's MIDI input and on the armed audio
    /// ones, put in the song though nothing recorded it
    /// (`recorder::Recorder::capture_recent`, `capture_audio`): in a
    /// window's copy of it by `make`, as [`finish_recording`]'s takes, else
    /// here.
    ///
    /// # Errors
    /// Nothing was played, or none of it is kept; no track takes MIDI and
    /// none is armed; a file that can't be written; the project's refusal.
    ///
    /// [`finish_recording`]: Self::finish_recording
    pub fn capture_recent(
        &self,
        (project, document): (&ProjectState, Option<u64>),
        track: Option<TrackId>,
        by: session::Author,
        make: &mut dyn FnMut(Vec<ProjectAction>) -> Option<sync::Version>,
    ) -> Result<serde_json::Value, recording::RecordingError> {
        let _step = self.recording_step();
        if self.is_copy_of_open(project, document) {
            self.just_played(project, track, by, make)
        } else {
            self.just_played(&self.project.state(), track, by, &mut |_| None)
        }
    }

    /// [`capture_recent`](Self::capture_recent), the recording step held.
    fn just_played(
        &self,
        state: &ProjectState,
        track: Option<TrackId>,
        by: session::Author,
        make: &mut dyn FnMut(Vec<ProjectAction>) -> Option<sync::Version>,
    ) -> Result<serde_json::Value, recording::RecordingError> {
        let takes_midi = |strip: &mixer::Strip| matches!(strip.input, Some(mixer::Input::Midi { .. }));
        let ports = self.midi_ports();
        let armed = |track| armed_as(state, track, state.mixer.strip(track).input, ports.as_deref());
        let audio: Vec<recorder::Armed> = state
            .mixer
            .strips()
            .filter(|(id, strip)| strip.records() && !takes_midi(strip) && track.is_none_or(|track| track == *id))
            .map(|(id, _)| armed(id))
            .collect();
        let keys = match track {
            Some(track) => Some(track).filter(|track| audio.is_empty() && state.tracks.get(*track).is_some()),
            None => {
                let listening = |only_armed: bool| {
                    let mut strips = state.mixer.strips();
                    strips.find(|(_, strip)| takes_midi(strip) && (!only_armed || strip.records()))
                };
                listening(true).or_else(|| listening(false)).map(|(track, _)| track)
            }
        };
        let Some(track) = keys.or(audio.first().map(|armed| armed.track)) else {
            return Err(recording::RecordingError::NoMidiTrack);
        };

        let folder = self.media_folder_now();
        let compensation = self.compensation(state.recording.offset_frames);
        let played = keys.map(|track| {
            self.placing(state, (&folder, compensation), |context| {
                self.recorder.capture_recent(armed(track), self.playhead(), context)
            })
        });
        let (mut done, tempo, missed) = match played {
            Some(Ok(played)) => (Some(played.done), played.tempo, None),
            Some(Err(why)) => (None, None, Some(recording::RecordingError::from(why))),
            None => (None, None, None),
        };
        if !audio.is_empty() {
            // Beside the MIDI's, whose lanes and items are there by then.
            let with_keys = match &done {
                Some(done) => state.apply_all(&takes_of(done, state)?).ok(),
                None => None,
            };
            match self.audio_just_played(with_keys.as_ref().unwrap_or(state), audio, (&folder, compensation)) {
                Ok(heard) => {
                    done = Some(match done {
                        Some(done) => done.with(heard),
                        None => heard,
                    });
                }
                Err(why) if done.is_none() => return Err(why),
                Err(recording::RecordingError::NothingCaptured | recording::RecordingError::NothingKept) => {}
                Err(why) => self.tell(format!("The MIDI just played is in the song, the audio isn't: {why}")),
            }
        }
        let Some(done) = done else {
            return Err(missed.unwrap_or(recording::RecordingError::NothingCaptured));
        };
        // No log of it to let go of: the window's step is all of it.
        if make(takes_of(&done, state)?).is_none() {
            self.put_in(&done, &self.project.state(), None, by, CAPTURE)?;
        }
        Ok(serde_json::json!({ "track": track, "tempo": tempo, "media": done.media }))
    }

    /// What the armed `audio` tracks just heard, as takes in `into`.
    fn audio_just_played(
        &self,
        into: &ProjectState,
        audio: Vec<recorder::Armed>,
        (folder, compensation): (&Path, recording::Compensation),
    ) -> Result<recorder::Done, recording::RecordingError> {
        let (prefs, song) = (self.device_settings().recording, self.session.folder());
        let audio = called(audio, &prefs, song.as_deref());
        let with = recorder::CaptureContext {
            playhead: self.playhead(),
            depth: depth_of(&prefs),
            folder: self.take_folder(),
            named: &self.names_taken(into, song.as_deref()),
        };
        self.placing(into, (folder, compensation), |context| {
            self.recorder.capture_audio(&audio, &with, context)
        })
        .map_err(recording::RecordingError::from)
    }

    /// What was played on the MIDI inputs since it was last asked
    /// (`recorder::Recorder::played`): what step input writes.
    pub fn midi_played(&self, after: Option<u64>) -> (Vec<[u8; 3]>, u64) {
        self.recorder.played(after)
    }

    /// The notes being recorded now, for a window to draw as they're played.
    pub fn live_notes(&self) -> Vec<recording::LiveNote> {
        self.recorder.live_notes()
    }

    fn count_in(&self, span: Option<(time::Seconds, time::Seconds)>) {
        self.mix.lock().unwrap_or_else(PoisonError::into_inner).metronome.count_in(span);
    }

    /// The recording is over: the metronome clicks as it's set again.
    fn click_as_set(&self) {
        self.count_in(None);
        self.click_only_between(None);
    }

    /// What's being recorded thrown away, and recorded again from where it
    /// began: nothing of it goes in the song, and its files are put aside.
    ///
    /// # Errors
    /// Nothing recording, or what starting again refuses.
    pub fn restart_recording(&self, by: session::Author) -> Result<f64, recording::RecordingError> {
        let _step = self.recording_step();
        self.restart_step(by)
    }

    /// [`restart_recording`](Self::restart_recording), [`recording_step`](Self::recording_step) held.
    fn restart_step(&self, by: session::Author) -> Result<f64, recording::RecordingError> {
        let recording::Recorder::Recording { recording: false_start } = self.recorder.state() else {
            return Err(recording::RecordingError::NotRecording);
        };
        if self.recorded_into_another() {
            return Err(recording::RecordingError::NoRecorder {
                why: "it's the song before this one that's recorded: stop it first".into(),
            });
        }
        let state = self.project.state();
        let window = self
            .recording_by
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
            .is_some_and(|started| started.window);
        // Stopped before it's armed again: what plays past where it starts
        // is no part of the new take.
        let _ = self.move_transport(TransportAction::Stop);
        let folder = self.media_folder_now();
        let stopped = self.placing(&state, (&folder, recording::Compensation::default()), |context| {
            self.recorder.stop(context)
        });
        self.hear_while_recording(false, &state);
        self.click_as_set();
        self.recording_in.lock().unwrap_or_else(PoisonError::into_inner).take();
        let done = stopped.map_err(recording::RecordingError::from)?;
        put_aside(&folder, &done.media);
        done.placed();
        self.start_step(state, (false_start.mode, Some(false_start.recorded_from())), by, window, true)
    }

    /// Start recording from a window with its own copy of the project, in
    /// `mode` whatever the project is set to: where playback goes, in
    /// seconds. The window ends it with
    /// [`finish_recording`](Self::finish_recording).
    ///
    /// # Errors
    /// The recorder's refusal; an input the open device hasn't got; a song on
    /// another computer, whose takes would be here.
    pub fn start_recording(
        &self,
        mode: recording::RecordMode,
        by: session::Author,
        confirmed: bool,
    ) -> Result<f64, recording::RecordingError> {
        if self.config.heard_beside {
            // Its device is none: a take would be silence.
            return Err(recording::RecordingError::NoRecorder {
                why: "this window has only joined the song, and another Session has the inputs: record in that one".into(),
            });
        }
        if self.is_elsewhere() {
            return Err(recording::RecordingError::NoRecorder {
                why: "the song is on another computer".into(),
            });
        }
        if !self.recorder.state().recording() {
            self.home_before_recording();
        }
        let _step = self.recording_step();
        self.start_step(self.project.state(), (mode, None), by, true, confirmed)
    }

    /// The media the song names, or named: no take is given one's name.
    fn names_taken(&self, state: &ProjectState, song: Option<&Path>) -> Vec<String> {
        let mut named: Vec<String> = audio_item::sources(state.items.all()).map(str::to_owned).collect();
        named.extend(self.names_brought());
        named.extend(song.iter().flat_map(|song| names_in(&song.join(media::ASIDE))));
        named
    }

    /// Recording started from `at` seconds (none: where the playhead is),
    /// [`recording_step`](Self::recording_step) held.
    fn start_step(
        &self,
        mut state: ProjectState,
        (mode, at): (recording::RecordMode, Option<f64>),
        by: session::Author,
        window: bool,
        confirmed: bool,
    ) -> Result<f64, recording::RecordingError> {
        state.recording.mode = mode;
        let here = self.playhead();
        let at = at.unwrap_or(here);
        let ports = self.midi_ports();
        let armed: Vec<recorder::Armed> = state
            .mixer
            .strips()
            // Armed, and recording its input: monitor-only tracks
            // play through and write nothing.
            .filter(|(_, strip)| strip.records())
            .map(|(track, strip)| armed_as(&state, track, strip.input, ports.as_deref()))
            .collect();
        inputs_there(&armed, self.input_names().len())?;
        let prefs = self.device_settings().recording;
        recording::Recorder::check_space_below(self.space_for(&state), confirmed, u64::from(prefs.warn_minutes) * 60)?;
        let record_from = state.recording.mode.records_from(at);
        let measure_seconds = measure_before(&state.tempo, record_from, state.recording.pre_roll.lead_measures());
        let (folder, song) = (self.take_folder(), self.session.folder());
        if !prefs.folder.is_empty() && !folder.is_dir() {
            return Err(recording::RecordingError::Write {
                path: folder.display().to_string(),
                why: "Recording folder is unavailable".into(),
            });
        }
        let armed = called(armed, &prefs, song.as_deref());
        if let Some(path) = song.as_deref() {
            self.session
                .check_media_folder(path)
                .map_err(|why| recording::RecordingError::Write {
                    path: path.display().to_string(),
                    why: why.to_string(),
                })?;
        }
        let named = self.names_taken(&state, song.as_deref());
        let start = self
            .recorder
            .start_take(
                recorder::StartContext {
                    settings: &state.recording,
                    armed,
                    at,
                    measure_seconds,
                    folder: &folder,
                    song: song.as_deref(),
                    named: &named,
                    compensation: self.compensation(state.recording.offset_frames),
                },
                depth_of(&prefs),
            )
            .map_err(recording::RecordingError::from)?;
        self.hear_while_recording(true, &state);
        // The song's own click counts it in where it has one.
        let counted = state.recording.pre_roll.count_in && start.play_from < record_from && !chart_playback::has_its_own_click(&state);
        let span = |(from, to)| (time::Seconds(from), time::Seconds(to));
        let clicks = state.recording.click.between(start.play_from, record_from, measure_seconds);
        let counted = counted && state.recording.click != recording::ClickWhen::Recording;
        self.count_in(counted.then(|| span(clicks.unwrap_or((start.play_from, record_from)))));
        self.click_only_between(clicks.map(span));
        *self.recording_in.lock().unwrap_or_else(PoisonError::into_inner) = Some((song, self.session.which().0));
        *self.recording_by.lock().unwrap_or_else(PoisonError::into_inner) = Some(RecordingBy { by, window, over_at: None });
        if let recording::RecordMode::Loop { start: from, end } = state.recording.mode {
            let _ = self.move_transport(TransportAction::SetLoopRange { start: from, end });
            let _ = self.move_transport(TransportAction::SetLooping { on: true });
        }
        use transport::Transport as _;
        let playing = self.transport.sent().playing;
        if !playing || start.play_from < here {
            let _ = self.move_transport(TransportAction::Seek { seconds: start.play_from });
        }
        if !playing {
            let _ = self.move_transport(TransportAction::Play);
        }
        Ok(start.play_from)
    }

    /// Stop the recording for a window with its own copy of the project,
    /// `project` of `document`: its takes given to `make`, for the window to
    /// make there as a step of its own (an undo is the copy's that made the
    /// step), which says the copy's version with them, or none when it
    /// refused them. They're put in here then, and when the copy isn't of the
    /// song recorded in, or hasn't been filled with it yet.
    ///
    /// [`recording_step`](Self::recording_step) is held until they're in one
    /// of the two: a song left meanwhile never puts them in as well.
    ///
    /// # Errors
    /// Nothing recording; its files couldn't be read back; the project's
    /// refusal.
    pub fn finish_recording(
        &self,
        (project, document): (&ProjectState, Option<u64>),
        by: session::Author,
        make: &mut dyn FnMut(Vec<ProjectAction>) -> Option<sync::Version>,
    ) -> Result<serde_json::Value, recording::RecordingError> {
        let _step = self.recording_step();
        if self.recorded_into_another() || !self.is_copy_of_open(project, document) {
            let answer = self.recorder_step(recording::RecorderAction::StopRecording, by)?;
            return Ok(answer.unwrap_or_default());
        }
        let folder = self.media_folder_now();
        let compensation = self.compensation(project.recording.offset_frames);
        let ended = self.recorder.failed();
        let stopped = self.placing(project, (&folder, compensation), |context| self.recorder.stop(context));
        // A full disk ended it: the band plays on.
        if !ended {
            let _ = self.move_transport(TransportAction::Stop);
        }
        self.hear_while_recording(false, &self.project.state());
        self.click_as_set();
        self.recording_by.lock().unwrap_or_else(PoisonError::into_inner).take();
        let song = self.recording_in.lock().unwrap_or_else(PoisonError::into_inner).take();
        let done = stopped.map_err(recording::RecordingError::from)?;
        if let Some(failed) = &done.failed {
            self.tell(format!("Recording stopped: {failed}. What was recorded until then is in its song."));
        }
        let (mut actions, answer) = (takes_of(&done, project)?, answer_of(&done));
        actions.extend(self.into_slot(&actions, project));
        // The recording before this one: its step is here, or on its way.
        self.settle_handed(true);
        if actions.is_empty() {
            // Stopped before there was anything of it: nothing to come back.
            self.session.once_written(move || done.placed());
        } else if let Some(made) = make(actions) {
            *self.handed.lock().unwrap_or_else(PoisonError::into_inner) = Some(Handed { done, song, made });
        } else {
            self.put_in(&done, &self.project.state(), None, by, "Record")?;
        }
        Ok(answer)
    }

    /// Whether a window's copy, `project` of `document`, is of the song open
    /// here: one that hasn't followed to it yet isn't, nor one that has and
    /// is still empty.
    fn is_copy_of_open(&self, project: &ProjectState, document: Option<u64>) -> bool {
        let another = document.is_some() && document != self.session.which().1;
        let unfilled = project.tracks.all().is_empty() && !self.project.state().tracks.all().is_empty();
        !another && !unfilled
    }

    /// The log of the takes a window made on its copy let go once its step is
    /// in this one, undone since or not. With `last` it's settled now: a step
    /// still on its way goes to its song by itself, whose log is there if it
    /// never comes. [`recording_step`](Self::recording_step) held.
    fn settle_handed(&self, last: bool) {
        let mut slot = self.handed.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(handed) = slot.as_ref() else { return };
        let elsewhere = handed.song.as_ref().is_some_and(|song| self.is_another(song));
        let here = !elsewhere && self.session.has(&handed.made) == std::task::Poll::Ready(true);
        if !here && !elsewhere && !last {
            return;
        }
        let handed = slot.take();
        drop(slot);
        if let Some(Handed { done, .. }) = handed.filter(|_| here) {
            self.session.once_written(move || done.placed());
        }
    }

    /// Before the song open is left for another: what a window was handed is
    /// settled, its step taken in first if it has come.
    pub(crate) fn settle_before_leaving(&self) {
        // A window making them this moment has them made first.
        drop(self.recording_step());
        if self.handed.lock().unwrap_or_else(PoisonError::into_inner).is_none() {
            return;
        }
        self.session_host.receive(now_seconds() as f64 * 1_000.0);
        let _step = self.recording_step();
        self.settle_handed(true);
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

    pub(crate) fn space_for(&self, state: &ProjectState) -> Option<u64> {
        let channels: u64 = state
            .mixer
            .strips()
            .filter(|(_, s)| s.records())
            .map(|(_, s)| match s.input {
                Some(mixer::Input::Midi { .. }) => 0,
                Some(mixer::Input::Stereo { .. }) => 2,
                _ => 1,
            })
            .sum();
        if channels == 0 {
            return None;
        }
        let available = available_bytes(&self.take_folder())?;
        recording::take_seconds_left(
            available,
            self.config.rate.hz(),
            channels,
            depth_of(&self.device_settings().recording),
        )
    }

    fn take_folder(&self) -> PathBuf {
        let folder = self.device_settings().recording.folder;
        if folder.is_empty() {
            self.media_folder_now()
        } else {
            PathBuf::from(folder)
        }
    }

    pub(crate) fn media_folder_now(&self) -> PathBuf {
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
            tempo: &into.tempo,
            midi_merge: into.recording.midi_merge,
            input_quantize: into.recording.input_quantize,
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
        let mut actions = takes_of(done, into)?;
        if home.is_none() {
            actions.extend(self.into_slot(&actions, into));
        }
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
                    let step = match called {
                        CAPTURE => "recorder.capture_recent",
                        _ => "recorder.stop_recording",
                    };
                    self.record(by, vec![step.into()], Some(called.into()));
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
            let Some(done) = self.placing(&state, (&folder, recording::Compensation::default()), |context| {
                // Never into what's there: it may be there already.
                left.place(recorder::StopContext {
                    midi_merge: recording::MidiMerge::NewTake,
                    ..context
                })
            }) else {
                continue;
            };
            // The app ended between putting them in and letting the log go.
            // Or they're only in memory yet (a full disk).
            let done = marked_recovered(done);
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
                    self.tell(format!(
                        "A recording cut short is back in this song: {}. View > Takes keeps it or takes it away.",
                        done.media.join(", ")
                    ));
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
        self.recorder.follow_heard();
        // Another song taking this one's place sees to them itself.
        if let Ok(_step) = self.recording_step.try_lock() {
            self.settle_handed(false);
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
    pub(crate) fn stop_if_recording(&self) -> Option<Result<Option<serde_json::Value>, recording::RecordingError>> {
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

/// Takes a window put in its copy, not seen in this one yet.
pub(crate) struct Handed {
    done: recorder::Done,
    /// The song they're of.
    song: Option<SongOf>,
    /// The window's copy with them.
    made: sync::Version,
}

/// The song a recording is of: its folder, if it has one, and its document.
pub(crate) type SongOf = (Option<PathBuf>, u64);

/// How long after its recording is over a window has to end it, in seconds
/// played: one that is closed or stuck must not leave it running.
const WINDOW_ENDS: f64 = 0.5;

/// What a capture is called in the history.
const CAPTURE: &str = "Capture";

/// `track` as the recorder takes it, listening to `input`. One with none
/// chosen records the sound card's first (REAPER's default for a new
/// track): arming is enough to record.
fn armed_as(state: &ProjectState, track: TrackId, input: Option<mixer::Input>, ports: Option<&midi_ports::MidiPorts>) -> recorder::Armed {
    let port = state.mixer.ports(track).input.clone();
    recorder::Armed {
        track,
        name: state.tracks.get(track).map(|track| track.name.clone()).unwrap_or_default(),
        input: input.unwrap_or(mixer::Input::Audio { channel: 0 }),
        midi_slot: match input {
            Some(mixer::Input::Midi { device: Some(device), .. }) => midi_slot(ports, device, port.as_ref()),
            _ => None,
        },
        port,
    }
}

/// `armed` with what each one's file is called before its number, as `prefs`
/// has it.
fn called(armed: Vec<recorder::Armed>, prefs: &device_settings::RecordingDefaults, song: Option<&Path>) -> Vec<recorder::Armed> {
    let title = song.and_then(Path::file_name).map(|name| name.to_string_lossy().into_owned());
    let now = jiff::Zoned::now();
    let (date, time) = (now.strftime("%Y-%m-%d").to_string(), now.strftime("%H-%M").to_string());
    let call = |mut armed: recorder::Armed| {
        armed.name = prefs.take_name(device_settings::TakeNamed {
            track: &armed.name,
            song: title.as_deref().unwrap_or("Untitled"),
            date: &date,
            time: &time,
        });
        armed
    };
    armed.into_iter().map(call).collect()
}

/// What `done`'s takes come to in the project `into`. A track taken away
/// while it recorded comes back for its take. `into` is what `done` was
/// placed in.
///
/// # Errors
/// An edit of a MIDI item that isn't there as it was.
fn takes_of(done: &recorder::Done, into: &ProjectState) -> Result<Vec<ProjectAction>, recording::RecordingError> {
    // Each edit of a MIDI item is made of what the one before it left.
    let mut items = into.items.clone();
    let mut edited = |action: &midi_item::MidiItemAction| -> Result<Vec<ProjectAction>, String> {
        let edits = action.to_item_actions(&items, &into.tempo).map_err(|why| why.to_string())?;
        items.apply_each(&edits).map_err(|why| why.to_string())?;
        Ok(edits.into_iter().map(ProjectAction::Item).collect())
    };
    let mut made = Vec::new();
    for action in &done.actions {
        match action {
            recorder::TakeAction::Lanes { track, action } => made.push(ProjectAction::Lanes(project::lanes::LaneAction {
                owner: Owner::Track(*track),
                action: action.clone(),
            })),
            recorder::TakeAction::Item(action) => made.push(ProjectAction::Item(action.clone())),
            recorder::TakeAction::Midi(action) => made.extend(edited(action).map_err(|why| recording::RecordingError::Write {
                path: "the MIDI item recorded into".into(),
                why,
            })?),
        }
    }
    let taken: std::collections::BTreeSet<TrackId> = done.takes.iter().map(|take| take.track).collect();
    let gone = done
        .tracks
        .iter()
        .filter(|(track, _)| taken.contains(track) && into.tracks.get(*track).is_none());
    Ok(gone
        .map(|(track, name)| {
            ProjectAction::Track(track::TrackAction::AddTrack {
                track: track::Track::new(*track, name.clone()),
            })
        })
        .chain(made)
        .collect())
}

/// How takes are kept, as this computer is set.
pub(crate) fn depth_of(prefs: &device_settings::RecordingDefaults) -> recording::Depth {
    match (prefs.pcm16, prefs.pcm24) {
        (true, _) => recording::Depth::Pcm16,
        (false, true) => recording::Depth::Pcm24,
        (false, false) => recording::Depth::Float32,
    }
}

/// `done`'s takes marked as put back by themselves: somebody keeps them, or
/// takes them away.
fn marked_recovered(mut done: recorder::Done) -> recorder::Done {
    for action in &mut done.actions {
        if let recorder::TakeAction::Item(item::ItemAction::AddItem { item }) = action {
            item.data = recording::recovered(&item.data, true);
        }
    }
    done
}

/// A thrown away recording's `files` moved into `folder`'s own place for
/// what no song uses: never deleted.
fn put_aside(folder: &std::path::Path, files: &[String]) {
    for file in files {
        let from = folder.join(file);
        let (Some(beside), Some(name)) = (from.parent(), from.file_name()) else {
            continue;
        };
        let aside = beside.join(media::ASIDE);
        let moved = std::fs::create_dir_all(&aside).and_then(|()| std::fs::rename(&from, aside.join(name)));
        if let Err(why) = moved {
            tracing::warn!(%why, file, "a recording started again left its file where it was");
        }
    }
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
            state.items.on(take.track).any(|item| {
                let data = |item: &item::Item| recording::recovered(&item.data, false);
                (&item.kind, item.position, data(item)) == (&take.kind, take.position, data(take))
            })
        })
}

/// The files in `folder` and the folders in it; none when it isn't there.
fn names_in(folder: &std::path::Path) -> Vec<String> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().filter_map(Result::ok);
    entries
        .flat_map(|entry| {
            // A link isn't followed: it may lead round to here.
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                names_in(&entry.path())
            } else {
                vec![entry.file_name().to_string_lossy().into_owned()]
            }
        })
        .collect()
}

/// How long the recorder's writer may fall behind, in seconds of every
/// input recording at once.
pub(crate) const RECORD_HEADROOM: f64 = 10.0;

/// The input slot MIDI input `device` (kept as `port`) is open on, as the
/// recorder names it; none while it isn't there, or no ports are open.
fn midi_slot(ports: Option<&midi_ports::MidiPorts>, device: u8, port: Option<&mixer::MidiPort>) -> Option<u16> {
    crate::parts::midi::input_slot(ports?, device, port).and_then(|slot| u16::try_from(slot).ok())
}

/// Space available to this user, including when the take directory
/// hasn't been created yet.
pub(crate) fn available_bytes(folder: &std::path::Path) -> Option<u64> {
    #[cfg(unix)]
    {
        let mut path = folder;
        loop {
            match rustix::fs::statvfs(path) {
                Ok(stat) => return Some(stat.f_bavail.saturating_mul(stat.f_frsize)),
                Err(rustix::io::Errno::NOENT) => path = path.parent()?,
                Err(_) => return None,
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = folder;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempo_map::{TempoMap, TempoPoint, TimeSignature};

    /// Recorded from where the song goes from 120 to 60: the two bars
    /// counted in are at 120.
    #[test]
    fn a_pre_roll_is_as_long_as_the_bars_before_it() {
        let tempo = TempoMap::from_points(
            120.0,
            TimeSignature::COMMON,
            [TempoPoint::new(0.0, 120.0), TempoPoint::new(8.0, 60.0)],
        );
        assert!((measure_before(&tempo, 8.0, 2.0) - 2.0).abs() < 1e-9);
        assert!((measure_before(&tempo, 12.0, 1.0) - 4.0).abs() < 1e-9);
        assert!((measure_before(&tempo, 1.0, 1.0) - 2.0).abs() < 1e-9, "past the start");
    }
}
