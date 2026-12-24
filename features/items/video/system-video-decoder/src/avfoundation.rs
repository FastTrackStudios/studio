//! AVFoundation: an `AVURLAsset`'s video track read by an `AVAssetReader`
//! as 32-bit BGRA frames, converted to RGBA into the pool.
//!
//! A seek is a new reader whose time range starts at the frame: AVFoundation
//! decodes from the keyframe before it and hands out frames from the range's
//! start. A frame's index is its presentation time × the track's rate,
//! rounded.

use std::path::Path;

use media::MediaId;
use objc2::{rc::Retained, runtime::AnyObject};
use objc2_av_foundation::{
    AVAssetReader, AVAssetReaderStatus, AVAssetReaderTrackOutput, AVAssetTrack, AVMediaTypeAudio, AVMediaTypeVideo, AVURLAsset,
};
use objc2_core_media::{CMTime, CMTimeRange};
use objc2_core_video::{
    CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow, CVPixelBufferGetHeight, CVPixelBufferGetPixelFormatType,
    CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
    kCVPixelBufferPixelFormatTypeKey, kCVPixelFormatType_32BGRA,
};
use objc2_foundation::{NSDictionary, NSNumber, NSString, NSURL};
use video::{FrameRate, Writing, rgba};
use video_decoder::{DecodeError, FrameReader};
use video_item::VideoInfo;

/// An asset and its first video track.
struct Asset {
    asset: Retained<AVURLAsset>,
    track: Retained<AVAssetTrack>,
    info: VideoInfo,
}

fn unreadable(id: &MediaId, why: impl Into<String>) -> DecodeError {
    DecodeError::Unreadable {
        id: id.clone(),
        why: why.into(),
    }
}

/// The rate a track says (a float) as an exact fraction: a whole number,
/// or an NTSC rate (n × 1000 / 1001).
fn rate_of(fps: f64) -> FrameRate {
    let whole = fps.round();
    if (fps - whole).abs() < 0.001 {
        return FrameRate::new(whole as u32, 1);
    }
    let ntsc = (fps * 1.001).round();
    if (fps - ntsc / 1.001).abs() < 0.001 {
        return FrameRate::new(ntsc as u32 * 1_000, 1_001);
    }
    FrameRate::new((fps * 1_000.0).round() as u32, 1_000)
}

fn asset(id: &MediaId, path: &Path) -> Result<Asset, DecodeError> {
    // SAFETY: plain AVFoundation calls on objects made here, on this
    // thread; the media-type statics are AVFoundation's constants, always set.
    unsafe {
        let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
        let asset = AVURLAsset::URLAssetWithURL_options(&url, None);
        let video_type = AVMediaTypeVideo.ok_or_else(|| unreadable(id, "AVFoundation has no video media type"))?;
        #[allow(deprecated)]
        let track = asset
            .tracksWithMediaType(video_type)
            .firstObject()
            .ok_or_else(|| unreadable(id, "no video track"))?;
        #[allow(deprecated)]
        let has_audio = AVMediaTypeAudio.is_some_and(|audio| asset.tracksWithMediaType(audio).count() > 0);
        let fps = f64::from(track.nominalFrameRate());
        let size = track.naturalSize();
        let seconds = asset.duration().seconds();
        if !(fps > 0.0 && seconds > 0.0) {
            return Err(unreadable(id, format!("a rate of {fps} fps and {seconds} s")));
        }
        let rate = rate_of(fps);
        let info = VideoInfo {
            rate,
            width: size.width.round() as u32,
            height: size.height.round() as u32,
            pixel_aspect: 1.0,
            frames: rate.frames_in(seconds).round() as u64,
            has_audio,
        };
        Ok(Asset { asset, track, info })
    }
}

pub(crate) fn probe(id: &MediaId, path: &Path) -> Result<VideoInfo, DecodeError> {
    asset(id, path).map(|asset| asset.info)
}

pub(crate) fn open(id: &MediaId, path: &Path) -> Result<AvReader, DecodeError> {
    let asset = asset(id, path)?;
    let mut reader = AvReader {
        id: id.clone(),
        asset,
        reading: None,
        next: 0,
    };
    reader.seek(0)?;
    Ok(reader)
}

/// A reader of one asset, for one thread.
pub(crate) struct AvReader {
    id: MediaId,
    asset: Asset,
    reading: Option<(Retained<AVAssetReader>, Retained<AVAssetReaderTrackOutput>)>,
    next: u64,
}

// SAFETY: a reader is used by one thread at a time (`FrameReader` takes
// `&mut self`, and it's never shared); AVAssetReader, its output and the
// asset may be used from any thread, one at a time.
unsafe impl Send for AvReader {}

