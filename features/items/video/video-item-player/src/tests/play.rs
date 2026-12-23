//! The player, by hand, with the fake decoder (each frame a solid colour
//! that says its index): `process` run block by block with the timeline on
//! its input, the frames it sends read back from the pool. The right frame
//! at the right time, before and after a seek, across a split, at a play
//! rate and on a beats item through a tempo change; a late frame repeats
//! the last and is counted; decoding happens on the reader thread; no
//! allocation on the graph thread.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use item::{Item, ItemAction, ItemId, ItemPlayer, Items, Song};
use processor::{Format, Rig};
use tempo_map::{TempoMap, TimeSignature};
use time::{Block, SampleRate, Samples};
use timebase::{BeatPlace, Timebase, Timebases};
use track::TrackId;
use transport::{Timeline, TimelineEvent};
use video::{FramePool, FrameRate, Video};
use video_decoder_fake::FakeDecoder;
use video_item::{VideoInfo, VideoItem};
use crate::{Follower, VideoItemPlayer, VideoItemPlayerProcessor, VideoItems};

architect::rt::count_allocations!();

const HZ: u32 = 48_000;
const RATE: SampleRate = SampleRate::constant(HZ);
const BLOCK: u32 = 2_048;
const BLACK: u64 = u64::MAX;

fn info() -> VideoInfo {
    VideoInfo {
        rate: FrameRate::PAL,
        width: 64,
        height: 36,
        pixel_aspect: 1.0,
        frames: 250,
        has_audio: true,
    }
}

/// A video item on track 1 from `position` for `length`, `offset` into the clip.
fn video(id: u64, position: f64, length: f64, offset: f64) -> Item {
    let mut item = VideoItem::new("clip.mov").item(ItemId(id), TrackId(1), position, length);
    item.offset = offset;
    item
}

struct Player {
    processor: VideoItemPlayerProcessor,
    follower: Follower,
    pool: Arc<FramePool>,
    rig: Rig,
    block: Block,
}

impl Player {
    fn new(decoder: FakeDecoder) -> Player {
        let pool = Arc::new(FramePool::new(64, 4, 4));
        let kind = VideoItems::start(Arc::new(decoder), pool.clone()).expect("a reader");
        let (controller, processor) = VideoItemPlayer::pair();
        let follower = Follower::new(controller, kind.decoder.clone(), kind.reader.clone(), kind.black);
        let format = Format {
            max_frames: BLOCK,
            channels: 0,
            events: 16,
        };
        let rig = Rig::new(&processor, &format);
        Player {
            processor,
            follower,
            pool,
            rig,
            block: Block::new(0, BLOCK, RATE),
        }
    }

    fn follow(&self, items: &[Item], tempo: &TempoMap) {
        let refs: Vec<&Item> = items.iter().collect();
        self.follower.follow(&refs, &Song::new(tempo, &Timebases::default()));
    }

    /// One block from timeline frame `at`: each frame sent, (offset, index).
    fn block(&mut self, at: i64) -> Vec<(u32, u64)> {
        self.rig.clear_inputs(BLOCK);
        let event = TimelineEvent {
            offset: 0,
            position: Samples(at),
            playing: true,
            bpm: 120.0,
            metronome: false,
            rate: 1.0,
            fraction: 0.0,
            looping: Default::default(),
            meter: Default::default(),
        };
        assert!(self.rig.input::<Timeline>(0).expect("a timeline").push(event));
        self.rig.run(&mut self.processor, &self.block);
        self.block = self.block.next();
        let out = self.rig.output::<Video>(0).expect("video out");
        out.as_slice().iter().map(|event| (event.offset, self.pool.index(event.frame).expect("a live frame"))).collect()
    }

