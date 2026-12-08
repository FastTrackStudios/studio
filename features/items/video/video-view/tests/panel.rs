//! The video panel in the view bench (`view-test`), headless: its pictures
//! from the fake decoder (frame n is the card colour that says n), worked
//! out for the playhead as the app's are: the frame a video item from 1 s,
//! 0.2 s into its 25 fps media, shows then. A seek shows that frame; a
//! second of playing moves 25 frames on; the panel's middle is the frame's
//! colour.

use std::{cell::RefCell, rc::Rc, sync::Arc};

use timeline_view_model::Edit;
use transport::TransportAction;
use video::{FrameHandle, FramePool, FrameRate};
use video_decoder::{FrameReader, VideoDecoder, card};
use video_decoder_fake::FakeDecoder;
use video_item::VideoInfo;
use view_shell::View;
use view_test::Mounted;

const SIZE: (u32, u32) = (640, 360);

/// The source frame the item shows at `seconds`, if it does.
fn frame_at(seconds: f64) -> Option<u64> {
    let content = 0.2 + (seconds - 1.0);
    (seconds >= 1.0 && seconds < 5.0).then(|| FrameRate::PAL.frame_at(content) as u64)
}

/// Pictures as the bench's host makes them: decoded into a pool, the last
/// one kept until the next.
fn pictures() -> view_shell::Pictures {
    let info = VideoInfo {
        rate: FrameRate::PAL,
        width: 64,
        height: 36,
        pixel_aspect: 1.0,
        frames: 250,
        has_audio: false,
    };
    let decoder = FakeDecoder::new().with("card.mov", info);
    let reader: Rc<RefCell<Box<dyn FrameReader>>> = Rc::new(RefCell::new(decoder.open(&"card.mov".into()).unwrap()));
    let pool = Arc::new(FramePool::new(2, 64, 36));
    let last: Rc<RefCell<Option<(u64, FrameHandle)>>> = Rc::default();
    Rc::new(move |seconds| {
        let index = frame_at(seconds)?;
        let mut last = last.borrow_mut();
        if let Some((shown, handle)) = *last {
            if shown == index {
                return video_view::picture_of(&pool, handle);
            }
            pool.release(handle);
        }
        let writing = pool.take()?;
        reader.borrow_mut().frame(index, &writing).ok()?;
        let handle = writing.finish(index);
        *last = Some((index, handle));
        video_view::picture_of(&pool, handle)
    })
}

#[test]
fn the_panel_draws_the_frame_showing_at_the_playhead() {
    let mut view = Mounted::with_pictures(View::Video, view_fixtures::empty(), SIZE, pictures());
    view.tick(16.0);
    assert!(view.find("data-video-frame", "").is_some(), "black before the item");
    view.run(Edit::Transport(TransportAction::Seek { seconds: 2.48 })).unwrap();
    view.tick(16.0);
    // 1.68 s into the media: frame 42.
    let (x, y, width, height) = view.find("data-video-frame", "42").expect("frame 42 at 2.48 s");
    let (w, _, pixels) = view.pixels();
    let middle = 4 * ((y + height / 2.0) as usize * w as usize + (x + width / 2.0) as usize);
    let drawn = u32::from_be_bytes([pixels[middle], pixels[middle + 1], pixels[middle + 2], 255]);
    assert_eq!(card::number_of(drawn), 42, "the panel's middle is frame 42's colour: {drawn:08x}");
    // A second of playing: 25 frames on.
    view.run(Edit::Transport(TransportAction::Play)).unwrap();
    for _ in 0..60 {
        view.tick(1_000.0 / 60.0);
    }
    let frame: u64 = (42..80)
        .find(|frame| view.find("data-video-frame", &frame.to_string()).is_some())
        .expect("a frame");
    assert!((66..=68).contains(&frame), "about 25 frames on: {frame}");
    headless_window::assert_pixels("video-panel", view.pixels(), 0.01);
}
