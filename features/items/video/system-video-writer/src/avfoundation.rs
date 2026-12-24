//! AVAssetWriter: H.264 in a QuickTime movie, frames as BGRA pixel buffers
//! from the adaptor's pool, each presented at its slot's time.

use std::{
    path::Path,
    ptr::NonNull,
    time::{Duration, Instant},
};

use media::MediaId;
use objc2::{rc::Retained, runtime::AnyObject};
use objc2_av_foundation::{
    AVAssetWriter, AVAssetWriterInput, AVAssetWriterInputPixelBufferAdaptor, AVAssetWriterStatus, AVFileTypeQuickTimeMovie,
    AVMediaTypeVideo, AVVideoCodecKey, AVVideoCodecTypeH264, AVVideoColorPrimaries_ITU_R_709_2, AVVideoColorPrimariesKey,
    AVVideoColorPropertiesKey, AVVideoHeightKey, AVVideoTransferFunction_ITU_R_709_2, AVVideoTransferFunctionKey, AVVideoWidthKey,
    AVVideoYCbCrMatrix_ITU_R_709_2, AVVideoYCbCrMatrixKey,
};
use objc2_core_foundation::CFRetained;
use objc2_core_media::CMTime;
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags,
    CVPixelBufferPool, CVPixelBufferUnlockBaseAddress, kCVPixelBufferHeightKey, kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferWidthKey,
    kCVPixelFormatType_32BGRA,
};
use objc2_foundation::{NSDictionary, NSNumber, NSString, NSURL};
use video::FrameRate;
use video_decoder::writer::{EncodeError, VideoFileWriter};

fn failed(file: &MediaId, why: impl Into<String>) -> EncodeError {
    EncodeError::Failed {
        file: file.clone(),
        why: why.into(),
    }
}

/// A file being written.
pub(crate) struct AvWriter {
    file: MediaId,
    writer: Retained<AVAssetWriter>,
    input: Retained<AVAssetWriterInput>,
    adaptor: Retained<AVAssetWriterInputPixelBufferAdaptor>,
    width: usize,
    height: usize,
    rate: FrameRate,
    /// The next slot's index.
    next: u64,
}

// SAFETY: a writer is used by one thread at a time (`VideoFileWriter`
// takes `&mut self`, and it's never shared); AVAssetWriter and its input
// may be used from any thread, one at a time.
unsafe impl Send for AvWriter {}

/// A CoreFoundation string constant as the NSString it's toll-free bridged to.
fn ns(key: &objc2_core_foundation::CFString) -> &NSString {
    // SAFETY: CFString and NSString are toll-free bridged.
    unsafe { &*(key as *const _ as *const NSString) }
}

pub(crate) fn create(file: &MediaId, path: &Path, width: u32, height: u32, rate: FrameRate) -> Result<AvWriter, EncodeError> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(|why| failed(file, why.to_string()))?;
    }
    let _ = std::fs::remove_file(path);
    // SAFETY: AVFoundation calls on objects made here, on this thread; the
    // keys and types are AVFoundation's and CoreVideo's constants.
    unsafe {
        let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
        let kind = AVFileTypeQuickTimeMovie.ok_or_else(|| failed(file, "no QuickTime file type"))?;
        let writer = AVAssetWriter::assetWriterWithURL_fileType_error(&url, kind)
            .map_err(|why| failed(file, why.localizedDescription().to_string()))?;
        let (codec_key, codec, width_key, height_key) = match (AVVideoCodecKey, AVVideoCodecTypeH264, AVVideoWidthKey, AVVideoHeightKey) {
            (Some(a), Some(b), Some(c), Some(d)) => (a, b, c, d),
            _ => return Err(failed(file, "AVFoundation's video settings keys are missing")),
        };
        let (wide, high) = (NSNumber::new_u32(width), NSNumber::new_u32(height));
        // Tagged BT.709 throughout, so what reads it converts the colours
        // back as they were made (untagged, a pure green came back with a
        // fifth of red in it).
        let colour = match (
            AVVideoColorPropertiesKey,
            AVVideoColorPrimariesKey,
            AVVideoColorPrimaries_ITU_R_709_2,
            AVVideoTransferFunctionKey,
            AVVideoTransferFunction_ITU_R_709_2,
            AVVideoYCbCrMatrixKey,
            AVVideoYCbCrMatrix_ITU_R_709_2,
        ) {
            (Some(key), Some(primaries), Some(bt709), Some(transfer), Some(transfer_709), Some(matrix), Some(matrix_709)) => Some((
                key,
                NSDictionary::<NSString, AnyObject>::from_slices(
                    &[primaries, transfer, matrix],
                    &[bt709.as_ref(), transfer_709.as_ref(), matrix_709.as_ref()],
                ),
            )),
            _ => None,
        };
        let settings = match &colour {
            Some((key, properties)) => NSDictionary::<NSString, AnyObject>::from_slices(
                &[codec_key, width_key, height_key, key],
                &[codec.as_ref(), wide.as_ref(), high.as_ref(), properties.as_ref()],
            ),
            None => NSDictionary::<NSString, AnyObject>::from_slices(
                &[codec_key, width_key, height_key],
                &[codec.as_ref(), wide.as_ref(), high.as_ref()],
            ),
        };
        let video = AVMediaTypeVideo.ok_or_else(|| failed(file, "no video media type"))?;
        let input = AVAssetWriterInput::assetWriterInputWithMediaType_outputSettings(video, Some(&settings));
        input.setExpectsMediaDataInRealTime(false);
        let format = NSNumber::new_u32(kCVPixelFormatType_32BGRA);
        let attributes = NSDictionary::<NSString, AnyObject>::from_slices(
            &[
                ns(kCVPixelBufferPixelFormatTypeKey),
                ns(kCVPixelBufferWidthKey),
                ns(kCVPixelBufferHeightKey),
            ],
            &[format.as_ref(), wide.as_ref(), high.as_ref()],
        );
        let adaptor =
            AVAssetWriterInputPixelBufferAdaptor::assetWriterInputPixelBufferAdaptorWithAssetWriterInput_sourcePixelBufferAttributes(
                &input,
                Some(&attributes),
            );
        if !writer.canAddInput(&input) {
            return Err(failed(file, "the writer won't take an H.264 input"));
        }
        writer.addInput(&input);
        if !writer.startWriting() {
            let why = writer.error().map(|why| why.localizedDescription().to_string()).unwrap_or_default();
            return Err(failed(file, format!("the writer wouldn't start: {why}")));
        }
        writer.startSessionAtSourceTime(CMTime::new(0, rate.frames as i32));
        Ok(AvWriter {
            file: file.clone(),
            writer,
            input,
            adaptor,
            width: width as usize,
            height: height as usize,
            rate,
            next: 0,
        })
    }
}

