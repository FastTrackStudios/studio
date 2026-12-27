//! A video item played by the engine, offline: the test card clip
//! (`tests/fixtures/card.mp4`, a copy of system-video-decoder's; its README
//! says how it was made) on a track, decoded by the system's decoder, its
//! frames through the track's video outlet. The picture in effect at the
//! clock frame being heard is the frame the item's timing says, and the
//! offset between the two is 0 offline (`video_outlet`'s rule). Where
//! there's no decoder (not macOS), the picture stays black. The render
//! waiting for its picture is checked everywhere, with a slow fake decoder.

use super::studio_parts;
use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
};
use std::time::Duration;

use crate::{Config, Engine, Output};
use item::{ItemAction, ItemId};
use project::Project;
use track::{Track, TrackAction, TrackId};
use transport::{Transport, TransportAction};
use video_decoder::card;

const HZ: u64 = 48_000;
const BLOCK: u32 = 480;

fn config() -> Config {
    Config {
        output: Output::Offline,
        block_frames: BLOCK,
        ..Config::default()
    }
}

/// Studio's engine with the card clip on a track.
fn engine(folder: &std::path::Path) -> Engine {
    with_card(studio_parts::start(config()).unwrap(), folder)
}

fn with_card(engine: Engine, folder: &std::path::Path) -> Engine {
    std::fs::copy(
        concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/card.mp4"),
        folder.join("card.mp4"),
    )
    .unwrap();
    engine.new_session(folder).unwrap();
    engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
    // From 0.2 s, the whole clip (25 frames at 25 fps), 0.12 s into it.
    let mut item = video_item::VideoItem::new("card.mp4").item(ItemId(1), TrackId(1), 0.2, 0.88);
    item.offset = 0.12;
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Picture"),
            }
            .into(),
            ItemAction::AddItem { item }.into(),
        ])
        .unwrap();
    engine
}

/// The frame showing at the clock frame being heard, by its colour.
fn showing(engine: &Engine) -> Option<u64> {
    let frame = engine.picture_at(engine.heard_frame())?;
    let pool = engine.video_pool();
    let (width, height) = pool.size();
    pool.read(frame, |read| card::number_of(read.pixel(width / 2, height / 2)))
}

