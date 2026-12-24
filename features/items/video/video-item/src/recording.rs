//! Recording video into the session: what a recording is while it runs, how
//! its frames are lined up with the audio, and what it leaves behind.
//!
//! **The two clocks.** The engine's clock is the audio device's frames. A
//! camera stamps each frame on its own clock ([`video_device::CapturedFrame
//! ::captured_nanos`]). A [`ClockAlignment`] turns a capture time into
//! seconds on the audio clock: an offset (where capture time 0 falls) and
//! a drift (how much faster the camera's clock runs, in parts per million),
//! measured from two moments both clocks were read at
//! ([`ClockAlignment::between`]) and measured again as the recording runs.
//!
//! **The file is on the audio clock.** Each captured frame goes to the slot
//! of the file nearest its time on the audio clock ([`Recording::take`]):
//! a frame landing on a slot already written is dropped, and a slot that a
//! late frame skipped repeats the frame before. So the file has exactly the
//! nominal rate, its frame `n` is `n / rate` after the recording started on
//! the audio clock, and it plays at rate 1 from where recording started,
//! in sync with the audio recorded beside it. Drift shows up as the
//! counts of dropped and repeated frames, not as a slow slide.
//!
//! **What's left behind** ([`Recording::finish`]): the file, and ordinary
//! item actions: add the video item, add the audio item recorded beside it
//! (if any), linked. Run as one step, one undo takes the take back.

use alloc::{vec, vec::Vec};

use audio_item::AudioItem;
use item::{ItemAction, ItemId};
use media::MediaId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;
use video::round;
use video_device::{CaptureFormat, CaptureSourceId};

use crate::{VideoInfo, VideoItem};

/// The audio recorded beside a video recording, by the audio recorder,
/// from the same moment: its item's id and track, its file, its length in
/// seconds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Sound {
    pub id: ItemId,
    pub track: TrackId,
    pub file: MediaId,
    pub length: f64,
}

/// A capture time, as seconds on the audio clock.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ClockAlignment {
    /// Where the camera's 0 falls on the audio clock, in seconds.
    pub offset: f64,
    /// How much faster the camera's clock runs than the audio's, in parts
    /// per million: positive, the camera's seconds are short.
    pub drift_ppm: f64,
}

impl ClockAlignment {
    /// When a frame captured at `nanos` on the camera's clock happened, in
    /// seconds on the audio clock.
    pub fn audio_seconds(&self, nanos: u64) -> f64 {
        self.offset + nanos as f64 / 1e9 / (1.0 + self.drift_ppm / 1e6)
    }

    /// The alignment that maps two readings of the camera's clock (in
    /// nanoseconds) onto the audio clock's readings at the same moments (in
    /// seconds). `None` unless the second reading is later on both.
    pub fn between(first: (u64, f64), second: (u64, f64)) -> Option<ClockAlignment> {
        let camera = (second.0.checked_sub(first.0)?) as f64 / 1e9;
        let audio = second.1 - first.1;
        if !(camera > 0.0 && audio > 0.0) {
            return None;
        }
        let ratio = camera / audio;
        Some(ClockAlignment {
            offset: first.1 - first.0 as f64 / 1e9 / ratio,
            drift_ppm: (ratio - 1.0) * 1e6,
        })
    }
}

/// What the next captured frame does to the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    /// Its slot is written already, or it's from before the recording: dropped.
    Drop,
    /// Written, after repeating the frame before `repeat` times to fill the
    /// slots a late frame skipped.
    Write { slot: u64, repeat: u64 },
}

/// Where a recording is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum RecordState {
    /// Nothing to record from.
    Idle,
    /// Ready: the source is open in its format, nothing is being written.
    Armed { source: CaptureSourceId, format: CaptureFormat },
    /// Writing `recording.file`.
    Recording { recording: Recording },
}

/// A recording running.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Recording {
    pub source: CaptureSourceId,
    pub format: CaptureFormat,
    /// The file being written.
    pub file: MediaId,
    /// The track its item goes on.
    pub track: TrackId,
    /// Where on the ruler it started, in seconds: where its item starts.
    pub started: f64,
    /// That moment on the audio clock, in seconds.
    pub started_audio: f64,
    pub alignment: ClockAlignment,
    /// Slots written, repeats included: the file's length in frames.
    pub written: u64,
    pub dropped: u64,
    pub repeated: u64,
}

/// What can be done to a recording. Named for video capture, so none is
/// taken for the transport's (`stop`) or the record arm's.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum RecordAction {
    /// Get ready to record from a source in one of its formats.
    ArmVideoCapture { source: CaptureSourceId, format: CaptureFormat },
    /// Stop being ready.
    DisarmVideoCapture,
    /// Start writing `file`, for an item on `track` from `started` seconds
    /// on the ruler, which is `started_audio` on the audio clock.
    StartVideoCapture {
        file: MediaId,
        track: TrackId,
        started: f64,
        started_audio: f64,
        alignment: ClockAlignment,
    },
    /// A newer measurement of the clocks.
    RealignVideoCapture { alignment: ClockAlignment },
    /// Stop writing; ready again.
    StopVideoCapture,
}