/// How long a frame waits for the encoder: on a busy Mac its first frames
/// take several seconds.
const READY_WITHIN: Duration = Duration::from_secs(20);

impl AvWriter {
    /// Waits for the input to take a frame; a writer thread may wait. An
    /// append to an input that isn't ready throws an Objective-C exception,
    /// which ends the process, so not ready in time is an error here.
    fn wait_until_ready(&self) -> Result<(), EncodeError> {
        let asked = Instant::now();
        // SAFETY: AVFoundation calls on this writer's objects.
        while unsafe { !self.input.isReadyForMoreMediaData() } {
            if unsafe { self.writer.status() } != AVAssetWriterStatus::Writing {
                let why = unsafe { self.writer.error() }
                    .map(|why| why.localizedDescription().to_string())
                    .unwrap_or_default();
                return Err(failed(&self.file, format!("the writer stopped: {why}")));
            }
            if asked.elapsed() > READY_WITHIN {
                return Err(failed(&self.file, "the encoder took no frame in time"));
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(())
    }

    /// One frame, RGBA, presented at slot `slot`.
    fn append(&mut self, rgba: &[u8], slot: u64) -> Result<(), EncodeError> {
        if rgba.len() < self.width * self.height * 4 {
            return Err(failed(&self.file, "a frame smaller than the file"));
        }
        // SAFETY: AVFoundation and CoreVideo calls on this writer's objects;
        // the buffer comes from the adaptor's pool, its base address locked
        // while written within its height × bytes per row.
        unsafe {
            self.wait_until_ready()?;
            let pool = self
                .adaptor
                .pixelBufferPool()
                .ok_or_else(|| failed(&self.file, "the writer has no pixel buffer pool"))?;
            let mut made: *mut CVPixelBuffer = std::ptr::null_mut();
            if CVPixelBufferPool::create_pixel_buffer(None, &pool, NonNull::from(&mut made)) != 0 || made.is_null() {
                return Err(failed(&self.file, "no pixel buffer"));
            }
            let buffer: CFRetained<CVPixelBuffer> = CFRetained::from_raw(NonNull::new_unchecked(made));
            if CVPixelBufferLockBaseAddress(&buffer, CVPixelBufferLockFlags(0)) != 0 {
                return Err(failed(&self.file, "its pixels couldn't be locked"));
            }
            let row = CVPixelBufferGetBytesPerRow(&buffer);
            let base = CVPixelBufferGetBaseAddress(&buffer) as *mut u8;
            let bytes = std::slice::from_raw_parts_mut(base, row * self.height);
            for y in 0..self.height {
                for x in 0..self.width {
                    let (from, to) = ((y * self.width + x) * 4, y * row + x * 4);
                    bytes[to..to + 4].copy_from_slice(&[rgba[from + 2], rgba[from + 1], rgba[from], rgba[from + 3]]);
                }
            }
            CVPixelBufferUnlockBaseAddress(&buffer, CVPixelBufferLockFlags(0));
            let time = CMTime::new(
                i64::try_from(slot).unwrap_or(i64::MAX) * i64::from(self.rate.per),
                self.rate.frames as i32,
            );
            if !self.adaptor.appendPixelBuffer_withPresentationTime(&buffer, time) {
                let why = self
                    .writer
                    .error()
                    .map(|why| why.localizedDescription().to_string())
                    .unwrap_or_default();
                return Err(failed(&self.file, format!("a frame wasn't taken: {why}")));
            }
        }
        Ok(())
    }
}

impl VideoFileWriter for AvWriter {
    fn write(&mut self, rgba: &[u8], repeat: u64) -> Result<(), EncodeError> {
        for _ in 0..=repeat {
            self.append(rgba, self.next)?;
            self.next += 1;
        }
        Ok(())
    }

    fn finish(self: Box<Self>) -> Result<u64, EncodeError> {
        // SAFETY: AVFoundation calls on this writer's objects.
        unsafe {
            self.input.markAsFinished();
            #[allow(deprecated)]
            if !self.writer.finishWriting() {
                let why = self
                    .writer
                    .error()
                    .map(|why| why.localizedDescription().to_string())
                    .unwrap_or_default();
                return Err(failed(&self.file, format!("it couldn't be finished: {why}")));
            }
        }
        Ok(self.next)
    }
}
