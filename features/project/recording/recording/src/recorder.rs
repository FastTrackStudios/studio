//! Starting and stopping a recording: the command old `TRANSPORT_RECORD`
//! gave (`on` true or false, toggled when left out). Start records the
//! armed tracks from where the transport is; stop finishes the recording,
//! whose [`Finished::takes`] are placed as ordinary item and comping
//! actions.
//!
//! The recorder's state is the engine's, not the document's: a recording
//! in progress is never saved or synced; what it leaves (the takes) is.

use alloc::vec::Vec;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

use crate::{Event, Finished, InProgress, Phase, RecordingError, RecordingSettings, Start, Step};

/// Whether a recording is under way.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "recorder", rename_all = "snake_case")]
pub enum Recorder {
    #[default]
    Idle,
    Recording {
        recording: InProgress,
    },
}

/// What the recorder needs to know when it's told to start or stop.
#[derive(Debug, Clone, PartialEq)]
pub struct RecorderContext<'a> {
    pub settings: &'a RecordingSettings,
    /// The armed tracks, in track order (the mixer's `armed`).
    pub armed: Vec<TrackId>,
    /// Where the transport is, in seconds.
    pub at: f64,
    /// How long a measure is there, in seconds (for the pre-roll).
    pub measure_seconds: f64,
}

/// What starting or stopping leads to.
#[derive(Debug, Clone, PartialEq)]
pub enum RecorderStep {
    /// Under way: play from `play_from` (the pre-roll before it).
    Started(Start),
    /// Done: what it captured, to be placed as takes.
    Stopped(Finished),
}

impl Recorder {
    /// The least room a recording starts with, seconds of every armed input.
    pub const LEAST_SPACE: u64 = 10;

    /// Whether it records now.
    pub fn recording(&self) -> bool {
        matches!(self, Recorder::Recording { .. })
    }

    /// A confirmation authorizes only a start. Stops never consult the drive.
    pub fn check_space(seconds: Option<u64>, confirmed: bool) -> Result<(), RecordingError> {
        Self::check_space_below(seconds, confirmed, 60)
    }

    pub fn check_space_below(seconds: Option<u64>, confirmed: bool, threshold: u64) -> Result<(), RecordingError> {
        match seconds {
            Some(seconds) if seconds < Self::LEAST_SPACE => Err(RecordingError::NoSpace { seconds }),
            Some(seconds) if !confirmed && seconds < threshold => Err(RecordingError::LowSpace { seconds }),
            _ => Ok(()),
        }
    }

    /// What `action` does, or why it's refused: start is refused while
    /// recording, with no track armed, or past a punch's end; stop is
    /// refused when not recording. Toggle is start when idle, stop when
    /// recording (the record button).
    pub fn apply(&self, action: &RecorderAction, context: RecorderContext<'_>) -> Result<RecorderStep, RecordingError> {
        let action = match (action, self) {
            (RecorderAction::RecordAnyway, _) => &RecorderAction::StartRecording,
            (RecorderAction::ToggleRecording, Recorder::Idle) => &RecorderAction::StartRecording,
            (RecorderAction::ToggleRecording, Recorder::Recording { .. }) => &RecorderAction::StopRecording,
            (action, _) => action,
        };
        match (action, self) {
            (RecorderAction::RecordAnyway | RecorderAction::ToggleRecording, _) => unreachable!("a toggle is a start or a stop by now"),
            // The recorder's own to do: whether anything was played isn't known here.
            (RecorderAction::CaptureRecent { .. }, _) => Err(RecordingError::NothingCaptured),
            (RecorderAction::StartRecording, Recorder::Recording { .. }) => Err(RecordingError::AlreadyRecording),
            (RecorderAction::StartRecording, Recorder::Idle) => {
                InProgress::start(context.settings, context.armed, context.at, context.measure_seconds).map(RecorderStep::Started)
            }
            (RecorderAction::StopRecording | RecorderAction::RestartRecording, Recorder::Idle) => Err(RecordingError::NotRecording),
            (RecorderAction::RestartRecording, Recorder::Recording { recording }) => {
                let settings = RecordingSettings {
                    mode: recording.mode,
                    ..*context.settings
                };
                InProgress::start(&settings, context.armed, recording.recorded_from(), context.measure_seconds).map(RecorderStep::Started)
            }
            (RecorderAction::StopRecording, Recorder::Recording { recording }) => match recording.on(Event::Stop { at: context.at })? {
                Step::Finished(finished) => Ok(RecorderStep::Stopped(finished)),
                Step::Running(_) => unreachable!("a stop always finishes a recording"),
            },
        }
    }
}

impl InProgress {
    /// Where it started to record, project seconds.
    pub fn recorded_from(&self) -> f64 {
        let first = self.passes.first().map(|pass| pass.start);
        match (self.mode.range(), self.phase) {
            (Some((start, _)), _) => start,
            (None, Phase::Lead { record_from, .. }) => record_from,
            (None, Phase::Recording { since, .. }) => first.unwrap_or(since),
            (None, Phase::PunchedOut) => first.unwrap_or(self.at),
        }
    }
}

