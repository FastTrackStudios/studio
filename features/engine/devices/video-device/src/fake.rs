//! A device for tests: sources are plugged in and pulled out when the test
//! says, and frames arrive when the test says, each a solid colour that is
//! its own index, so a test can tell every frame apart.

use alloc::{boxed::Box, string::String, vec, vec::Vec};

use crate::{CaptureFormat, CaptureSource, CaptureSourceId, CapturedFrame, FrameCallback, Status, VideoDevice, VideoDeviceError};

/// A camera for tests: 4×2 RGBA at 25 fps, or 30.
pub fn camera(id: &str) -> CaptureSource {
    use crate::{FrameRate, PixelFormat};
    let format = |rate| CaptureFormat {
        width: 4,
        height: 2,
        rate,
        pixels: PixelFormat::Rgba8,
    };
    CaptureSource {
        id: id.into(),
        name: String::from(id),
        formats: vec![format(FrameRate::PAL), format(FrameRate::THIRTY)],
    }
}

/// Sources by hand: [`plug`](Self::plug), [`unplug`](Self::unplug), and
/// [`capture`](Self::capture) some frames.
#[derive(Default)]
pub struct FakeVideoDevice {
    sources: Vec<CaptureSource>,
    open: Option<Box<dyn FrameCallback>>,
    status: Status,
    pixels: Vec<u8>,
}

impl FakeVideoDevice {
    /// One camera, `camera`, plugged in.
    pub fn new() -> Self {
        let mut device = Self::default();
        device.plug(camera("camera"));
        device
    }

    /// A source appears (or comes back, with its formats now).
    pub fn plug(&mut self, source: CaptureSource) {
        self.sources.retain(|other| other.id != source.id);
        self.sources.push(source);
    }

    /// A source goes away; if it was open, it closes and is counted lost.
    pub fn unplug(&mut self, id: &CaptureSourceId) {
        self.sources.retain(|source| &source.id != id);
        if self.status.open.as_ref().is_some_and(|(open, _)| open == id) {
            self.close();
            self.status.lost += 1;
        }
    }

    /// Deliver `frames` frames, each filled with its index's low byte, on
    /// a clock that starts at 0 when the source opened.
    pub fn capture(&mut self, frames: u64) -> Result<(), VideoDeviceError> {
        self.capture_painted(frames, |index, pixels| pixels.fill(index as u8))
    }

    /// [`capture`](Self::capture), each frame's pixels painted by `paint`
    /// (its index, its bytes in the open format).
    pub fn capture_painted(&mut self, frames: u64, mut paint: impl FnMut(u64, &mut [u8])) -> Result<(), VideoDeviceError> {
        let (Some(callback), Some((_, format))) = (&mut self.open, &self.status.open) else {
            return Err(VideoDeviceError::NotOpen);
        };
        let rate = format.rate;
        for _ in 0..frames {
            let index = self.status.frames + self.status.dropped;
            paint(index, &mut self.pixels);
            callback.frame(&CapturedFrame {
                index,
                captured_nanos: rate.nanos(index),
                pixels: &self.pixels,
            });
            self.status.frames += 1;
        }
        Ok(())
    }

    /// The device drops the next frame.
    pub fn drop_frame(&mut self) {
        self.status.dropped += 1;
    }
}

impl VideoDevice for FakeVideoDevice {
    fn name(&self) -> String {
        "fake".into()
    }

    fn sources(&self) -> Vec<CaptureSource> {
        self.sources.clone()
    }

    fn open(&mut self, source: &CaptureSourceId, format: CaptureFormat, callback: Box<dyn FrameCallback>) -> Result<(), VideoDeviceError> {
        if self.open.is_some() {
            return Err(VideoDeviceError::AlreadyOpen);
        }
        let listed = self
            .sources
            .iter()
            .find(|listed| &listed.id == source)
            .ok_or_else(|| VideoDeviceError::NoSuchSource { id: source.clone() })?;
        if !listed.formats.contains(&format) {
            return Err(VideoDeviceError::Unsupported {
                id: source.clone(),
                format,
            });
        }
        self.pixels = vec![0; format.frame_bytes()];
        self.open = Some(callback);
        self.status = Status {
            open: Some((source.clone(), format)),
            frames: 0,
            dropped: 0,
            lost: self.status.lost,
        };
        Ok(())
    }

    fn close(&mut self) {
        self.open = None;
        self.status.open = None;
    }

    fn status(&self) -> Status {
        self.status.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_captures_only_once_open_and_skips_an_index_for_a_dropped_frame() {
        let mut device = FakeVideoDevice::new();
        assert_eq!(device.capture(1), Err(VideoDeviceError::NotOpen));
        let seen = alloc::sync::Arc::new(core::sync::atomic::AtomicU64::new(0));
        let last = seen.clone();
        let format = camera("camera").formats[0];
        let callback = move |frame: &CapturedFrame<'_>| last.store(frame.index, core::sync::atomic::Ordering::Relaxed);
        device.open(&"camera".into(), format, Box::new(callback)).unwrap();
        device.capture(2).unwrap();
        device.drop_frame();
        device.capture(1).unwrap();
        assert_eq!(seen.load(core::sync::atomic::Ordering::Relaxed), 3);
        assert_eq!((device.status().frames, device.status().dropped), (3, 1));
    }
}
