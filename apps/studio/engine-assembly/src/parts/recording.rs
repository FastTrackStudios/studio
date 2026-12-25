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
                // The song's own click counts it in where it has one.
                let counted =
                    state.recording.pre_roll.count_in && start.play_from < record_from && !chart_playback::has_its_own_click(&state);
                self.count_in(counted.then_some((time::Seconds(start.play_from), time::Seconds(record_from))));
                *self.recording_in.lock().unwrap_or_else(PoisonError::into_inner) = Some((song, self.session.which().0));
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
                self.count_in(None);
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
        let (folder, _) = self.recording_in.lock().unwrap_or_else(PoisonError::into_inner).clone()?;
        self.session.song(&folder?).unwrap_or_else(|why| {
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
            .unwrap_or(session::Author::LOCAL);
        Some(self.recorder_step(recording::RecorderAction::StopRecording, by))
    }

    fn recorded_into_another(&self) -> bool {
        // Neither waits for the session, which a save or an open holds: this
        // is asked every few milliseconds.
        let recorded = self.recording_in.lock().unwrap_or_else(PoisonError::into_inner);
        recorded.as_ref().is_some_and(|(folder, documents)| {
            self.session.which().0 != *documents && (folder.is_none() || self.session.folder() != *folder)
        })
    }

    /// Stop a recording under way, its takes put in the song: before this
    /// song is left for another, and before the app ends.
    pub(crate) fn stop_before_leaving(&self) {
        if let Some(Err(why)) = self.stop_if_recording() {
            tracing::warn!(%why, "recording stopped as the song was left, not as it should");
        }
    }

    /// Whether a recording is under way, and where.
    pub fn recorder_state(&self) -> recording::Recorder {
        self.recorder.state()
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
