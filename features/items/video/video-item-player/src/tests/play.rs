//! The player, by hand, with the fake decoder (each frame a solid colour
//! that says its index): `process` run block by block with the timeline on
//! its input, the frames it sends read back from the pool. The right frame
//! at the right time, before and after a seek, across a split, at a play
//! rate and on a beats item through a tempo change; a late frame repeats
//! the last and is counted; decoding happens on the reader thread; no
//! allocation on the graph thread. Offline, a block waits for its frames.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use crate::{Follower, VideoItemPlayer, VideoItemPlayerProcessor, VideoItems};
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
        Player::of(decoder, |kind| kind)
    }

    /// A player as an offline render has it.
    fn offline(decoder: FakeDecoder) -> Player {
        Player::of(decoder, VideoItems::offline)
    }

    fn of(decoder: FakeDecoder, make: impl FnOnce(VideoItems) -> VideoItems) -> Player {
        let pool = Arc::new(FramePool::new(64, 4, 4));
        let kind = make(VideoItems::start(Arc::new(decoder), pool.clone()).expect("a reader"));
        let (controller, processor) = VideoItemPlayer::pair();
        let follower = kind.follower(controller);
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
            quarters_past: 0.0,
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
        out.as_slice()
            .iter()
            .map(|event| (event.offset, self.pool.index(event.frame).expect("a live frame")))
            .collect()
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
        .apply(&ItemAction::SplitItem {
            id: ItemId(1),
            at: 2.5,
            new_id: ItemId(2),
        })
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
        assert_eq!(
            one.settled(at(seconds), expected),
            two.settled(at(seconds), expected),
            "at {seconds} s"
        );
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
    item.beats = Some(BeatPlace {
        position: 2.0,
        length: 4.0,
    });
    let mut player = Player::new(FakeDecoder::new().with("clip.mov", info()));
    player.follow(std::slice::from_ref(&item), &TempoMap::constant(120.0, TimeSignature::COMMON));
    assert_eq!(player.settled(at(2.0), 25)[0], (0, 25), "120 bpm: 1 s in");
    player.follow(&[item], &TempoMap::constant(60.0, TimeSignature::COMMON));
    assert_eq!(player.block(at(1.5)), [(0, BLACK)], "not started yet at 60 bpm");
    assert_eq!(
        player.settled(at(3.0), 12)[0],
        (0, 12),
        "60 bpm: 1 s in at half speed, 0.5 s of content"
    );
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
    assert!(
        started.elapsed() < Duration::from_millis(20),
        "the graph thread waited: {:?}",
        started.elapsed()
    );
    assert_eq!(shown[0], (0, 26), "the last frame, repeated");
    assert!(player.follower.late() > late, "and counted");
    player.settled(at(8.0), 200);
    // Every frame was decoded on the reader thread.
    assert!(
        decoder.reads().iter().all(|(thread, _)| thread == "video reader"),
        "{:?}",
        decoder.reads()
    );
}

/// The frame each event of a block at `at` should show, by the timing rule.
fn due(item: &Item, shown: &[(u32, u64)], start: i64) -> Vec<u64> {
    let seconds = |offset: u32| (start + i64::from(offset)) as f64 / f64::from(HZ);
    shown
        .iter()
        .map(|(offset, _)| video_item::timing::source_frame(item, FrameRate::PAL, 250, seconds(*offset)).unwrap())
        .collect()
}

#[test]
fn offline_a_block_waits_for_every_frame_it_shows() {
    // A decoder far slower than the blocks, and no settling: every block's
    // frames are the ones due, the first and those after a seek too.
    let decoder = FakeDecoder::new().with("clip.mov", info()).slow(Duration::from_millis(5));
    let mut player = Player::offline(decoder);
    let item = video(1, 0.0, 10.0, 0.0);
    player.follow(std::slice::from_ref(&item), &TempoMap::default());
    for from in [at(1.0), at(8.0), at(0.5)] {
        for block in 0..20 {
            let start = from + block * i64::from(BLOCK);
            let shown = player.block(start);
            assert!(!shown.is_empty(), "a picture at {start}");
            assert_eq!(
                shown.iter().map(|(_, index)| *index).collect::<Vec<_>>(),
                due(&item, &shown, start),
                "at {start}"
            );
        }
    }
    assert_eq!(player.follower.late(), 0);
}

