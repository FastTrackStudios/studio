//! A [`VideoDecoder`] for tests: the media it's told about, each frame a
//! solid colour numbered by its index (`video_decoder::card`), optionally
//! slow, remembering which thread read which frame. It keeps the
//! contract's promises (`video-decoder-conformance`).

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use media::MediaId;
use video::Writing;
use video_decoder::{DecodeError, FrameReader, VideoDecoder, card};
use video_item::VideoInfo;

#[derive(Default)]
struct Shared {
    media: BTreeMap<MediaId, VideoInfo>,
    /// How long each frame takes.
    pause: Duration,
    /// The frame that can't be decoded.
    broken: Option<u64>,
    /// Each frame read: the reading thread's name, and the frame.
    reads: Vec<(String, u64)>,
    seeks: u64,
}

/// The fake.
#[derive(Clone, Default)]
pub struct FakeDecoder {
    shared: Arc<Mutex<Shared>>,
}

impl FakeDecoder {
    pub fn new() -> FakeDecoder {
        FakeDecoder::default()
    }

    /// `id` is a video that is `info`.
    pub fn with(self, id: impl Into<MediaId>, info: VideoInfo) -> FakeDecoder {
        self.shared().media.insert(id.into(), info);
        self
    }

    /// Each frame takes `pause` to decode.
    pub fn slow(self, pause: Duration) -> FakeDecoder {
        self.shared().pause = pause;
        self
    }

    /// Frame `frame` can't be decoded (a damaged file).
    pub fn broken_at(self, frame: u64) -> FakeDecoder {
        self.shared().broken = Some(frame);
        self
    }

    /// Every frame read so far, in order, with the thread that read it.
    pub fn reads(&self) -> Vec<(String, u64)> {
        self.shared().reads.clone()
    }

    /// How many times a reader went somewhere other than the next frame.
    pub fn seeks(&self) -> u64 {
        self.shared().seeks
    }

    fn shared(&self) -> std::sync::MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl VideoDecoder for FakeDecoder {
    fn probe(&self, id: &MediaId) -> Result<VideoInfo, DecodeError> {
        self.shared()
            .media
            .get(id)
            .copied()
            .ok_or_else(|| DecodeError::NotFound { id: id.clone() })
    }

    fn open(&self, id: &MediaId) -> Result<Box<dyn FrameReader>, DecodeError> {
        let info = self.probe(id)?;
        Ok(Box::new(FakeReader {
            decoder: self.clone(),
            id: id.clone(),
            info,
            next: 0,
        }))
    }

    fn set_folder(&self, _: &str) {}
}

struct FakeReader {
    decoder: FakeDecoder,
    id: MediaId,
    info: VideoInfo,
    next: u64,
}

impl FrameReader for FakeReader {
    fn info(&self) -> VideoInfo {
        self.info
    }

    fn seek(&mut self, frame: u64) -> Result<(), DecodeError> {
        self.decoder.shared().seeks += 1;
        self.next = frame;
        Ok(())
    }

    fn frame(&mut self, frame: u64, into: &Writing<'_>) -> Result<(), DecodeError> {
        if frame >= self.info.frames {
            return Err(DecodeError::PastTheEnd {
                frame,
                frames: self.info.frames,
            });
        }
        if frame != self.next {
            self.seek(frame)?;
        }
        let pause = {
            let mut shared = self.decoder.shared();
            if shared.broken == Some(frame) {
                return Err(DecodeError::Unreadable {
                    id: self.id.clone(),
                    why: format!("frame {frame} is damaged"),
                });
            }
            let thread = std::thread::current().name().unwrap_or("").to_owned();
            shared.reads.push((thread, frame));
            shared.pause
        };
        if !pause.is_zero() {
            std::thread::sleep(pause);
        }
        into.fill(card::numbered(frame));
        self.next = frame + 1;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
