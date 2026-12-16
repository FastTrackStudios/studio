//! The system writer keeps the writer's promises where it writes (macOS);
//! elsewhere it refuses (tests/write.rs).

#[cfg(target_os = "macos")]
video_decoder_conformance::suite!(writer: crate::SystemWriter::new);