    /// The block at `at` once the reader has decoded everything it shows: it
    /// starts on `first`, and no frame in it was late (repeated for one not
    /// decoded yet).
    fn settled(&mut self, at: i64, first: u64) -> Vec<(u32, u64)> {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let late = self.follower.late();
            let shown = self.block(at);
            if shown.first().map(|(_, index)| *index) == Some(first) && self.follower.late() == late {
                return shown;
            }
            assert!(Instant::now() < deadline, "frame {first} never came at {at}: {shown:?}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

fn at(seconds: f64) -> i64 {
    (seconds * f64::from(HZ)).round() as i64
}

#[test]
fn the_right_frame_shows_at_the_right_time_and_after_a_seek() {
    let mut player = Player::new(FakeDecoder::new().with("clip.mov", info()));
    // From 1 s, 4 s long, 0.4 s into the clip (frame 10 at 25 fps).
    player.follow(&[video(1, 1.0, 4.0, 0.4)], &TempoMap::default());
    // Before it: black.
    assert_eq!(player.block(at(0.5)), [(0, BLACK)]);
    // At 2 s: 1.4 s in, frame 35; frame 36 starts at 2.04 s, 1,920 frames on.
    assert_eq!(player.settled(at(2.0), 35), [(0, 35), (1_920, 36)]);
    // A seek to 4 s: 3.4 s in, frame 85, once the reader has been.
    assert_eq!(player.settled(at(4.0), 85)[0], (0, 85));
    // Past its end: black from the frame it ends on.
    let end = player.settled(at(5.0) - 1_000, 109);
    assert_eq!(end, [(0, 109), (1_000, BLACK)]);
}

#[test]
fn a_split_item_shows_what_it_showed_whole_and_a_play_rate_runs_faster() {
    let whole = [video(1, 1.0, 4.0, 0.4)];
    let split = Items::from_items(whole.clone())
        .apply(&ItemAction::SplitItem { id: ItemId(1), at: 2.5, new_id: ItemId(2) })
        .expect("a split")
        .all()
        .to_vec();
    assert_eq!(split.len(), 2);
    let mut one = Player::new(FakeDecoder::new().with("clip.mov", info()));
    let mut two = Player::new(FakeDecoder::new().with("clip.mov", info()));
    one.follow(&whole, &TempoMap::default());
    two.follow(&split, &TempoMap::default());
    for seconds in [1.0, 2.0, 2.45, 2.5, 2.52, 3.9] {
        let expected = video_item::timing::source_frame(&whole[0], FrameRate::PAL, 250, seconds).unwrap();
        assert_eq!(one.settled(at(seconds), expected), two.settled(at(seconds), expected), "at {seconds} s");
    }
    // Twice as fast: at 2 s, 2 s into its content past 0.4: frame 60.
    let mut fast = Player::new(FakeDecoder::new().with("clip.mov", info()));
    let mut item = video(1, 1.0, 2.0, 0.4);
    item.rate = 2.0;
    fast.follow(&[item], &TempoMap::default());
    assert_eq!(fast.settled(at(2.0), 60)[0], (0, 60));
}

#[test]
fn a_beats_item_follows_a_tempo_change() {
    // On beats 2 to 6 (1 s to 3 s at 120 bpm). At 60 bpm it's 2 s to 6 s
    // and plays at half speed to fill them.
    let mut item = video(1, 1.0, 2.0, 0.0);
    item.timebase = Some(Timebase::Beats);
    item.beats = Some(BeatPlace { position: 2.0, length: 4.0 });
    let mut player = Player::new(FakeDecoder::new().with("clip.mov", info()));
    player.follow(std::slice::from_ref(&item), &TempoMap::constant(120.0, TimeSignature::COMMON));
    assert_eq!(player.settled(at(2.0), 25)[0], (0, 25), "120 bpm: 1 s in");
    player.follow(&[item], &TempoMap::constant(60.0, TimeSignature::COMMON));
    assert_eq!(player.block(at(1.5)), [(0, BLACK)], "not started yet at 60 bpm");
    assert_eq!(player.settled(at(3.0), 12)[0], (0, 12), "60 bpm: 1 s in at half speed, 0.5 s of content");
}

#[test]
fn a_late_frame_repeats_the_last_is_counted_and_never_waits() {
    let decoder = FakeDecoder::new().with("clip.mov", info()).slow(Duration::from_millis(100));
    let mut player = Player::new(decoder.clone());
    player.follow(&[video(1, 0.0, 10.0, 0.0)], &TempoMap::default());
    assert_eq!(player.settled(at(1.0), 25), [(0, 25), (1_920, 26)]);
    // A seek far off: nothing decoded there yet. The block comes back at
    // once, repeating frame 26, the last one shown.
    let late = player.follower.late();
    let started = Instant::now();
    let shown = player.block(at(8.0));
    assert!(started.elapsed() < Duration::from_millis(20), "the graph thread waited: {:?}", started.elapsed());
    assert_eq!(shown[0], (0, 26), "the last frame, repeated");
    assert!(player.follower.late() > late, "and counted");
    player.settled(at(8.0), 200);
    // Every frame was decoded on the reader thread.
    assert!(decoder.reads().iter().all(|(thread, _)| thread == "video reader"), "{:?}", decoder.reads());
}

#[test]
fn the_graph_thread_allocates_nothing_while_the_reader_decodes() {
    let mut player = Player::new(FakeDecoder::new().with("clip.mov", info()));
    player.follow(&[video(1, 0.0, 10.0, 0.0), video(2, 4.0, 2.0, 1.0)], &TempoMap::default());
    player.block(0);
    let mut format_out = Vec::with_capacity(16);
    architect::rt::assert_no_alloc(|| {
        for round in 0..3_000_i64 {
            // Playing on, with a seek every 300 blocks.
            let at = (round % 300) * i64::from(BLOCK) + if round % 600 >= 300 { at(5.0) } else { 0 };
            player.rig.clear_inputs(BLOCK);
            let event = TimelineEvent {
                offset: 0,
                position: Samples(at),
                playing: true,
                bpm: 120.0,
                metronome: false,
                rate: 1.0,
                fraction: 0.0,
                looping: Default::default(),
                meter: Default::default(),
            };
            player.rig.input::<Timeline>(0).unwrap().push(event);
            player.rig.run(&mut player.processor, &player.block);
            player.block = player.block.next();
            format_out.clear();
            format_out.extend(player.rig.output::<Video>(0).unwrap().as_slice().iter().map(|event| event.offset));
        }
    });
}