/// Start or stop recording. As JSON `{"action": "start_recording"}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum RecorderAction {
    /// Record the armed tracks from where the transport is.
    StartRecording,
    /// Start after confirming less than a minute remains on the drive.
    RecordAnyway,
    /// Stop: each armed track's recording becomes a take.
    StopRecording,
    /// Throw away what's being recorded and record again from where it
    /// began: a false start leaves nothing in the song.
    RestartRecording,
    /// Start when idle, stop when recording: the record button (old
    /// `TRANSPORT_RECORD` with `on` left out).
    ToggleRecording,
    /// What was just played, though nothing recorded it, as items: where it
    /// was played when the transport ran. A MIDI keyboard's, played with it
    /// stopped, at the playhead's bar with its beats on the project's: on
    /// the first armed track with a MIDI input (else the first with one).
    /// And the audio of every armed track (`keep_before` in this device's
    /// recording settings is how much is kept), at the playhead when it was
    /// stopped. `track`: that one's alone.
    CaptureRecent {
        #[serde(default)]
        track: Option<TrackId>,
    },
}

/// The JSON Schema of [`RecorderAction`].
pub fn recorder_action_schema() -> schemars::Schema {
    schemars::schema_for!(RecorderAction)
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;
    use crate::{Pass, RecordMode};

    fn context(settings: &RecordingSettings, armed: Vec<TrackId>, at: f64) -> RecorderContext<'_> {
        RecorderContext {
            settings,
            armed,
            at,
            measure_seconds: 2.0,
        }
    }

    #[test]
    fn start_recording_then_stop_finishes_it() {
        let settings = RecordingSettings::default();
        let RecorderStep::Started(start) = Recorder::Idle
            .apply(&RecorderAction::StartRecording, context(&settings, vec![TrackId(1)], 4.0))
            .unwrap()
        else {
            panic!("started")
        };
        let recorder = Recorder::Recording {
            recording: start.recording,
        };
        assert!(recorder.recording());
        let stopped = recorder
            .apply(&RecorderAction::StopRecording, context(&settings, vec![], 10.0))
            .unwrap();
        assert_eq!(
            stopped,
            RecorderStep::Stopped(Finished {
                tracks: vec![TrackId(1)],
                passes: vec![Pass { start: 4.0, end: 10.0 }]
            })
        );
    }

    #[test]
    fn start_is_refused_while_recording_with_nothing_armed_or_past_a_punch() {
        let settings = RecordingSettings::default();
        let RecorderStep::Started(start) = Recorder::Idle
            .apply(&RecorderAction::StartRecording, context(&settings, vec![TrackId(1)], 0.0))
            .unwrap()
        else {
            panic!("started")
        };
        let recording = Recorder::Recording {
            recording: start.recording,
        };
        assert_eq!(
            recording.apply(&RecorderAction::StartRecording, context(&settings, vec![TrackId(1)], 1.0)),
            Err(RecordingError::AlreadyRecording)
        );
        assert_eq!(
            Recorder::Idle.apply(&RecorderAction::StartRecording, context(&settings, vec![], 1.0)),
            Err(RecordingError::NothingArmed)
        );
        let punch = RecordingSettings {
            mode: RecordMode::Punch { start: 1.0, end: 2.0 },
            ..RecordingSettings::default()
        };
        assert!(matches!(
            Recorder::Idle.apply(&RecorderAction::StartRecording, context(&punch, vec![TrackId(1)], 3.0)),
            Err(RecordingError::PunchPassed { .. })
        ));
    }

    #[test]
    fn a_restart_records_again_from_where_it_began() {
        let settings = RecordingSettings {
            pre_roll: crate::PreRoll {
                on: true,
                measures: 1.0,
                count_in: true,
            },
            ..RecordingSettings::default()
        };
        let RecorderStep::Started(start) = Recorder::Idle
            .apply(&RecorderAction::StartRecording, context(&settings, vec![TrackId(1)], 4.0))
            .unwrap()
        else {
            panic!("started")
        };
        let Step::Running(under_way) = start.recording.on(Event::Reached { at: 9.0 }).unwrap() else {
            panic!("it goes on")
        };
        let recorder = Recorder::Recording { recording: under_way };
        let again = recorder
            .apply(&RecorderAction::RestartRecording, context(&settings, vec![TrackId(1)], 9.0))
            .unwrap();
        let RecorderStep::Started(again) = again else { panic!("started") };
        assert_eq!((again.play_from, again.recording.recorded_from()), (2.0, 4.0));
        assert_eq!(
            Recorder::Idle.apply(&RecorderAction::RestartRecording, context(&settings, vec![TrackId(1)], 9.0)),
            Err(RecordingError::NotRecording)
        );
    }

    /// Confirming goes past a warning, never past an empty drive.
    #[test]
    fn a_full_drive_isnt_recorded_to_even_when_confirmed() {
        let space = |seconds, confirmed| Recorder::check_space_below(Some(seconds), confirmed, 60);
        assert_eq!(space(9, true), Err(RecordingError::NoSpace { seconds: 9 }));
        assert_eq!(space(10, true), Ok(()));
        assert_eq!(space(10, false), Err(RecordingError::LowSpace { seconds: 10 }));
    }

    #[test]
    fn stop_is_refused_when_not_recording() {
        assert_eq!(
            Recorder::Idle.apply(&RecorderAction::StopRecording, context(&RecordingSettings::default(), vec![], 1.0)),
            Err(RecordingError::NotRecording)
        );
        let json: RecorderAction = serde_json::from_str(r#"{"action": "stop_recording"}"#).unwrap();
        assert_eq!(json, RecorderAction::StopRecording);
        assert!(recorder_action_schema().as_object().is_some());
    }
}