/// Play from 0.25 s and render 30 blocks: at each, the picture showing is
/// the frame of the item due at what is heard, the first block's too.
fn assert_each_block_shows_its_frame(engine: &Engine) {
    engine.transport.execute(TransportAction::Seek { seconds: 0.25 }).unwrap();
    engine.transport.execute(TransportAction::Play).unwrap();
    let mut samples = Vec::with_capacity(4 * BLOCK as usize);
    for _ in 0..30 {
        samples.clear();
        engine.render_into(u64::from(BLOCK), &mut samples).unwrap();
        // What is heard now, on the timeline: the playhead at the clock
        // frame being heard (offline, the clock and the frames rendered).
        let state = engine.transport.state();
        let seconds = state.rate.seconds(state.position_at(engine.heard_frame())).0;
        // The last frame rendered started a sample before what's heard.
        let at = seconds - 1.0 / HZ as f64;
        let content = 0.12 + (at - 0.2);
        let wanted = video::FrameRate::PAL.frame_at(content) as u64;
        assert_eq!(showing(engine), Some(wanted), "at {at:.4} s, {content:.4} s into the clip");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn the_picture_heard_is_the_frame_the_item_shows_then() {
    let folder = tempfile::tempdir().unwrap();
    assert_each_block_shows_its_frame(&engine(folder.path()));
}

/// Studio's video with the fake decoder in the system's place, counting the
/// engines that started one.
struct FakeVideo {
    decoder: video_decoder_fake::FakeDecoder,
    started: AtomicU32,
}

impl FakeVideo {
    /// `card.mp4` as it is, each frame taking `pause` to decode.
    fn slow(pause: Duration) -> Arc<FakeVideo> {
        let info = video_item::VideoInfo {
            rate: video::FrameRate::PAL,
            width: 64,
            height: 36,
            pixel_aspect: 1.0,
            frames: 25,
            has_audio: true,
        };
        Arc::new(FakeVideo {
            decoder: video_decoder_fake::FakeDecoder::new().with("card.mp4", info).slow(pause),
            started: AtomicU32::new(0),
        })
    }
}

impl video_making::VideoMaking for FakeVideo {
    fn start(&self, offline: bool) -> std::io::Result<Arc<dyn video_making::Video>> {
        self.started.fetch_add(1, Ordering::Relaxed);
        studio_parts::video::decoding_with(Arc::new(self.decoder.clone()), offline)
    }
}

#[test]
fn a_render_waits_for_the_picture_it_shows() {
    let folder = tempfile::tempdir().unwrap();
    let engine = crate::start(config()).unwrap();
    // Every frame takes twice as long to decode as a block plays: never
    // ready by itself.
    engine.register_video(FakeVideo::slow(Duration::from_millis(20))).unwrap();
    let engine = with_card(engine, folder.path());
    assert_each_block_shows_its_frame(&engine);
}

/// A render of the song's sound plays a copy of it, whose pictures nobody
/// sees: it starts no video, so it waits for none.
#[test]
fn a_render_of_the_sound_decodes_no_picture() {
    let folder = tempfile::tempdir().unwrap();
    let engine = crate::start(config()).unwrap();
    let video = FakeVideo::slow(Duration::ZERO);
    engine.register_video(video.clone()).unwrap();
    let engine = with_card(engine, folder.path());
    let (_, frames) = engine.render_song_wav().expect("the song renders");
    assert!(frames > 0);
    assert_eq!(video.started.load(Ordering::Relaxed), 1, "the engine's own, and none for the copy");
}

#[cfg(not(target_os = "macos"))]
#[test]
fn without_a_decoder_the_picture_stays_black() {
    let folder = tempfile::tempdir().unwrap();
    let engine = engine(folder.path());
    engine.transport.execute(TransportAction::Play).unwrap();
    let mut samples = Vec::new();
    engine.render_into(24_000, &mut samples).unwrap();
    assert_eq!(engine.picture_at(engine.heard_frame()), None);
}

/// The picture edit of what the engine holds, for an editor: the card clip
/// (probed here where there's a decoder) with its sound linked, written on
/// channel B; where there's no decoder, it's left out and said.
#[test]
fn the_edit_list_is_the_items_the_engine_holds() {
    use item::ItemAction;
    let folder = tempfile::tempdir().unwrap();
    let engine = engine(folder.path());
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(2), "Sound"),
            }
            .into(),
            ItemAction::AddItem {
                item: audio_item::AudioItem::new("card.mp4").item(ItemId(2), TrackId(2), 0.2, 0.88),
            }
            .into(),
        ])
        .unwrap();
    engine
        .execute(crate::EngineAction::VideoItem(video_item::VideoItemAction::LinkAudio {
            id: ItemId(1),
            audio: ItemId(2),
        }))
        .unwrap();
    let list = engine.edit_list("Card", video::FrameRate::PAL);
    if cfg!(target_os = "macos") {
        let edl = video_edit_list::cmx3600(&list, 25 * 3_600);
        let events: Vec<&str> = edl.lines().filter(|line| line.starts_with("00")).collect();
        // From 0.2 s (frame 5) for 0.88 s (22 frames), 0.12 s (3 frames) in:
        // source 3 to 25 (one second, 1:00 at 25 fps).
        assert_eq!(
            events,
            ["001  AX       B     C        00:00:00:03 00:00:01:00 01:00:00:05 01:00:01:02"],
            "{edl}"
        );
        assert!(list.left_out.is_empty());
    } else {
        assert!(list.clips.is_empty());
        assert_eq!(list.left_out, [ItemId(1)]);
    }
}

/// A video's sound plays from the file itself: the media store reads the
/// card clip's AAC track (symphonia, every platform), a second of it.
#[test]
fn a_videos_sound_is_read_from_its_own_file() {
    use media::MediaStore as _;
    let folder = tempfile::tempdir().unwrap();
    let engine = engine(folder.path());
    let info = engine.media.load("card.mp4".into()).expect("its sound loads");
    assert_eq!(info.channels, 1);
    assert!(info.frames.abs_diff(48_000) < 2_100, "about a second: {} frames", info.frames);
}

#[test]
fn pictures_match_across_blocks() {
    super::across_blocks("video", |block| {
        let folder = tempfile::tempdir().unwrap();
        let engine = crate::start(Config {
            block_frames: block,
            ..config()
        })
        .unwrap();
        engine.register_video(FakeVideo::slow(Duration::ZERO)).unwrap();
        let engine = with_card(engine, folder.path());
        engine.transport.execute(TransportAction::Seek { seconds: 0.25 }).unwrap();
        engine.transport.execute(TransportAction::Play).unwrap();
        (0..12)
            .map(|_| {
                engine.render_into(1920, &mut Vec::new()).unwrap();
                showing(&engine).expect("a numbered frame")
            })
            .collect()
    });
}
