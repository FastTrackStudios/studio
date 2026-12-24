//! What every [`VideoDevice`] promises. Each implementation runs these with
//! `video_device_conformance::suite!(<make one>, <capture n frames>, <pull
//! out a source>)` in a test. One that can't run in a test (a real camera)
//! still names the suite, with `ignore = "why",` first, so the skip is
//! visible.
//!
//! The device must list at least one source when made.

use std::sync::{Arc, Mutex};

use video_device::{CaptureFormat, CaptureSourceId, CapturedFrame, Status, VideoDevice, VideoDeviceError};

/// What the callback saw: (index, captured_nanos, pixel bytes) per frame.
type Seen = Arc<Mutex<Vec<(u64, u64, usize)>>>;

fn recorder() -> (Seen, impl FnMut(&CapturedFrame<'_>) + Send + 'static) {
    let seen: Seen = Arc::default();
    let into = seen.clone();
    let callback = move |frame: &CapturedFrame<'_>| {
        into.lock()
            .expect("one writer")
            .push((frame.index, frame.captured_nanos, frame.pixels.len()));
    };
    (seen, callback)
}

/// The first source and its first format.
fn first<D: VideoDevice>(device: &D) -> (CaptureSourceId, CaptureFormat) {
    let source = device.sources().into_iter().next().expect("the device lists a source");
    (source.id, source.formats[0])
}

/// It lists its sources, each once and each with a format it can capture
/// in, and has nothing open until asked.
pub fn it_lists_sources_each_with_formats<D: VideoDevice>(new: impl Fn() -> D) {
    let device = new();
    let sources = device.sources();
    assert!(!sources.is_empty(), "the suite needs a source to open");
    for (n, source) in sources.iter().enumerate() {
        assert!(!source.formats.is_empty(), "{} lists no format", source.id.0);
        assert!(
            source
                .formats
                .iter()
                .all(|format| format.rate.is_valid() && format.width > 0 && format.height > 0),
            "{} lists a format it can't capture in",
            source.id.0
        );
        assert!(
            sources[..n].iter().all(|other| other.id != source.id),
            "{} is listed twice",
            source.id.0
        );
    }
    assert_eq!(device.status(), Status::default(), "nothing is open until asked");
}

/// It opens a listed source in a listed format, once; an unknown source,
/// an unlisted format or a second open is refused and leaves what was
/// open as it was.
pub fn it_opens_a_listed_source_once_and_refuses_the_rest<D: VideoDevice>(new: impl Fn() -> D) {
    let mut device = new();
    let (id, format) = first(&device);
    let unknown: CaptureSourceId = "no such source, surely".into();
    assert_eq!(
        device.open(&unknown, format, Box::new(|_: &CapturedFrame<'_>| {})),
        Err(VideoDeviceError::NoSuchSource { id: unknown })
    );
    let unlisted = CaptureFormat {
        width: format.width + 7,
        ..format
    };
    assert_eq!(
        device.open(&id, unlisted, Box::new(|_: &CapturedFrame<'_>| {})),
        Err(VideoDeviceError::Unsupported {
            id: id.clone(),
            format: unlisted
        })
    );
    assert_eq!(device.status().open, None, "a refused open opens nothing");
    device
        .open(&id, format, Box::new(|_: &CapturedFrame<'_>| {}))
        .expect("a listed source opens");
    assert_eq!(
        device.open(&id, format, Box::new(|_: &CapturedFrame<'_>| {})),
        Err(VideoDeviceError::AlreadyOpen)
    );
    assert_eq!(device.status().open, Some((id, format)), "the status says what it opened");
}

/// Open, it delivers frames in order, each with a larger index and a
/// capture time no earlier than the last, each a whole frame; its status
/// counts them; closed, it delivers none.
pub fn it_delivers_whole_frames_in_order_until_closed<D: VideoDevice>(new: impl Fn() -> D, mut capture: impl FnMut(&mut D, u64)) {
    let mut device = new();
    let (id, format) = first(&device);
    let (seen, callback) = recorder();
    device.open(&id, format, Box::new(callback)).expect("a listed source opens");
    capture(&mut device, 10);
    let frames = seen.lock().expect("one writer").clone();
    assert!(frames.len() >= 10, "it captured the frames asked for");
    assert!(
        frames.windows(2).all(|pair| pair[1].0 > pair[0].0 && pair[1].1 >= pair[0].1),
        "in order"
    );
    assert!(frames.iter().all(|frame| frame.2 == format.frame_bytes()), "whole frames");
    assert_eq!(device.status().frames, frames.len() as u64, "the status counts them");
    device.close();
    assert_eq!(device.status().open, None);
    let before = seen.lock().expect("one writer").len();
    device.close();
    assert_eq!(seen.lock().expect("one writer").len(), before, "nothing after closing");
}

/// A source that goes away while open closes it and is counted lost; it's
/// no longer listed, and opening it is refused.
pub fn a_source_that_goes_away_closes_and_is_counted<D: VideoDevice>(
    new: impl Fn() -> D,
    mut unplug: impl FnMut(&mut D, &CaptureSourceId),
) {
    let mut device = new();
    let (id, format) = first(&device);
    device
        .open(&id, format, Box::new(|_: &CapturedFrame<'_>| {}))
        .expect("a listed source opens");
    unplug(&mut device, &id);
    let status = device.status();
    assert_eq!((status.open, status.lost), (None, 1));
    assert!(device.sources().iter().all(|source| source.id != id), "no longer listed");
    assert_eq!(
        device.open(&id, format, Box::new(|_: &CapturedFrame<'_>| {})),
        Err(VideoDeviceError::NoSuchSource { id })
    );
}

/// Every promise above as a `#[test]` of its own, in a module called
/// `conformance`: a way to make one, to capture some frames, and to pull a
/// source out; `ignore = "why",` first for a device no test can drive.
#[macro_export]
macro_rules! suite {
    (ignore = $why:literal, $new:expr, $capture:expr, $unplug:expr) => {
        $crate::suite!(@tests #[ignore = $why], $new, $capture, $unplug);
    };
    ($new:expr, $capture:expr, $unplug:expr) => {
        $crate::suite!(@tests, $new, $capture, $unplug);
    };
    (@tests $(#[$attr:meta])?, $new:expr, $capture:expr, $unplug:expr) => {
        /// The video device's promises (`video-device-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            $(#[$attr])?
            fn it_lists_sources_each_with_formats() {
                $crate::it_lists_sources_each_with_formats($new);
            }

            #[test]
            $(#[$attr])?
            fn it_opens_a_listed_source_once_and_refuses_the_rest() {
                $crate::it_opens_a_listed_source_once_and_refuses_the_rest($new);
            }

            #[test]
            $(#[$attr])?
            fn it_delivers_whole_frames_in_order_until_closed() {
                $crate::it_delivers_whole_frames_in_order_until_closed($new, $capture);
            }

            #[test]
            $(#[$attr])?
            fn a_source_that_goes_away_closes_and_is_counted() {
                $crate::a_source_that_goes_away_closes_and_is_counted($new, $unplug);
            }
        }
    };
}

#[cfg(test)]
mod tests;
