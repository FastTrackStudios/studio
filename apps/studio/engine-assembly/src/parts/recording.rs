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
        self.recorder_step(action, by, true)
    }

    /// The set goes to another song (`action`): a recording under way ends
    /// here, its takes put in the song they were played to. Playback goes
    /// on: a band recording itself isn't stopped for it.
    pub(crate) fn end_recording_for(&self, action: &setlist::PerformAction) {
        use setlist::{PerformAction as P, SetPerformer as _};
        if !self.recorder.state().recording() {
            return;
        }
        let performance = self.set().and_then(|set| set.performer.performance());
        let goes = match action {
            P::NextSong => performance.is_some_and(|at| at.next().is_some()),
            P::PreviousSong => performance.is_some_and(|at| at.previous().is_some()),
            P::GoToSong { entry } => performance.is_some_and(|at| at.playable.contains(entry)),
            P::OpenSetlist { .. } => true,
            _ => false,
        };
        if !goes {
            return;
        }
        let by = self
            .recording_by
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .unwrap_or(session::Author::LOCAL);
        if let Err(why) = self.recorder_step(recording::RecorderAction::StopRecording, by, false) {
            tracing::warn!(%why, "the set went to another song, and the recording's takes weren't put in the one before");
        }
    }

    /// [`run_recorder`](Self::run_recorder), the transport stopped with the
    /// recording only when `stops`.
    fn recorder_step(
        &self,
        action: recording::RecorderAction,
        by: session::Author,
        stops: bool,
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
                let record_from = state.recording.mode.records_from(at);
                let measure_seconds = measure_before(&state.tempo, record_from, state.recording.pre_roll.lead_measures());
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
                // The song's own click counts it in where it has one.
                let counted =
                    state.recording.pre_roll.count_in && start.play_from < record_from && !crate::song_transport::has_its_own_click(&state);
                self.count_in(counted.then_some((time::Seconds(start.play_from), time::Seconds(record_from))));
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
                let ticks =
                    |seconds: f64| (state.tempo.beats_at(time::Seconds(seconds)).0 * midi_item::TICKS_PER_QUARTER as f64).round() as i64;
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
                if stops {
                    let _ = self.move_transport(TransportAction::Stop);
                }
                self.hear_while_recording(false, &state);
                self.count_in(None);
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
                if !actions.is_empty() {
                    self.project.execute_all(actions).map_err(|why| recording::RecordingError::Write {
                        path: done.media.join(", "),
                        why: why.to_string(),
                    })?;
                    self.record(by, vec!["recorder.stop_recording".into()], Some("Record".into()));
                }
                // A full disk: what came until then is in, and it's said.
                if let Some(failed) = done.failed {
                    return Err(recording::RecordingError::Write {
                        path: failed.path,
                        why: failed.why,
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

    fn count_in(&self, span: Option<(time::Seconds, time::Seconds)>) {
        self.mix.lock().unwrap_or_else(PoisonError::into_inner).metronome.count_in(span);
    }

    /// Armed MIDI tracks on auto hear their input while recording.
    pub(crate) fn hear_while_recording(&self, recording: bool, state: &ProjectState) {
        let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        mix.live.recording = recording;
        mix.live.follow(state);
        mix.follow_inputs(state);
    }

    /// A punch's post-roll played out, or a file that can't be written on: the recording stopped by itself, its
    /// takes in as one step of whoever started it, as their stop would
    /// have. Asked on every tick ([`link_tick`](Self::link_tick)); nothing
    /// while no post-roll is due.
    pub(crate) fn post_roll(&self) {
        let recording::Recorder::Recording { recording } = self.recorder.state() else {
            return;
        };
        let failed = self.recorder.failed();
        if !failed && !recording.post_roll_done(self.playhead()) {
            return;
        }
        let by = self
            .recording_by
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .unwrap_or(session::Author::LOCAL);
        if failed {
            // Nothing more is being written (a full disk): not left looking
            // as if it were. The band plays on.
            if let Err(why) = self.recorder_step(recording::RecorderAction::StopRecording, by, false) {
                tracing::error!(%why, "the recording ended by itself");
            }
            return;
        }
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

/// How long the recorder's writer may fall behind, in seconds of every
/// input recording at once.
pub(crate) const RECORD_HEADROOM: f64 = 10.0;

/// The input slot MIDI input `device` (kept as `port`) is open on, as the
/// recorder names it; none while it isn't there, or no ports are open.
fn midi_slot(ports: Option<&midi_ports::MidiPorts>, device: u8, port: Option<&mixer::MidiPort>) -> Option<u16> {
    crate::parts::midi::input_slot(ports?, device, port).and_then(|slot| u16::try_from(slot).ok())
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
