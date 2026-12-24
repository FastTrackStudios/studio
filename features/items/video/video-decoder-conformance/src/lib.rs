//! What every `video_decoder::VideoDecoder` promises. Each implementation
//! runs them with `video_decoder_conformance::suite!(<make one>)` in a
//! test, where making one gives the decoder and the id of a clip it can
//! read: at least 25 frames of the test card (`video_decoder::card`), so
//! frame `n` is the colour that says `n`.

use media::MediaId;
use video::FramePool;
use video_decoder::{DecodeError, FrameReader, VideoDecoder, card, writer::VideoEncoder};

/// The frame a read wrote, by the colour in its middle.
fn number(pool: &FramePool, reader: &mut dyn FrameReader, frame: u64) -> Result<u64, DecodeError> {
    let writing = pool.take().expect("a free frame");
    reader.frame(frame, &writing)?;
    let handle = writing.finish(frame);
    let (width, height) = pool.size();
    let number = pool
        .read(handle, |read| card::number_of(read.pixel(width / 2, height / 2)))
        .expect("read back");
    pool.release(handle);
    Ok(number)
}

/// A clip's probe says what it is; a file that isn't there is refused.
pub fn a_clip_is_probed_and_a_missing_one_refused<D: VideoDecoder>(new: impl Fn() -> (D, MediaId)) {
    let (decoder, clip) = new();
    let info = decoder.probe(&clip).expect("the clip probes");
    assert!(info.is_valid() && info.frames >= 25, "{info:?}");
    let missing = MediaId::from("no such clip.mov");
    assert!(matches!(decoder.probe(&missing), Err(DecodeError::NotFound { .. })));
    assert!(matches!(decoder.open(&missing), Err(DecodeError::NotFound { .. })));
}

/// Frames read in order are the frames, by their colour.
pub fn frames_read_in_order_are_the_clips_frames<D: VideoDecoder>(new: impl Fn() -> (D, MediaId)) {
    let (decoder, clip) = new();
    let mut reader = decoder.open(&clip).expect("the clip opens");
    let pool = FramePool::new(2, 16, 16);
    for frame in 0..25 {
        assert_eq!(number(&pool, reader.as_mut(), frame), Ok(frame), "frame {frame}");
    }
}

/// A seek, a frame asked for out of order, and one past the end.
pub fn a_reader_goes_where_its_asked<D: VideoDecoder>(new: impl Fn() -> (D, MediaId)) {
    let (decoder, clip) = new();
    let mut reader = decoder.open(&clip).expect("the clip opens");
    let frames = reader.info().frames;
    let pool = FramePool::new(2, 16, 16);
    reader.seek(17).expect("a seek");
    assert_eq!(number(&pool, reader.as_mut(), 17), Ok(17));
    assert_eq!(number(&pool, reader.as_mut(), 5), Ok(5), "back, out of order");
    assert_eq!(number(&pool, reader.as_mut(), 6), Ok(6));
    assert_eq!(
        number(&pool, reader.as_mut(), frames),
        Err(DecodeError::PastTheEnd { frame: frames, frames })
    );
    // Two readers of one clip don't move each other.
    let mut other = decoder.open(&clip).expect("again");
    assert_eq!(number(&pool, other.as_mut(), 0), Ok(0));
    assert_eq!(number(&pool, reader.as_mut(), 7), Ok(7));
}

/// A folder of its own for one promise, removed when dropped.
struct Folder(std::path::PathBuf);

impl Folder {
    fn new() -> Folder {
        // layout:allow(static) a count of folders made, so each promise's is its own
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("video-writer-conformance-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&path).expect("a temporary folder");
        Folder(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // Ours, made above; failing to tidy up leaves one small file.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A writer takes frames, each written once and again as many times as it
/// repeats, and its finished file holds them all.
pub fn frames_written_and_repeated_are_all_in_the_file<E: VideoEncoder>(new: impl Fn() -> E) {
    let folder = Folder::new();
    let encoder = new();
    encoder.set_folder(&folder.0.to_string_lossy());
    let mut file = encoder
        .create(&MediaId::from("written.mov"), 32, 18, video::FrameRate::PAL)
        .expect("a file");
    for frame in 0..10_u64 {
        let colour = card::numbered(frame).to_be_bytes();
        let pixels: Vec<u8> = (0..32 * 18).flat_map(|_| colour).collect();
        file.write(&pixels, if frame == 4 { 2 } else { 0 }).expect("a frame");
    }
    assert_eq!(file.finish(), Ok(12), "ten frames, one written three times");
    assert!(folder.0.join("written.mov").is_file(), "where it was asked for");
}

/// Each promise is a test in the crate that calls this.
#[macro_export]
macro_rules! suite {
    (writer: $new:expr) => {
        /// The video writer's promises (`video-decoder-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn frames_written_and_repeated_are_all_in_the_file() {
                $crate::frames_written_and_repeated_are_all_in_the_file($new);
            }
        }
    };
    ($new:expr) => {
        /// The video decoder's promises (`video-decoder-conformance`), one test each.
        #[allow(unused_imports)]
        mod conformance {
            use super::*;

            #[test]
            fn a_clip_is_probed_and_a_missing_one_refused() {
                $crate::a_clip_is_probed_and_a_missing_one_refused($new);
            }

            #[test]
            fn frames_read_in_order_are_the_clips_frames() {
                $crate::frames_read_in_order_are_the_clips_frames($new);
            }

            #[test]
            fn a_reader_goes_where_its_asked() {
                $crate::a_reader_goes_where_its_asked($new);
            }
        }
    };
}
