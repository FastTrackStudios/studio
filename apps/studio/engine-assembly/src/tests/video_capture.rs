//! Video recorded into the session by the five capture actions, by name: a
//! fake camera (shared with the test, which says when frames arrive: each
//! the test card colour of its index), armed, started, 25 frames, stopped.
//! The take is a video item on its track where recording started, a second
//! long; on macOS its file (written by AVFoundation) decodes back to the
//! frames captured, in order. Elsewhere starting is refused: no encoder here.

use super::studio_parts;
use std::sync::{Arc, Mutex};

use crate::{Config, Engine, Output};
use action_call::Value as Body;
use actions::{Action, Refusal, Request};
use project::Project;
use serde_json::{Value, json};
use track::{Track, TrackAction, TrackId};
use video::FrameRate;
#[cfg(target_os = "macos")]
use video_decoder::card;
use video_device::{
    CaptureFormat, CaptureSource, CaptureSourceId, FrameCallback, PixelFormat, Status, VideoDevice, VideoDeviceError, fake::FakeVideoDevice,
};

fn run(engine: &Engine, name: &str, mut value: Value) -> Result<Option<Value>, Refusal> {
    value["action"] = json!(name);
    let body: Body = serde_json::from_value(value.clone()).expect("an object");
    let action = Action::from_value(body).unwrap_or_else(|why| panic!("{name}: {why}: {value}"));
    engine.run(Request {
        by: session::Author::LOCAL,
        action,
    })
}

/// The fake camera, held by the engine and the test both.
#[derive(Clone)]
struct Shared(Arc<Mutex<FakeVideoDevice>>);

impl VideoDevice for Shared {
    fn name(&self) -> String {
        self.0.lock().unwrap().name()
    }
    fn sources(&self) -> Vec<CaptureSource> {
        self.0.lock().unwrap().sources()
    }
    fn open(&mut self, source: &CaptureSourceId, format: CaptureFormat, callback: Box<dyn FrameCallback>) -> Result<(), VideoDeviceError> {
        self.0.lock().unwrap().open(source, format, callback)
    }
    fn close(&mut self) {
        self.0.lock().unwrap().close();
    }
    fn status(&self) -> Status {
        self.0.lock().unwrap().status()
    }
}

const FORMAT: CaptureFormat = CaptureFormat {
    width: 64,
    height: 36,
    rate: FrameRate::PAL,
    pixels: PixelFormat::Rgba8,
};

fn engine(folder: &std::path::Path) -> (Engine, Shared) {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .unwrap();
    engine.new_session(folder).unwrap();
    engine
        .project
        .execute(
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Camera"),
            }
            .into(),
        )
        .unwrap();
    let mut fake = FakeVideoDevice::new();
    fake.plug(CaptureSource {
        id: "desk".into(),
        name: "Desk camera".into(),
        formats: vec![FORMAT],
    });
    let shared = Shared(Arc::new(Mutex::new(fake)));
    engine.set_video_device(Box::new(shared.clone()));
    (engine, shared)
}

fn arm_and_start(engine: &Engine) -> Result<Option<Value>, Refusal> {
    let format = serde_json::to_value(FORMAT).unwrap();
    run(
        engine,
        "video_capture.arm_video_capture",
        json!({"source": "desk", "format": format}),
    )?;
    let alignment = json!({"offset": 0.0, "drift_ppm": 0.0});
    run(
        engine,
        "video_capture.start_video_capture",
        json!({"file": "Media/Camera-01.mov", "track": 1, "started": 2.0, "started_audio": 0.0, "alignment": alignment}),
    )
}

#[cfg(target_os = "macos")]
#[test]
fn a_recorded_take_is_a_video_item_whose_file_is_the_frames_captured() {
    use video_decoder::VideoDecoder;
    let folder = tempfile::tempdir().unwrap();
    let (engine, camera) = engine(folder.path());
    let refused = run(&engine, "video_capture.stop_video_capture", json!({}));
    assert!(matches!(refused, Err(Refusal::VideoCapture(_))), "not recording: {refused:?}");
    arm_and_start(&engine).unwrap();
    camera
        .0
        .lock()
        .unwrap()
        .capture_painted(25, |index, pixels| {
            let colour = card::numbered(index).to_be_bytes();
            pixels.chunks_exact_mut(4).for_each(|pixel| pixel.copy_from_slice(&colour));
        })
        .unwrap();
    let stopped = run(&engine, "video_capture.stop_video_capture", json!({})).unwrap().unwrap();
    assert_eq!(
        (stopped["written"].as_u64(), stopped["file"].as_str()),
        (Some(25), Some("Media/Camera-01.mov")),
        "{stopped}"
    );
    run(&engine, "video_capture.disarm_video_capture", json!({})).unwrap();

    let state = engine.project.state();
    let take = state.items.on(TrackId(1)).next().expect("the take").clone();
    assert_eq!((take.kind.as_str(), take.position, take.length), (video_item::KIND, 2.0, 1.0));
    let mut reader = engine
        .video()
        .expect("Studio's video")
        .decoder()
        .open(&"Media/Camera-01.mov".into())
        .expect("the file decodes");
    assert_eq!(reader.info().frames, 25);
    let pool = video::FramePool::new(1, 16, 16);
    for frame in 0..25 {
        let writing = pool.take().unwrap();
        reader.frame(frame, &writing).unwrap();
        let handle = writing.finish(frame);
        let pixel = pool.read(handle, |read| read.pixel(8, 8)).unwrap();
        assert_eq!(
            card::number_of(pixel),
            frame,
            "frame {frame}: {pixel:08x}, made {:08x}",
            card::numbered(frame)
        );
        pool.release(handle);
    }
}

#[cfg(not(target_os = "macos"))]
#[test]
fn without_an_encoder_a_recording_is_refused_and_nothing_is_added() {
    let folder = tempfile::tempdir().unwrap();
    let (engine, _camera) = engine(folder.path());
    assert!(matches!(
        arm_and_start(&engine),
        Err(Refusal::VideoCapture(video_decoder::writer::CaptureError::Encode { .. }))
    ));
    assert_eq!(engine.project.state().items.all().len(), 0);
}

/// An app without the video part (Ignition) refuses capture by name, and
/// its pictures are one black frame: nothing decodes.
#[test]
fn without_the_video_part_capture_is_refused_by_name() {
    let engine = crate::start(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .expect("an offline engine");
    let why = run(&engine, "video_capture.disarm_video_capture", json!({}))
        .expect_err("no video part here")
        .to_string();
    assert!(why.contains("video") && why.contains("this app doesn't have"), "{why}");
    assert!(engine.video().is_none());
    assert_eq!(engine.picture_at(engine.heard_frame()), None);
    assert_eq!(engine.video_capture_state(), video_item::recording::RecordState::Idle);
}