#[test]
fn offline_a_frame_that_cant_be_decoded_repeats_the_last_and_the_render_goes_on() {
    let decoder = FakeDecoder::new().with("clip.mov", info()).broken_at(26);
    let mut player = Player::offline(decoder);
    player.follow(&[video(1, 0.0, 10.0, 0.0)], &TempoMap::default());
    let started = Instant::now();
    let mut frames = |at| player.block(at).into_iter().map(|(_, index)| index).collect::<Vec<_>>();
    assert_eq!(frames(at(1.0)), [25, 25], "26 is damaged: 25 again");
    assert_eq!(frames(at(1.08)), [27, 28], "and on");
    assert_eq!(player.follower.late(), 1);
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "it isn't waited for: {:?}",
        started.elapsed()
    );
}

#[test]
fn every_clip_of_a_track_of_many_shows() {
    // Twelve clips in a row, twice what the pool would hold of them all:
    // each shows in its turn, back to the first after a seek.
    let clips: Vec<Item> = (0..12).map(|n| video(n + 1, n as f64, 1.0, n as f64 * 0.4)).collect();
    let mut playing = Player::new(FakeDecoder::new().with("clip.mov", info()));
    playing.follow(&clips, &TempoMap::default());
    let mut offline = Player::offline(FakeDecoder::new().with("clip.mov", info()));
    offline.follow(&clips, &TempoMap::default());
    for n in (0..12_u64).chain([0]) {
        // Half a second into clip `n`: 12 frames past its first (n × 10).
        let half = at(n as f64 + 0.5);
        playing.settled(half, n * 10 + 12);
        assert_eq!(offline.block(half)[0], (0, n * 10 + 12), "clip {n}");
    }
}

#[test]
fn sent_back_clip_by_clip_each_shows() {
    // From the last of twelve clips to the first, each let fill its cache
    // before the playhead goes back: the ones left behind are ahead again,
    // full, and more than the pool holds.
    let decoder = FakeDecoder::new().with("clip.mov", info());
    let mut player = Player::offline(decoder.clone());
    let clips: Vec<Item> = (0..12).map(|n| video(n + 1, n as f64, 1.0, n as f64 * 0.4)).collect();
    player.follow(&clips, &TempoMap::default());
    for n in (0..12_u64).rev() {
        let half = at(n as f64 + 0.5);
        assert_eq!(player.block(half)[0], (0, n * 10 + 12), "clip {n}");
        // Full: nothing more read for a while.
        let mut read = 0;
        while decoder.reads().len() > read {
            read = decoder.reads().len();
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    assert_eq!(player.follower.late(), 0);
}

#[test]
fn the_nearest_clips_ahead_are_decoded_first() {
    // Twelve clips, the farthest first in the project: more than the pool
    // has room for ahead of the playhead.
    let decoder = FakeDecoder::new().with("clip.mov", info());
    let mut player = Player::new(decoder.clone());
    let clips: Vec<Item> = (0..12).rev().map(|n| video(n + 1, 1.0 + n as f64, 1.0, n as f64 * 0.8)).collect();
    player.follow(&clips, &TempoMap::default());
    // Before all of them: the first two (frames 0 on, and 20 on) are ready.
    let read = |frame| decoder.reads().iter().any(|(_, read)| *read == frame);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !(read(0) && read(20)) {
        player.block(0);
        assert!(
            Instant::now() < deadline,
            "the nearest clips weren't read ahead: {:?}",
            decoder.reads()
        );
        std::thread::sleep(Duration::from_millis(1));
    }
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
                quarters_past: 0.0,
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
