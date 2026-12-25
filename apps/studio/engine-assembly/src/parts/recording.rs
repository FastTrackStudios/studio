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
                *self.recording_by.lock().unwrap_or_else(PoisonError::into_inner) = Some(RecordingBy { by, window: false });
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
                let WorkedOut { actions, answer } = self.finish_recording(&state)?;
                self.write_takes(by, actions)?;
                Ok(Some(answer))
            }
        }
    }

    /// Stop the recording and the transport, and what its takes come to on
    /// `state`, with nothing written: for whoever holds that copy of the
    /// project to make as one step of their own (an undo is the copy's that
    /// made the step). They hand it to [`write_takes`](Self::write_takes)
    /// if their copy refuses it.
    ///
    /// # Errors
    /// Nothing recording; a file that couldn't be written.
    pub fn finish_recording(&self, state: &ProjectState) -> Result<WorkedOut, recording::RecordingError> {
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
        let compensation = recording::Compensation {
            input_frames: latency.input_frames,
            output_frames: latency.output_frames.saturating_add(graph),
            manual_frames: state.recording.offset_frames,
        };
        let mut next_item = state.items.all().iter().map(|item| item.id.0).max().unwrap_or(0);
        let mut next_lane = state
            .compings
            .all()
            .iter()
            .flat_map(|owned| owned.comping.lanes().iter().map(|lane| lane.id.0))
            .max()
            .unwrap_or(0);
        let mut next_comp = state
            .compings
            .all()
            .iter()
            .flat_map(|owned| owned.comping.comps().iter().map(|comp| comp.id.0))
            .max()
            .unwrap_or(0);
        let lanes = |track: TrackId| state.compings.get(Owner::Track(track)).cloned().unwrap_or_default();
        let items = |track: TrackId| state.items.on(track).cloned().collect::<Vec<_>>();
        // A MIDI device plugged in since the recording started.
        let ports = self.midi_ports();
        let midi_slot = |device: u8, port: Option<&mixer::MidiPort>| midi_slot(ports.as_deref(), device, port);
        let ticks = |seconds: f64| (state.tempo.beats_at(time::Seconds(seconds)).0 * midi_item::TICKS_PER_QUARTER as f64).round() as i64;
        let stopped = self.recorder.stop(recorder::StopContext {
            compensation,
            policy: state.recording.lanes,
            lanes: &lanes,
            items: &items,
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
            ticks: &ticks,
            midi_slot: &midi_slot,
        });
        let _ = self.move_transport(TransportAction::Stop);
        self.hear_while_recording(false, &self.project.state());
        self.recording_by.lock().unwrap_or_else(PoisonError::into_inner).take();
        let done = stopped.map_err(recording::RecordingError::from)?;
        let actions: Vec<ProjectAction> = done
            .actions
            .iter()
            .map(|action| match action {
                recorder::TakeAction::Lanes { track, action } => ProjectAction::Lanes(project::lanes::LaneAction {
                    owner: Owner::Track(*track),
                    action: action.clone(),
                }),
                recorder::TakeAction::Item(action) => ProjectAction::Item(action.clone()),
            })
            .collect();
        Ok(WorkedOut {
            actions,
            answer: serde_json::json!({
                "takes": done.takes,
                "media": done.media,
                "dropped_frames": done.dropped,
                "lost": done.lost,
            }),
        })
    }

    /// Put a recording's takes in the engine's own copy, as one step of
    /// `by`'s in the history.
    ///
    /// # Errors
    /// The project's refusal.
    pub fn write_takes(&self, by: session::Author, takes: Vec<ProjectAction>) -> Result<(), recording::RecordingError> {
        if takes.is_empty() {
            return Ok(());
        }
        let items = takes.iter().filter_map(|take| match take {
            ProjectAction::Item(item::ItemAction::AddItem { item }) => Some(item),
            _ => None,
        });
        let media: Vec<String> = audio_item::sources(items).map(str::to_string).collect();
        self.project.execute_all(takes).map_err(|why| recording::RecordingError::Write {
            path: media.join(", "),
            why: why.to_string(),
        })?;
        self.record(by, vec!["recorder.stop_recording".into()], Some("Record".into()));
        Ok(())
    }

    /// Armed MIDI tracks on auto hear their input while recording.
    pub(crate) fn hear_while_recording(&self, recording: bool, state: &ProjectState) {
        let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        mix.live.recording = recording;
        mix.live.follow(state);
        mix.follow_inputs(state);
    }

    /// The recording under way was started by a window, which ends it on
    /// its own copy: at a post-roll's end the engine gives it
    /// [`WINDOW_ENDS`] to, before it does so itself.
    pub fn window_records(&self) {
        if let Some(started) = self.recording_by.lock().unwrap_or_else(PoisonError::into_inner).as_mut() {
            started.window = true;
        }
    }

    /// Whether a punch's post-roll has played out: the recording is to be
    /// stopped now.
    pub fn post_roll_done(&self) -> bool {
        self.post_roll_done_since(0.0)
    }

    fn post_roll_done_since(&self, seconds: f64) -> bool {
        match self.recorder.state() {
            recording::Recorder::Recording { recording } => recording.post_roll_done(self.playhead() - seconds),
            _ => false,
        }
    }

    /// A punch's post-roll played out: the recording stopped by itself, its
    /// takes in as one step of whoever started it, as their stop would
    /// have. Asked on every tick ([`link_tick`](Self::link_tick)); nothing
    /// while no post-roll is due.
    pub(crate) fn post_roll(&self) {
        let started = *self.recording_by.lock().unwrap_or_else(PoisonError::into_inner);
        let wait = if started.is_some_and(|started| started.window) {
            WINDOW_ENDS
        } else {
            0.0
        };
        if !self.post_roll_done_since(wait) {
            return;
        }
        let by = started.map_or(session::Author::LOCAL, |started| started.by);
        match self.run_recorder(recording::RecorderAction::StopRecording, by) {
            Ok(_) => tracing::info!(recording.stop = "post-roll", "the post-roll played out: recording stopped"),
            Err(why) => tracing::warn!(%why, "the post-roll played out, and stopping the recording was refused"),
        }
    }

    /// Whether a recording is under way, and where.
    pub fn recorder_state(&self) -> recording::Recorder {
        self.recorder.state()
    }
}

/// Who started the recording under way, and whether from a window with its
/// own copy of the project.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RecordingBy {
    by: session::Author,
    window: bool,
}

/// How long past a post-roll's end a window has to end its recording, in
/// seconds: one that is closed or stuck must not leave it running.
const WINDOW_ENDS: f64 = 0.5;

/// How long the recorder's writer may fall behind, in seconds of every
/// input recording at once.
pub(crate) const RECORD_HEADROOM: f64 = 10.0;

/// The input slot MIDI input `device` (kept as `port`) is open on, as the
/// recorder names it; none while it isn't there, or no ports are open.
fn midi_slot(ports: Option<&midi_ports::MidiPorts>, device: u8, port: Option<&mixer::MidiPort>) -> Option<u16> {
    crate::parts::midi::input_slot(ports?, device, port).and_then(|slot| u16::try_from(slot).ok())
}
