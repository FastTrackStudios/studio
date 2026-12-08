//! A video item played by the engine, offline: the test card clip
//! (`tests/fixtures/card.mp4`, a copy of system-video-decoder's; its README
//! says how it was made) on a track, decoded by the system's decoder, its
//! frames through the track's video outlet. The picture in effect at the
//! clock frame being heard is the frame the item's timing says, and the
//! offset between the two is 0 offline (`video_outlet`'s rule). Where
//! there's no decoder (not macOS), the picture stays black.

use std::time::Duration;

use item::{ItemAction, ItemId};
use project::Project;
use studio_engine::{Config, Engine, Output};
use track::{Track, TrackAction, TrackId};
use transport::{Transport, TransportAction};
use video_decoder::card;

const HZ: u64 = 48_000;
const BLOCK: u32 = 480;

fn engine(folder: &std::path::Path) -> Engine {
    std::fs::copy(
        concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/card.mp4"),
        folder.join("card.mp4"),
    )
    .unwrap();
    let engine = studio_engine::start(Config {
        output: Output::Offline,
        block_frames: BLOCK,
        ..Config::default()
    })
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

#[cfg(target_os = "macos")]
#[test]
fn the_picture_heard_is_the_frame_the_item_shows_then() {
    let folder = tempfile::tempdir().unwrap();
    let engine = engine(folder.path());
    let mut samples = Vec::with_capacity(4 * BLOCK as usize);
    // Play from 0.25 s, let the reader get ahead, and start there again.
    let start = |engine: &Engine, samples: &mut Vec<f32>| {
        engine.transport.execute(TransportAction::Seek { seconds: 0.25 }).unwrap();
        // Already playing is playing.
        let _ = engine.transport.execute(TransportAction::Play);
        samples.clear();
        engine.render_into(u64::from(BLOCK), samples).unwrap();
    };
    start(&engine, &mut samples);
    std::thread::sleep(Duration::from_millis(500));
    start(&engine, &mut samples);
    let mut checked = 0;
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
        assert_eq!(showing(&engine), Some(wanted), "at {at:.4} s, {content:.4} s into the clip");
        checked += 1;
    }
    assert_eq!(checked, 30);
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
        .execute(studio_engine::EngineAction::VideoItem(video_item::VideoItemAction::LinkAudio {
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
