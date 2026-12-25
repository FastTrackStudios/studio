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
                let signature = state.tempo.signature_at(time::Seconds(at));
                let bar_beats = f64::from(signature.numerator) * 4.0 / f64::from(signature.denominator.max(1));
                let beats = state.tempo.beats_at(time::Seconds(at));
                let measure_seconds = state.tempo.seconds_at(time::Beats(beats.0 + bar_beats)).0 - at;
                let folder = PathBuf::from(self.media_folder.lock().unwrap_or_else(PoisonError::into_inner).clone());
                let start = self
                    .recorder
                    .start(recorder::StartContext {
                        settings: &state.recording,
                        armed,
                        at,
                        measure_seconds,
                        folder: &folder,
                    })
                    .map_err(recording::RecordingError::from)?;
                self.hear_while_recording(true, &state);
                *self.recording_in.lock().unwrap_or_else(PoisonError::into_inner) = Some((self.session.folder(), self.session.document()));
                *self.recording_by.lock().unwrap_or_else(PoisonError::into_inner) = Some(by);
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
                Ok(json(serde_json::to_value(start.play_from)))
            }
            A::StopRecording => {
                let latency = self
                    .device
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .as_device()
                    .status()
                    .latency;
                // What was heard while recording came out late by the
                // device's output latency and by the graph's (the plug-in
                // latency it compensates): the take moves earlier by both.
                let graph = self.latency().unwrap_or(0);
                // The song it was recorded in, when another is open by now
                // (the setlist went on): the takes are that one's.
                let elsewhere = self.recorded_into_another();
                let home = if elsewhere { self.recorded_in() } else { None };
                let into = home.as_ref().map_or_else(|| state.clone(), SessionHistory::state);
                let compensation = recording::Compensation {
                    input_frames: latency.input_frames,
                    output_frames: latency.output_frames.saturating_add(graph),
                    manual_frames: into.recording.offset_frames,
                };
                let stopped = self.placing(&into, compensation, |context| self.recorder.stop(context));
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
                Ok(json(serde_json::to_value(serde_json::json!({
                    "takes": done.takes,
                    "media": done.media,
                    "dropped_frames": done.dropped,
                    "lost": done.lost,
                }))))
            }
        }
    }

    /// `place` given what it takes to place takes in the project `into`.
    fn placing<T>(
        &self,
        into: &ProjectState,
        compensation: recording::Compensation,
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
        // A MIDI device plugged in since the recording started.
        let ports = self.midi_ports();
        place(recorder::StopContext {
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
            ticks: &|seconds| (into.tempo.beats_at(time::Seconds(seconds)).0 * midi_item::TICKS_PER_QUARTER as f64).round() as i64,
            midi_slot: &|device, port| midi_slot(ports.as_deref(), device, port),
        })
    }

    /// The song being recorded into, by its folder: to put its takes in
    /// while another is open.
    fn recorded_in(&self) -> Option<SessionHistory> {
        let (folder, _) = self.recording_in.lock().unwrap_or_else(PoisonError::into_inner).clone()?;
        self.session.song(&folder?).unwrap_or_else(|why| {
            tracing::error!(%why, "the song recorded in doesn't open: its takes are placed when it does");
            None
        })
    }

    /// A recording's takes put in its song (`home`, else the one open) as
    /// one step, and its log let go once the song's history has them. A
    /// track taken away while it recorded comes back for its take.
    fn put_in(
        &self,
        done: &recorder::Done,
        into: &ProjectState,
        home: Option<&SessionHistory>,
        by: session::Author,
        called: &str,
    ) -> Result<(), recording::RecordingError> {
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
        let actions: Vec<ProjectAction> = gone
            .map(|(track, name)| {
                ProjectAction::Track(track::TrackAction::AddTrack {
                    track: track::Track::new(*track, name.clone()),
                })
            })
            .chain(done.actions.iter().map(of_take))
            .collect();
        if !actions.is_empty() {
            let refused = |why: ProjectError| recording::RecordingError::Write {
                path: done.media.join(", "),
                why: why.to_string(),
            };
            match home {
                Some(song) => {
                    song.execute_all(&actions).map_err(refused)?;
                    song.flush();
                }
                None => {
                    self.project.execute_all(actions).map_err(refused)?;
                    self.record(by, vec!["recorder.stop_recording".into()], Some(called.into()));
                    self.session.flush();
                }
            }
        }
        done.placed();
        Ok(())
    }

    /// The takes of recordings that never stopped (Studio ended while they
    /// ran), put in the song now open: asked as each opens.
    pub(crate) fn recover_recordings(&self) {
        if self.recorder.state().recording() || self.session.document_of_folder().is_none() {
            return;
        }
        let folder = PathBuf::from(self.media_folder.lock().unwrap_or_else(PoisonError::into_inner).clone());
        for left in recorder::left_over(&folder) {
            let state = self.project.state();
            // Its device's latency isn't known any more: placed as it was heard.
            let done = self.placing(&state, recording::Compensation::default(), |context| left.place(context));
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
        let recording::Recorder::Recording { recording } = self.recorder.state() else {
            return;
        };
        let because = if recording.post_roll_done(self.playhead()) {
            "the post-roll played out"
        } else if self.recorder.failed() {
            "its files can't be written"
        } else if self.recorded_into_another() {
            "another song is open"
        } else {
            return;
        };
        let by = self
            .recording_by
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .unwrap_or(session::Author::LOCAL);
        let expected = recording.post_roll_done(self.playhead());
        match self.run_recorder(recording::RecorderAction::StopRecording, by) {
            Ok(_) => {
                tracing::info!(recording.stop = because, "recording stopped by itself");
                if !expected {
                    self.tell(format!(
                        "Recording stopped: {because}. What was recorded until then is in its song."
                    ));
                }
            }
            Err(why) => {
                tracing::warn!(%why, recording.stop = because, "recording stopped by itself, not as it should");
                self.tell(format!("Recording stopped: {because}. {why}"));
            }
        }
    }

    fn recorded_into_another(&self) -> bool {
        let recorded = self.recording_in.lock().unwrap_or_else(PoisonError::into_inner);
        recorded.as_ref().is_some_and(|(_, document)| self.session.document() != *document)
    }

    /// Stop a recording under way, its takes put in the song: before this
    /// song is left for another, and before the app ends.
    pub(crate) fn stop_before_leaving(&self) {
        if !self.recorder.state().recording() {
            return;
        }
        let by = self
            .recording_by
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .unwrap_or(session::Author::LOCAL);
        if let Err(why) = self.run_recorder(recording::RecorderAction::StopRecording, by) {
            tracing::warn!(%why, "recording stopped as the song was left, not as it should");
        }
    }

    /// Whether a recording is under way, and where.
    pub fn recorder_state(&self) -> recording::Recorder {
        self.recorder.state()
    }
}

/// How long the recorder's writer may fall behind, in seconds of every
/// input recording at once.
pub(crate) const RECORD_HEADROOM: f64 = 10.0;

/// The input slot MIDI input `device` (kept as `port`) is open on, as the
/// recorder names it; none while it isn't there, or no ports are open.
fn midi_slot(ports: Option<&midi_ports::MidiPorts>, device: u8, port: Option<&mixer::MidiPort>) -> Option<u16> {
    crate::parts::midi::input_slot(ports?, device, port).and_then(|slot| u16::try_from(slot).ok())
}