/// Why a recording action was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum RecordError {
    #[error("stop recording first")]
    Recording,
    #[error("nothing is armed to record from")]
    NotArmed,
    #[error("nothing is recording")]
    NotRecording,
    #[error("that format can't be recorded: no size or no rate")]
    BadFormat,
    #[error("a recording needs a file to write")]
    NoFile,
    #[error("a recording starts on the timeline, at 0 s or later")]
    BeforeTheStart,
}

impl RecordState {
    /// Where it is after `action`, or why that's refused.
    pub fn apply(&self, action: &RecordAction) -> Result<RecordState, RecordError> {
        Ok(match (self, action) {
            (
                RecordState::Recording { .. },
                RecordAction::ArmVideoCapture { .. } | RecordAction::DisarmVideoCapture | RecordAction::StartVideoCapture { .. },
            ) => {
                return Err(RecordError::Recording);
            }
            (_, RecordAction::ArmVideoCapture { source, format }) => {
                if !(format.rate.is_valid() && format.width > 0 && format.height > 0) {
                    return Err(RecordError::BadFormat);
                }
                RecordState::Armed {
                    source: source.clone(),
                    format: *format,
                }
            }
            (_, RecordAction::DisarmVideoCapture) => RecordState::Idle,
            (
                RecordState::Armed { source, format },
                RecordAction::StartVideoCapture {
                    file,
                    track,
                    started,
                    started_audio,
                    alignment,
                },
            ) => {
                if file.0.is_empty() {
                    return Err(RecordError::NoFile);
                }
                if started.is_nan() || *started < 0.0 {
                    return Err(RecordError::BeforeTheStart);
                }
                RecordState::Recording {
                    recording: Recording {
                        source: source.clone(),
                        format: *format,
                        file: file.clone(),
                        track: *track,
                        started: *started,
                        started_audio: *started_audio,
                        alignment: *alignment,
                        written: 0,
                        dropped: 0,
                        repeated: 0,
                    },
                }
            }
            (RecordState::Idle, RecordAction::StartVideoCapture { .. }) => return Err(RecordError::NotArmed),
            (RecordState::Recording { recording }, RecordAction::RealignVideoCapture { alignment }) => RecordState::Recording {
                recording: Recording {
                    alignment: *alignment,
                    ..recording.clone()
                },
            },
            (RecordState::Recording { recording }, RecordAction::StopVideoCapture) => RecordState::Armed {
                source: recording.source.clone(),
                format: recording.format,
            },
            (_, RecordAction::RealignVideoCapture { .. } | RecordAction::StopVideoCapture) => return Err(RecordError::NotRecording),
        })
    }
}

impl Recording {
    /// The slot of the file a frame captured at `nanos` belongs in: the
    /// nearest, on the audio clock, from the start.
    pub fn slot(&self, nanos: u64) -> i64 {
        let since = self.alignment.audio_seconds(nanos) - self.started_audio;
        round(self.format.rate.frames_in(since)) as i64
    }

    /// Place a frame captured at `nanos`, and count it.
    pub fn take(&mut self, nanos: u64) -> Placement {
        let slot = self.slot(nanos);
        let Ok(slot) = u64::try_from(slot) else {
            self.dropped += 1;
            return Placement::Drop;
        };
        if slot < self.written {
            self.dropped += 1;
            return Placement::Drop;
        }
        // The first frame fills from slot 0 too: the file starts when the recording did.
        let repeat = slot - self.written;
        self.repeated += repeat;
        self.written = slot + 1;
        Placement::Write { slot, repeat }
    }

    /// How long the file is, in seconds.
    pub fn seconds(&self) -> f64 {
        self.format.rate.seconds(self.written as i64)
    }

    /// What the finished recording leaves: add its video item `video`,
    /// and, if audio was recorded beside it, add that too, linked. Empty if
    /// no frame was written.
    pub fn finish(&self, video: ItemId, sound: Option<Sound>) -> Vec<ItemAction> {
        if self.written == 0 {
            return Vec::new();
        }
        let info = VideoInfo {
            rate: self.format.rate,
            width: self.format.width,
            height: self.format.height,
            pixel_aspect: 1.0,
            frames: self.written,
            has_audio: false,
        };
        let picture = VideoItem {
            info: Some(info),
            audio: sound.as_ref().map(|sound| sound.id),
            ..VideoItem::new(self.file.0.clone())
        };
        let length = self.seconds();
        let mut actions = vec![];
        if let Some(sound) = sound {
            actions.push(ItemAction::AddItem {
                item: AudioItem::new(sound.file.0).item(sound.id, sound.track, self.started, sound.length),
            });
        }
        actions.push(ItemAction::AddItem {
            item: picture.item(video, self.track, self.started, length),
        });
        actions
    }
}
