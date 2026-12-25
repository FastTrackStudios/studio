//! A picture and its linked sound stay together: a video item and the
//! audio item carrying its sound (the same file: its samples here are their
//! own time in seconds), moved and slipped through
//! `video_item::keep_linked` as the engine does, then played by their two
//! players on the same timeline frame. The frame showing is the one the
//! sound is in.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use audio::Audio;
use audio_item::AudioItem;
use item::{Item, ItemAction, ItemId, ItemPlayer, Items, Song};
use media::Decoded;
use processor::{Format, Rig};
use tempo_map::TempoMap;
use time::{Block, SampleRate, Samples};
use timebase::Timebases;
use track::TrackId;
use transport::{Timeline, TimelineEvent};
use video::{FramePool, FrameRate, Video};
use video_decoder_fake::FakeDecoder;
use video_item::{VideoInfo, VideoItem, keep_linked};
use video_item_player::{Follower, VideoItemPlayer, VideoItems};

const HZ: u32 = 48_000;
const RATE: SampleRate = SampleRate::constant(HZ);
const BLOCK: u32 = 256;

fn timeline(at: i64) -> TimelineEvent {
    TimelineEvent {
        offset: 0,
        position: Samples(at),
        playing: true,
        bpm: 120.0,
        quarters_past: 0.0,
        metronome: false,
        rate: 1.0,
        fraction: 0.0,
        looping: Default::default(),
        meter: Default::default(),
    }
}

#[test]
fn the_frame_showing_is_the_one_the_sound_is_in() {
    let info = VideoInfo {
        rate: FrameRate::PAL,
        width: 64,
        height: 36,
        pixel_aspect: 1.0,
        frames: 500,
        has_audio: true,
    };
    // The file's sound: each sample its own time, seconds.
    let sound = Arc::new(Decoded::new(HZ, HZ, vec![(0..20 * HZ).map(|n| n as f32 / HZ as f32).collect()]));
    let mut picture = VideoItem::new("take.mov");
    picture.audio = Some(ItemId(2));
    let mut items = Items::from_items([
        picture.item(ItemId(1), TrackId(1), 1.0, 8.0),
        AudioItem::new("take.mov").item(ItemId(2), TrackId(2), 1.0, 8.0),
    ]);
    for action in [
        ItemAction::MoveItem {
            id: ItemId(1),
            track: TrackId(1),
            position: 2.0,
        },
        ItemAction::SlipItem { id: ItemId(2), by: 0.7 },
    ] {
        for each in keep_linked(&items, &action) {
            items = items.apply(&each).unwrap();
        }
    }
    let (video_item, audio_item): (Item, Item) = (items.get(ItemId(1)).unwrap().clone(), items.get(ItemId(2)).unwrap().clone());
    assert_eq!(
        (video_item.position, video_item.offset, video_item.rate),
        (audio_item.position, audio_item.offset, audio_item.rate)
    );
    // A rate change moves both too (played here only at rate 1: the audio
    // player leaves another rate silent until stretching is built).
    let sped: Items = keep_linked(&items, &ItemAction::SetRate { id: ItemId(1), rate: 1.5 })
        .iter()
        .fold(items.clone(), |items, each| items.apply(each).unwrap());
    assert_eq!(sped.get(ItemId(2)).map(|item| item.rate), Some(1.5));

    let pool = Arc::new(FramePool::new(64, 2, 2));
    let kind = VideoItems::start(Arc::new(FakeDecoder::new().with("take.mov", info)), pool.clone()).unwrap();
    let (controller, mut pictures) = VideoItemPlayer::pair();
    let follower = Follower::new(controller, kind.decoder.clone(), kind.reader.clone(), kind.black);
    follower.follow(&[&video_item], &Song::new(&TempoMap::default(), &Timebases::default()));
    let (sounds, mut heard) = audio_item_player::AudioItemPlayer::pair();
    sounds.play(audio_item_player::clip(&audio_item, RATE, |_| Some(sound.clone())));
    let format = Format {
        max_frames: BLOCK,
        channels: 2,
        events: 8,
    };
    let (mut picture_rig, mut sound_rig) = (Rig::new(&pictures, &format), Rig::new(&heard, &format));
    let block = Block::new(0, BLOCK, RATE);

    for seconds in [2.0, 2.3, 3.75, 5.5, 7.01] {
        let at = (seconds * f64::from(HZ)) as i64;
        sound_rig.clear_inputs(BLOCK);
        sound_rig.input::<Timeline>(0).unwrap().push(timeline(at));
        sound_rig.run(&mut heard, &block);
        let content = f64::from(sound_rig.output::<Audio>(0).unwrap().channel(0)[0]);
        // The sample holds its time as an f32: within a few microseconds.
        let wanted = FrameRate::PAL.frame_at(content + 1e-5) as u64;
        let deadline = Instant::now() + Duration::from_secs(5);
        let shown = loop {
            picture_rig.clear_inputs(BLOCK);
            picture_rig.input::<Timeline>(0).unwrap().push(timeline(at));
            picture_rig.run(&mut pictures, &block);
            // Nothing until its first frame is decoded (nothing to repeat yet).
            let first = picture_rig.output::<Video>(0).unwrap().as_slice().first().map(|event| event.frame);
            let index = first.and_then(|first| pool.index(first));
            if index == Some(wanted) || Instant::now() > deadline {
                break index;
            }
            std::thread::sleep(Duration::from_millis(1));
        };
        assert_eq!(shown, Some(wanted), "at {seconds} s the sound is {content:.4} s into the file");
    }
}
