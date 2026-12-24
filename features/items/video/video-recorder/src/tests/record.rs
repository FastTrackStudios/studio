//! A recording from the fake camera into a file kept in memory: frames
//! written in their slots on the audio clock, a dropped camera frame
//! filled by repeating the next, the file finished and the recording given
//! back on stop; refusals by the recording's rules.

use std::sync::{Arc, Mutex};

use crate::VideoRecorder;
use media::MediaId;
use track::TrackId;
use video::FrameRate;
use video_decoder::writer::{CaptureError, EncodeError, VideoEncoder, VideoFileWriter};
use video_device::{
    VideoDevice,
    fake::{FakeVideoDevice, camera},
};
use video_item::{
    RecordAction, RecordError,
    recording::{ClockAlignment, RecordState},
};

/// Each file written: (its name, each frame's first byte and repeat, finished).
/// One file written: its name, its frames, whether it was closed.
type Written = (String, Vec<(u8, u64)>, bool);

#[derive(Clone, Default)]
struct Memory(Arc<Mutex<Vec<Written>>>);

struct File {
    files: Memory,
    at: usize,
}

impl VideoEncoder for Memory {
    fn create(&self, file: &MediaId, _: u32, _: u32, _: FrameRate) -> Result<Box<dyn VideoFileWriter>, EncodeError> {
        let mut files = self.0.lock().unwrap();
        files.push((file.0.clone(), Vec::new(), false));
        Ok(Box::new(File {
            files: self.clone(),
            at: files.len() - 1,
        }))
    }
    fn set_folder(&self, _: &str) {}
}

impl VideoFileWriter for File {
    fn write(&mut self, rgba: &[u8], repeat: u64) -> Result<(), EncodeError> {
        self.files.0.lock().unwrap()[self.at].1.push((rgba[0], repeat));
        Ok(())
    }
    fn finish(self: Box<Self>) -> Result<u64, EncodeError> {
        let mut files = self.files.0.lock().unwrap();
        files[self.at].2 = true;
        Ok(files[self.at].1.iter().map(|(_, repeat)| 1 + repeat).sum())
    }
}

#[test]
fn frames_go_in_their_slots_and_a_stop_finishes_the_file() {
    let files = Memory::default();
    let recorder = VideoRecorder::new(Arc::new(files.clone())).unwrap();
    let format = camera("camera").formats[0];
    let refused = recorder.apply(&RecordAction::StopVideoCapture);
    assert_eq!(
        refused,
        Err(CaptureError::Record {
            error: RecordError::NotRecording
        })
    );
    recorder
        .apply(&RecordAction::ArmVideoCapture {
            source: "camera".into(),
            format,
        })
        .unwrap();
    let mut device = FakeVideoDevice::new();
    device.open(&"camera".into(), format, recorder.callback()).unwrap();
    // Frames before the start are dropped.
    device.capture(3).unwrap();
    recorder
        .apply(&RecordAction::StartVideoCapture {
            file: MediaId::from("Media/Camera-01.mov"),
            track: TrackId(1),
            started: 2.0,
            started_audio: 0.12,
            alignment: ClockAlignment::default(),
        })
        .unwrap();
    device.capture(4).unwrap();
    device.drop_frame();
    device.capture(2).unwrap();
    let ran = recorder
        .apply(&RecordAction::StopVideoCapture)
        .unwrap()
        .expect("the recording that ran");
    assert!(matches!(recorder.state(), RecordState::Armed { .. }), "ready again");
    let files = files.0.lock().unwrap();
    let [(name, frames, finished)] = &files[..] else {
        panic!("{files:?}")
    };
    assert_eq!((name.as_str(), *finished), ("Media/Camera-01.mov", true));
    // The camera's clock and the audio clock start together, the recording
    // 0.12 s in: frames from 3 (0.12 s at 25 fps) on; frame 7 was dropped,
    // so frame 8 fills its slot too.
    assert_eq!(frames, &[(3, 0), (4, 0), (5, 0), (6, 0), (8, 1), (9, 0)]);
    assert_eq!((ran.written, ran.repeated, ran.track, ran.started), (7, 1, TrackId(1), 2.0));
    assert_eq!(recorder.failed(), None);
}