impl AvReader {
    /// A reader from frame `frame` to the end.
    fn start_at(&self, frame: u64) -> Result<(Retained<AVAssetReader>, Retained<AVAssetReaderTrackOutput>), DecodeError> {
        let rate = self.asset.info.rate;
        // SAFETY: AVFoundation calls on objects made here or held by this
        // reader; the pixel-format key is CoreVideo's constant, a CFString
        // toll-free bridged to NSString.
        unsafe {
            let reader = AVAssetReader::assetReaderWithAsset_error(&self.asset.asset)
                .map_err(|why| unreadable(&self.id, why.localizedDescription().to_string()))?;
            let key: &NSString = &*(kCVPixelBufferPixelFormatTypeKey as *const _ as *const NSString);
            let format = NSNumber::new_u32(kCVPixelFormatType_32BGRA);
            let settings = NSDictionary::<NSString, AnyObject>::from_slices(&[key], &[format.as_ref()]);
            let output = AVAssetReaderTrackOutput::assetReaderTrackOutputWithTrack_outputSettings(&self.asset.track, Some(&settings));
            output.setAlwaysCopiesSampleData(false);
            // The timescale: per-frame steps at this rate, exactly.
            let scale = rate.frames as i32;
            let start = CMTime::new(i64::try_from(frame).unwrap_or(i64::MAX) * i64::from(rate.per), scale);
            let length = CMTime::new(
                i64::try_from(self.asset.info.frames.saturating_sub(frame) + 1).unwrap_or(i64::MAX) * i64::from(rate.per),
                scale,
            );
            reader.setTimeRange(CMTimeRange { start, duration: length });
            if !reader.canAddOutput(&output) {
                return Err(unreadable(&self.id, "its video can't be read as BGRA"));
            }
            reader.addOutput(&output);
            if !reader.startReading() {
                return Err(unreadable(&self.id, "AVAssetReader wouldn't start"));
            }
            Ok((reader, output))
        }
    }
}

impl FrameReader for AvReader {
    fn info(&self) -> VideoInfo {
        self.asset.info
    }

    fn seek(&mut self, frame: u64) -> Result<(), DecodeError> {
        let frames = self.asset.info.frames;
        if frame >= frames {
            return Err(DecodeError::PastTheEnd { frame, frames });
        }
        self.reading = Some(self.start_at(frame)?);
        self.next = frame;
        Ok(())
    }

    fn frame(&mut self, frame: u64, into: &Writing<'_>) -> Result<(), DecodeError> {
        let frames = self.asset.info.frames;
        if frame >= frames {
            return Err(DecodeError::PastTheEnd { frame, frames });
        }
        if frame != self.next || self.reading.is_none() {
            self.seek(frame)?;
        }
        let rate = self.asset.info.rate;
        let Some((reader, output)) = &self.reading else {
            unreachable!("seeked above")
        };
        loop {
            // SAFETY: AVFoundation and CoreMedia calls on the sample buffers
            // this reader's output hands out, on this thread.
            let sample = unsafe { output.copyNextSampleBuffer() };
            let Some(sample) = sample else {
                // SAFETY: as above.
                let failed = unsafe {
                    (reader.status() == AVAssetReaderStatus::Failed)
                        .then(|| reader.error().map(|why| why.localizedDescription().to_string()))
                };
                self.reading = None;
                return Err(match failed {
                    Some(why) => unreadable(&self.id, format!("AVAssetReader failed: {}", why.unwrap_or_default())),
                    None => DecodeError::PastTheEnd { frame, frames },
                });
            };
            // SAFETY: as above.
            let (time, image) = unsafe { (sample.presentation_time_stamp().seconds(), sample.image_buffer()) };
            let index = rate.frame_at(time).max(0) as u64;
            let Some(image) = image else { continue };
            if index < frame {
                continue; // decoded from the keyframe before it
            }
            write(&image, into).map_err(|why| unreadable(&self.id, why))?;
            self.next = index + 1;
            return Ok(());
        }
    }
}

/// A BGRA pixel buffer into `into`, RGBA, scaled to its size (nearest pixel).
fn write(image: &objc2_core_video::CVPixelBuffer, into: &Writing<'_>) -> Result<(), String> {
    if CVPixelBufferGetPixelFormatType(image) != kCVPixelFormatType_32BGRA {
        return Err("a frame that isn't BGRA".into());
    }
    // SAFETY: the base address is locked (read only) while it's read, and
    // read within its height × bytes per row; unlocked after.
    unsafe {
        if CVPixelBufferLockBaseAddress(image, CVPixelBufferLockFlags::ReadOnly) != 0 {
            return Err("its pixels couldn't be locked".into());
        }
        let (width, height, row) = (
            CVPixelBufferGetWidth(image),
            CVPixelBufferGetHeight(image),
            CVPixelBufferGetBytesPerRow(image),
        );
        let base = CVPixelBufferGetBaseAddress(image) as *const u8;
        if !base.is_null() && width > 0 && height > 0 {
            let bytes = std::slice::from_raw_parts(base, row * height);
            let (out_width, out_height) = into.size();
            let pixels = into.pixels();
            for y in 0..out_height as usize {
                let source = &bytes[(y * height / out_height as usize) * row..];
                for x in 0..out_width as usize {
                    let at = (x * width / out_width as usize) * 4;
                    let (blue, green, red) = (source[at], source[at + 1], source[at + 2]);
                    pixels[y * out_width as usize + x].store(rgba(red, green, blue, 255), std::sync::atomic::Ordering::Relaxed);
                }
            }
        }
        CVPixelBufferUnlockBaseAddress(image, CVPixelBufferLockFlags::ReadOnly);
    }
    Ok(())
}
