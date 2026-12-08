//! Video: the capture device, what it records into the session, the edit list, the frames heard.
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
    /// [`run`](Self::run)'s video actions (its arms, as they were).
    pub(crate) fn run_video(&self, action: &actions::Action, _request: Asked) -> Result<Option<serde_json::Value>, actions::Refusal> {
        use actions::{Action, Refusal};
        match action {
            // The work going on: listed, and stopped where it can stop.
            // Songs streamed in, the quality heard, stems, and songs
            // prepared to share: this device's streaming store.
            // Video recorded into the session from the capture device.
            Action::VideoCapture(asked) => self.capture_video(asked).map_err(Refusal::VideoCapture),
            _ => unreachable!("routed here by `run`"),
        }
    }

    /// Record video from `device` from now on (a camera, a capture card, a
    /// screen; a test's fake). Whatever was open closes, and a recording
    /// running is stopped without its items.
    pub fn set_video_device(&self, device: Box<dyn video_device::VideoDevice>) {
        let mut capture = self.capture.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(open) = capture.device.as_mut() {
            open.close();
        }
        let _ = capture.recorder.apply(&video_item::RecordAction::DisarmVideoCapture);
        capture.device = Some(device);
    }

    /// The project's picture edit at `rate` frames a second, as a list to
    /// hand to an editor (`video_edit_list::cmx3600` writes it as an EDL):
    /// what's on top frame by frame, a picture with its linked sound on
    /// channel B. A video item whose media hasn't been looked at is probed
    /// here (the document isn't changed); one the decoder can't read (no
    /// decoder on this platform, a file that's gone) is left out, and said.
    pub fn edit_list(&self, title: &str, rate: video::FrameRate) -> video_edit_list::EditList {
        use video_decoder::VideoDecoder as _;
        let state = self.project.state();
        let items: Vec<item::Item> = state
            .items
            .all()
            .iter()
            .map(|item| {
                let Some(mut video) = video_item::VideoItem::of(item).filter(|video| video.info.is_none()) else {
                    return item.clone();
                };
                video.info = self.video.decoder.probe(&video.source).ok();
                item::Item {
                    data: video.to_data(),
                    ..item.clone()
                }
            })
            .collect();
        let tracks: Vec<TrackId> = state.tracks.all().iter().map(|track| track.id).collect();
        video_edit_list::edit_list(title, &items, &tracks, rate)
    }

    /// Where video recording is.
    pub fn video_capture_state(&self) -> video_item::recording::RecordState {
        self.capture.lock().unwrap_or_else(PoisonError::into_inner).recorder.state()
    }

    /// A video capture action: arming opens the source, disarming closes it;
    /// starting opens the file (the system's writer); stopping finishes it
    /// and puts its video item on its track, one step, and says which.
    pub(crate) fn capture_video(
        &self,
        action: &video_item::RecordAction,
    ) -> Result<Option<serde_json::Value>, video_decoder::writer::CaptureError> {
        use video_decoder::writer::CaptureError;
        use video_item::RecordAction as Asked;
        let mut capture = self.capture.lock().unwrap_or_else(PoisonError::into_inner);
        let Capture { device, recorder } = &mut *capture;
        match action {
            Asked::ArmVideoCapture { source, format } => {
                let Some(device) = device.as_mut() else {
                    return Err(CaptureError::Device {
                        error: video_device::VideoDeviceError::NoSuchSource { id: source.clone() },
                    });
                };
                recorder.apply(action)?;
                if let Err(error) = device.open(source, *format, recorder.callback()) {
                    let _ = recorder.apply(&Asked::DisarmVideoCapture);
                    return Err(CaptureError::Device { error });
                }
                Ok(None)
            }
            Asked::DisarmVideoCapture => {
                recorder.apply(action)?;
                if let Some(device) = device.as_mut() {
                    device.close();
                }
                Ok(None)
            }
            Asked::StopVideoCapture => {
                let Some(ran) = recorder.apply(action)? else { return Ok(None) };
                let id = item::ItemId(self.project.state().items.all().iter().map(|item| item.id.0).max().unwrap_or(0) + 1);
                let actions: Vec<ProjectAction> = ran.finish(id, None).into_iter().map(ProjectAction::from).collect();
                if actions.is_empty() {
                    return Ok(Some(serde_json::json!({ "written": 0 })));
                }
                self.project.execute_all(actions).map_err(|why| CaptureError::Encode {
                    error: video_decoder::writer::EncodeError::Failed {
                        file: ran.file.clone(),
                        why: why.to_string(),
                    },
                })?;
                Ok(Some(serde_json::json!({
                    "item": id.0,
                    "file": ran.file.0,
                    "written": ran.written,
                    "dropped": ran.dropped,
                    "repeated": ran.repeated,
                })))
            }
            Asked::StartVideoCapture { .. } | Asked::RealignVideoCapture { .. } => recorder.apply(action).map(|_| None),
        }
    }

    /// The clock frame being heard now: what the device has played, less
    /// its output latency (offline, what has been rendered). What a
    /// display shows the picture of (`video_outlet`'s rule).
    pub fn heard_frame(&self) -> u64 {
        let status = self.device_status();
        status.frames.saturating_sub(u64::from(status.latency.output_frames))
    }

    /// The picture showing at clock frame `heard`: the top track (in the
    /// project's order) whose video outlet has a frame in effect then that
    /// isn't black. Read its pixels from [`Engine::video_pool`].
    pub fn picture_at(&self, heard: u64) -> Option<video::FrameHandle> {
        let pictures = self.pictures.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let black = self.video.black;
        self.project
            .state()
            .tracks
            .all()
            .iter()
            .find_map(|track| pictures.get(&track.id)?.at(heard).filter(|frame| Some(*frame) != black))
    }

    /// The frames pictures are decoded into.
    pub fn video_pool(&self) -> &Arc<video::FramePool> {
        self.video.reader.pool()
    }
}

/// Video capture: the device frames come from, and the recorder.
pub(crate) struct Capture {
    /// None until one is given (`Engine::set_video_device`). A system one,
    /// AVFoundation's cameras and screens on macOS, isn't built: it needs
    /// the camera and screen-recording permissions a person grants the app.
    pub(crate) device: Option<Box<dyn video_device::VideoDevice>>,
    pub(crate) recorder: video_recorder::VideoRecorder,
}

/// Each track's video outlet, as a display reads it.
pub(crate) type Pictures = Arc<Mutex<BTreeMap<TrackId, video_outlet::Showing>>>;

/// Frames the engine's pool holds, and their size: what a picture is
/// decoded to (a quarter of HD; the display scales it).
pub const VIDEO_FRAMES: u32 = 96;

pub const VIDEO_SIZE: (u32, u32) = (480, 270);

/// The video kind's player part: the system's decoder (AVFoundation on
/// macOS; elsewhere none yet, and every video item shows black) decoding
/// into a pool of [`VIDEO_FRAMES`] frames of [`VIDEO_SIZE`].
pub fn video_items() -> std::io::Result<VideoItems> {
    let pool = Arc::new(video::FramePool::new(VIDEO_FRAMES, VIDEO_SIZE.0, VIDEO_SIZE.1));
    VideoItems::start(Arc::new(system_video_decoder::SystemDecoder::new()), pool)
}
