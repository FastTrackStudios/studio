//! A file written by the system's writer: on macOS a QuickTime movie of
//! every frame handed to it (read back by the system decoder in the
//! engine's tests/video_capture.rs); elsewhere, the typed refusal.

use crate::SystemWriter;
use media::MediaId;
use video::FrameRate;
#[cfg(target_os = "macos")]
use video_decoder::card;
use video_decoder::writer::{EncodeError, VideoEncoder};

#[cfg(target_os = "macos")]
#[test]
fn every_frame_written_is_in_the_file() {
    let folder = tempfile::tempdir().unwrap();
    let writer = SystemWriter::new();
    writer.set_folder(&folder.path().display().to_string());
    let mut file = writer
        .create(&MediaId::from("Media/take.mov"), 64, 36, FrameRate::PAL)
        .expect("a file");
    for n in 0..24_u64 {
        let colour = card::numbered(n).to_be_bytes();
        let frame: Vec<u8> = (0..64 * 36).flat_map(|_| colour).collect();
        file.write(&frame, u64::from(n == 10)).expect("a frame");
    }
    assert_eq!(file.finish().expect("finished"), 25, "24 frames, one twice");
    let written = std::fs::metadata(folder.path().join("Media/take.mov")).expect("the file").len();
    assert!(written > 1_000, "{written} bytes");
}

#[cfg(not(target_os = "macos"))]
#[test]
fn without_an_encoder_creating_says_so() {
    let refused = SystemWriter::new().create(&MediaId::from("take.mov"), 64, 36, FrameRate::PAL);
    assert!(matches!(refused, Err(EncodeError::NotAvailable { .. })));
}

#[test]
fn a_take_is_never_written_over_another() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("take.mov"), "the take before").unwrap();
    let writer = SystemWriter::new();
    writer.set_folder(&folder.path().display().to_string());
    let refused = writer.create(&MediaId::from("take.mov"), 64, 36, FrameRate::PAL);
    assert!(matches!(refused, Err(EncodeError::Failed { .. })));
    assert_eq!(std::fs::read(folder.path().join("take.mov")).unwrap(), b"the take before");
}
