//! The engine's video as Studio has it (`studio_assembly::video`): the system's decoder
//! (AVFoundation on macOS; elsewhere none yet, and every video item shows
//! black) decoding into a pool of [`VIDEO_FRAMES`] frames of
//! [`VIDEO_SIZE`], the video kind's document part and player, and capture
//! through the recorder and the system's writer. Moved out of
//! `studio-engine` (`parts/video.rs`, its start) as it was. `studio-engine`'s
//! tests include this file (`tests/studio_parts`).

use std::sync::{Arc, Mutex, PoisonError};

use item::ItemKinds;
use media::MediaId;
use video::{FrameHandle, FramePool};
use video_decoder::writer::CaptureError;
use video_device::VideoDevice;
use video_item::recording::{RecordState, Recording};
use video_item::{RecordAction, VideoInfo};
use video_item_document::VideoItemDocument;
use video_item_player::VideoItems;
use video_making::{VIDEO_FRAMES, VIDEO_SIZE, Video, VideoMaking};

/// Studio's video: the system's decoder and writer.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemVideo;

impl VideoMaking for SystemVideo {
    fn start(&self, offline: bool) -> std::io::Result<Arc<dyn Video>> {
        decoding_with(Arc::new(system_video_decoder::SystemDecoder::new()), offline)
    }
}

/// An engine's video with its files read by `decoder` into a pool of
/// [`VIDEO_FRAMES`] frames of [`VIDEO_SIZE`]; `offline`, its players wait for
/// the frame they show.
///
/// # Errors
/// Its reader or writer thread didn't start.
pub(crate) fn decoding_with(decoder: video_decoder::VideoDecoderRef, offline: bool) -> std::io::Result<Arc<dyn Video>> {
    let pool = Arc::new(FramePool::new(VIDEO_FRAMES, VIDEO_SIZE.0, VIDEO_SIZE.1));
    let items = VideoItems::start(decoder, pool)?;
    let writer = Arc::new(system_video_writer::SystemWriter::new());
    let recorder = video_recorder::VideoRecorder::new(writer.clone())?;
    Ok(Arc::new(EngineVideo {
        items: if offline { items.offline() } else { items },
        writer,
        capture: Mutex::new(Capture { device: None, recorder }),
    }))
}

/// One engine's video.
struct EngineVideo {
    items: VideoItems,
    /// What capture writes files with: the system's writer.
    writer: Arc<system_video_writer::SystemWriter>,
    capture: Mutex<Capture>,
}

/// Video capture: the device frames come from, and the recorder.
struct Capture {
    /// None until one is given (`set_device`). A system one,
    /// AVFoundation's cameras and screens on macOS, isn't built: it needs
    /// the camera and screen-recording permissions a person grants the app.
    device: Option<Box<dyn VideoDevice>>,
    recorder: video_recorder::VideoRecorder,
}

impl Video for EngineVideo {
    fn kinds(&self, kinds: ItemKinds) -> ItemKinds {
        kinds.with_document(VideoItemDocument).with_player(self.items.clone())
    }

    fn set_folder(&self, folder: &str) {
        video_decoder::VideoDecoder::set_folder(&*self.items.decoder, folder);
        video_decoder::writer::VideoEncoder::set_folder(&*self.writer, folder);
    }

    fn pool(&self) -> &Arc<FramePool> {
        self.items.reader.pool()
    }

    fn black(&self) -> Option<FrameHandle> {
        self.items.black
    }

    fn decoder(&self) -> video_decoder::VideoDecoderRef {
        self.items.decoder.clone()
    }

    fn probe(&self, source: &MediaId) -> Option<VideoInfo> {
        video_decoder::VideoDecoder::probe(&*self.items.decoder, source).ok()
    }

    fn set_device(&self, device: Box<dyn VideoDevice>) {
        let mut capture = self.capture.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(open) = capture.device.as_mut() {
            open.close();
        }
        let _ = capture.recorder.apply(&RecordAction::DisarmVideoCapture);
        capture.device = Some(device);
    }

    fn capture(&self, action: &RecordAction) -> Result<Option<Recording>, CaptureError> {
        let mut capture = self.capture.lock().unwrap_or_else(PoisonError::into_inner);
        let Capture { device, recorder } = &mut *capture;
        match action {
            RecordAction::ArmVideoCapture { source, format } => {
                let Some(device) = device.as_mut() else {
                    return Err(CaptureError::Device {
                        error: video_device::VideoDeviceError::NoSuchSource { id: source.clone() },
                    });
                };
                recorder.apply(action)?;
                if let Err(error) = device.open(source, *format, recorder.callback()) {
                    let _ = recorder.apply(&RecordAction::DisarmVideoCapture);
                    return Err(CaptureError::Device { error });
                }
                Ok(None)
            }
            RecordAction::DisarmVideoCapture => {
                recorder.apply(action)?;
                if let Some(device) = device.as_mut() {
                    device.close();
                }
                Ok(None)
            }
            RecordAction::StopVideoCapture => recorder.apply(action),
            RecordAction::StartVideoCapture { .. } | RecordAction::RealignVideoCapture { .. } => recorder.apply(action).map(|_| None),
        }
    }

    fn capture_state(&self) -> RecordState {
        self.capture.lock().unwrap_or_else(PoisonError::into_inner).recorder.state()
    }
}
