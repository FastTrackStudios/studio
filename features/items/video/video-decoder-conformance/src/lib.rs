//! What every `video_decoder::VideoDecoder` promises. Each implementation
//! runs them with `video_decoder_conformance::suite!(<make one>)` in a
//! test, where making one gives the decoder and the id of a clip it can
//! read: at least 25 frames of the test card (`video_decoder::card`), so
//! frame `n` is the colour that says `n`.

use media::MediaId;
use video::FramePool;
use video_decoder::{DecodeError, FrameReader, VideoDecoder, card};

/// The frame a read wrote, by the colour in its middle.
fn number(pool: &FramePool, reader: &mut dyn FrameReader, frame: u64) -> Result<u64, DecodeError> {
    let writing = pool.take().expect("a free frame");
    reader.frame(frame, &writing)?;
    let handle = writing.finish(frame);
    let (width, height) = pool.size();
    let number = pool.read(handle, |read| card::number_of(read.pixel(width / 2, height / 2))).expect("read back");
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
    assert_eq!(number(&pool, reader.as_mut(), frames), Err(DecodeError::PastTheEnd { frame: frames, frames }));
    // Two readers of one clip don't move each other.
    let mut other = decoder.open(&clip).expect("again");
    assert_eq!(number(&pool, other.as_mut(), 0), Ok(0));
    assert_eq!(number(&pool, reader.as_mut(), 7), Ok(7));
}

/// Each promise is a test in the crate that calls this.
#[macro_export]
macro_rules! suite {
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
