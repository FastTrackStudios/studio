//! A clip read while it plays: its window filled by a reader of the test's
//! own (a thread, as the store's is, or by hand between blocks), the player
//! run block by block. What it plays against the same media decoded whole,
//! a reader that can't keep up, a seek, a loop, and no allocation while the
//! reader and every core are busy.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use crate::{AudioItemPlayer, AudioItemPlayerController, AudioItemPlayerProcessor, Clip, clip};
use audio::Audio;
use audio_item::AudioItem;
use item::{Item, ItemId};
use media::{Decoded, Frames, MediaInfo, Shape, Source, Window};
use processor::{Format, Rig};
use time::{Block, SampleRate, Samples};
use track::TrackId;
use transport::{Timeline, TimelineEvent};

// The counting allocator is installed once for the crate's tests, in `src/tests.rs`.
const HZ: u32 = 48_000;
const RATE: SampleRate = SampleRate::constant(HZ);
const BLOCK: u32 = 256;
/// Ten seconds of media.
const FRAMES: u64 = 10 * HZ as u64;
/// A small window: a tenth of a second of head, a second of ring.
const SHAPE: Shape = Shape {
    head: 4_800,
    ring: 48_000,
    behind: 9_600,
};

/// The media: every frame different, as if a file. `pause` per read.
#[derive(Clone)]
struct Ramp {
    pause: Duration,
}

fn ramp(n: u64, channel: usize) -> f32 {
    let x = (n % 4_801) as f32 / 4_800.0 - 0.5;
    if channel == 0 { x } else { -x * 0.5 }
}

impl Frames for Ramp {
    fn channels(&self) -> usize {
        2
    }
    fn rate(&self) -> u32 {
        HZ
    }
    fn frames(&self) -> u64 {
        FRAMES
    }
    fn read(&mut self, from: u64, into: &mut [f32]) -> usize {
        thread::sleep(self.pause);
        let count = (into.len() / 2).min(FRAMES.saturating_sub(from) as usize);
        for k in 0..count {
            into[2 * k] = ramp(from + k as u64, 0);
            into[2 * k + 1] = ramp(from + k as u64, 1);
        }
        count
    }
}

fn decoded() -> Arc<Decoded> {
    let channel = |c| (0..FRAMES).map(|n| ramp(n, c)).collect();
    Arc::new(Decoded::new(HZ, HZ, vec![channel(0), channel(1)]))
}

fn info() -> MediaInfo {
    MediaInfo {
        source_rate: HZ,
        rate: HZ,
        channels: 2,
        frames: FRAMES,
    }
}

/// The item: from 0.5 s on the timeline, 8 s of it, from 0.25 s into the media.
fn item() -> Item {
    let mut item = AudioItem::new("long.wav").item(ItemId(1), TrackId(1), 0.5, 8.0);
    item.offset = 0.25;
    item
}

fn window(reader: &mut Ramp) -> Arc<Window> {
    Arc::new(Window::open(info(), reader, 12_000, SHAPE))
}

struct Player {
    _controller: AudioItemPlayerController,
    processor: AudioItemPlayerProcessor,
    rig: Rig,
    block: Block,
}

impl Player {
    fn new(media: Source) -> Player {
        Player::with(&item(), media)
    }

    fn with(item: &Item, media: Source) -> Player {
        let (controller, processor) = AudioItemPlayer::pair();
        let format = Format {
            max_frames: BLOCK,
            channels: 2,
            events: 8,
        };
        let rig = Rig::new(&processor, &format);
        controller.play(clip(item, RATE, |_| Some(media.clone())));
        Player {
            _controller: controller,
            processor,
            rig,
            block: Block::new(0, BLOCK, RATE),
        }
    }

    /// One block from timeline frame `at`, its left and right added to `into`.
    fn block(&mut self, at: i64, into: &mut Vec<(f32, f32)>) {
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
        let out = self.rig.output::<Audio>(0).expect("audio out");
        into.extend(
            out.channel(0)[..BLOCK as usize]
                .iter()
                .zip(&out.channel(1)[..BLOCK as usize])
                .map(|(l, r)| (*l, *r)),
        );
    }

    /// Blocks from `from` to `until`, playing on.
    fn play(&mut self, from: i64, until: i64, mut between: impl FnMut()) -> Vec<(f32, f32)> {
        let mut out = Vec::new();
        let mut at = from;
        while at < until {
            self.block(at, &mut out);
            between();
            at += i64::from(BLOCK);
        }
        out
    }
}

/// A reader thread filling `window`, as the store's does, until `stop`.
fn reader(window: Arc<Window>, mut source: Ramp, stop: Arc<AtomicBool>) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut scratch = Vec::new();
        while !stop.load(Ordering::Relaxed) {
            if window.fill(&mut source, &mut scratch, 4_800) == 0 {
                thread::sleep(Duration::from_millis(1));
            }
        }
    })
}

/// Run blocks in real time (each no sooner than its time).
fn paced(started: Instant, blocks: &mut u32) -> impl FnMut() + '_ {
    move || {
        *blocks += 1;
        let due = started + Duration::from_secs_f64(f64::from(*blocks * BLOCK) / f64::from(HZ));
        if let Some(wait) = due.checked_duration_since(Instant::now()) {
            thread::sleep(wait);
        }
    }
}

#[test]
fn a_reader_that_keeps_up_plays_sample_for_sample_what_decoding_whole_plays() {
    let whole = Player::new(Source::Resident(decoded())).play(0, 3 * i64::from(HZ), || {});
    let mut source = Ramp { pause: Duration::ZERO };
    let window = window(&mut source);
    let stop = Arc::new(AtomicBool::new(false));
    let reading = reader(window.clone(), source, stop.clone());
    let mut blocks = 0;
    let streamed = Player::new(Source::Streamed(window.clone())).play(0, 3 * i64::from(HZ), paced(Instant::now(), &mut blocks));
    stop.store(true, Ordering::Relaxed);
    reading.join().unwrap();
    assert_eq!(window.underruns(), 0);
    assert!(whole.iter().any(|(l, _)| *l != 0.0), "it played something");
    for (k, (a, b)) in whole.iter().zip(&streamed).enumerate() {
        assert_eq!((a.0.to_bits(), a.1.to_bits()), (b.0.to_bits(), b.1.to_bits()), "frame {k}");
    }
}

#[test]
fn a_reader_too_slow_leaves_silence_counted_and_playback_goes_on() {
    // A hundredth of a second for a tenth of a second's frames would keep
    // up; a fifth of a second doesn't.
    let mut source = Ramp {
        pause: Duration::from_millis(200),
    };
    let window = window(&mut source);
    let stop = Arc::new(AtomicBool::new(false));
    let reading = reader(window.clone(), source, stop.clone());
    let mut blocks = 0;
    let started = Instant::now();
    let out = Player::new(Source::Streamed(window.clone())).play(0, 2 * i64::from(HZ), paced(started, &mut blocks));
    let took = started.elapsed();
    stop.store(true, Ordering::Relaxed);
    reading.join().unwrap();
    assert!(
        took < Duration::from_millis(2_600),
        "two seconds played in {took:?}: nothing waited on the reader"
    );
    assert_eq!(out.len(), 2 * HZ as usize);
    assert!(window.underruns() > 0, "the late blocks are counted");
    // The head: from the item's start (0.5 s) for a tenth of a second, as decoded.
    let head = &out[24_000..28_800];
    assert!(
        head.iter().enumerate().all(|(k, (l, _))| *l == ramp(12_000 + k as u64, 0)),
        "the head plays"
    );
    let silent = out[28_800..]
        .chunks(BLOCK as usize)
        .filter(|block| block.iter().all(|(l, r)| *l == 0.0 && *r == 0.0))
        .count();
    assert!(
        silent > 0 && silent as u64 <= window.underruns(),
        "{silent} silent blocks, {} underruns",
        window.underruns()
    );
}

#[test]
fn a_seek_misses_until_the_reader_comes_and_a_loop_back_to_the_start_doesnt() {
    let mut source = Ramp { pause: Duration::ZERO };
    let window = window(&mut source);
    let mut scratch = Vec::new();
    let mut fill = || while window.fill(&mut source.clone(), &mut scratch, 4_800) > 0 {};
    let mut player = Player::new(Source::Streamed(window.clone()));
    let mut out = Vec::new();
    // Up to 1 s, the reader keeping up between blocks.
    let mut at = 0;
    while at < i64::from(HZ) {
        player.block(at, &mut out);
        fill();
        at += i64::from(BLOCK);
    }
    assert_eq!(window.underruns(), 0);
    // A seek to 5 s: the first block there misses (nothing read yet), and
    // is silent; once the reader has been, it plays.
    let to = 5 * i64::from(HZ);
    let mut there = Vec::new();
    player.block(to, &mut there);
    assert_eq!(window.underruns(), 1);
    assert!(there.iter().all(|(l, r)| *l == 0.0 && *r == 0.0));
    fill();
    there.clear();
    player.block(to + i64::from(BLOCK), &mut there);
    let first = (to + i64::from(BLOCK) - 24_000 + 12_000) as u64;
    assert!(
        there
            .iter()
            .enumerate()
            .all(|(k, (l, _))| *l == ramp(first + k as u64, 0) * (k.min(64) as f32 / 64.)),
        "after the seek"
    );
    // A loop back to the item's start: the head is there.
    there.clear();
    player.block(24_000, &mut there);
    assert_eq!(window.underruns(), 1, "the head held it");
    assert!(there.iter().enumerate().all(|(k, (l, _))| *l == ramp(12_000 + k as u64, 0)));
    // And a loop a little way back inside the item, within what the ring
    // keeps behind: no miss either.
    let mut at = 24_000 + 4_800;
    while at < 2 * i64::from(HZ) {
        fill();
        player.block(at, &mut Vec::new());
        at += i64::from(BLOCK);
    }
    player.block(2 * i64::from(HZ) - 4_800, &mut Vec::new());
    assert_eq!(window.underruns(), 1, "a short loop stays in the ring");
}

#[test]
fn streamed_playback_allocates_nothing_while_the_reader_and_every_core_are_busy() {
    let mut source = Ramp { pause: Duration::ZERO };
    let window = window(&mut source);
    let stop = Arc::new(AtomicBool::new(false));
    let reading = reader(window.clone(), source, stop.clone());
    let spinning: Vec<_> = (0..thread::available_parallelism().map_or(2, |n| n.get()).max(2))
        .map(|_| {
            let stop = stop.clone();
            thread::spawn(move || {
                let mut x = 0u64;
                while !stop.load(Ordering::Relaxed) {
                    x = std::hint::black_box(x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1));
                }
            })
        })
        .collect();
    let mut player = Player::new(Source::Streamed(window.clone()));
    let mut out = Vec::with_capacity(4 * BLOCK as usize);
    player.block(0, &mut out);
    // Round and round a second of the item, with seeks: the reader starting
    // again under it.
    architect::rt::assert_no_alloc(|| {
        for round in 0..4_000_i64 {
            out.clear();
            let at = 24_000 + (round * i64::from(BLOCK)) % i64::from(HZ) + if round % 500 == 499 { 3 * i64::from(HZ) } else { 0 };
            player.block(at, &mut out);
        }
    });
    stop.store(true, Ordering::Relaxed);
    reading.join().unwrap();
    spinning.into_iter().for_each(|spinning| spinning.join().unwrap());
}

/// The item at another rate (its pitch kept or not) or shifted.
fn warped(rate: f64, keep: bool, semitones: f64) -> Item {
    let mut item = item();
    (item.rate, item.preserve_pitch, item.pitch) = (rate, keep, semitones);
    item
}

#[test]
fn a_warped_clip_streamed_plays_sample_for_sample_what_decoding_whole_plays() {
    // Twice as fast (tape), 1.5 with its pitch kept, and +5 semitones: the
    // window wanted where the warp reads, ahead of it as it goes.
    for item in [warped(2.0, false, 0.0), warped(1.5, true, 0.0), warped(1.0, true, 5.0)] {
        let whole = Player::with(&item, Source::Resident(decoded())).play(0, 3 * i64::from(HZ), || {});
        let mut source = Ramp { pause: Duration::ZERO };
        let window = window(&mut source);
        let stop = Arc::new(AtomicBool::new(false));
        let reading = reader(window.clone(), source, stop.clone());
        let mut blocks = 0;
        let streamed = Player::with(&item, Source::Streamed(window.clone())).play(0, 3 * i64::from(HZ), paced(Instant::now(), &mut blocks));
        stop.store(true, Ordering::Relaxed);
        reading.join().unwrap();
        assert_eq!(window.underruns(), 0, "rate {}, pitch {}", item.rate, item.pitch);
        assert!(whole.iter().any(|(l, _)| *l != 0.0), "it played something");
        for (k, (a, b)) in whole.iter().zip(&streamed).enumerate() {
            assert_eq!(
                (a.0.to_bits(), a.1.to_bits()),
                (b.0.to_bits(), b.1.to_bits()),
                "rate {}, pitch {}: frame {k}",
                item.rate,
                item.pitch
            );
        }
    }
}

#[test]
fn a_seek_into_a_warped_streamed_clip_misses_once_then_plays_where_the_warp_says() {
    // Rate 2, tape: after a seek to 3 s (2.5 s into the item, 5 s of media
    // from its 0.25 s offset), the first block misses; once the reader has
    // been, item frame k plays media frame 12,000 + 2k exactly.
    let mut source = Ramp { pause: Duration::ZERO };
    let window = window(&mut source);
    let mut scratch = Vec::new();
    let mut fill = || while window.fill(&mut source.clone(), &mut scratch, 4_800) > 0 {};
    let mut player = Player::with(&warped(2.0, false, 0.0), Source::Streamed(window.clone()));
    let mut at = 0;
    while at < i64::from(HZ) {
        player.block(at, &mut Vec::new());
        fill();
        at += i64::from(BLOCK);
    }
    assert_eq!(window.underruns(), 0, "the reader kept up, twice as fast");
    let to = 3 * i64::from(HZ);
    player.block(to, &mut Vec::new());
    assert_eq!(window.underruns(), 1);
    fill();
    let mut there = Vec::new();
    player.block(to + i64::from(BLOCK), &mut there);
    let k0 = (to + i64::from(BLOCK) - 24_000) as u64;
    assert!(
        there
            .iter()
            .enumerate()
            .all(|(j, (l, _))| *l == ramp(12_000 + 2 * (k0 + j as u64), 0) * (j.min(64) as f32 / 64.)),
        "after the seek"
    );
}

/// The media as its file has it, at a rate of its own.
struct AtItsOwn(u32);

impl Frames for AtItsOwn {
    fn channels(&self) -> usize {
        2
    }
    fn rate(&self) -> u32 {
        self.0
    }
    fn frames(&self) -> u64 {
        FRAMES * u64::from(self.0) / u64::from(HZ)
    }
    fn read(&mut self, from: u64, into: &mut [f32]) -> usize {
        Ramp { pause: Duration::ZERO }.read(from, into)
    }
}

/// A store that hands out windows, counting them, and loads whole.
struct Store {
    /// Its files' own rate.
    rate: u32,
    streams: std::sync::atomic::AtomicUsize,
    ways: std::sync::Mutex<Vec<media::Way>>,
}

impl media::MediaStore for Store {
    fn load(&self, _id: media::MediaId) -> Result<MediaInfo, media::MediaError> {
        Ok(info())
    }
    fn audio(&self, _id: media::MediaId) -> Option<Arc<Decoded>> {
        Some(decoded())
    }
    fn set_folder(&self, _folder: String) {}
    fn stream(&self, _id: media::MediaId, from: u64, way: media::Way) -> Option<Arc<Window>> {
        self.streams.fetch_add(1, Ordering::Relaxed);
        self.ways.lock().unwrap().push(way);
        Some(Arc::new(Window::open_way(
            info(),
            &mut Ramp { pause: Duration::ZERO },
            from,
            SHAPE,
            way,
        )))
    }
    fn underruns(&self) -> u64 {
        0
    }
    fn availability(&self, _id: media::MediaId) -> media::Availability {
        media::Availability::Here
    }
    fn read(&self, _id: media::MediaId) -> Result<Box<dyn media::Frames>, media::MediaError> {
        Ok(Box::new(AtItsOwn(self.rate)))
    }

    fn load_later(&self, id: media::MediaId) -> media::Loading {
        media::load_now(self, id)
    }

    fn on_loaded(&self, _wake: std::sync::Arc<dyn Fn() + Send + Sync>) {}

    fn loads_pending(&self) -> usize {
        0
    }

    fn loads_ended(&self) -> u64 {
        0
    }

    fn wait_loaded(&self, _most: std::time::Duration) -> bool {
        true
    }
}

fn counting_store() -> Arc<Store> {
    store_at(HZ)
}

/// A store whose files are at `rate`, streamed at the engine's.
fn store_at(rate: u32) -> Arc<Store> {
    Arc::new(Store {
        rate,
        streams: std::sync::atomic::AtomicUsize::new(0),
        ways: std::sync::Mutex::new(Vec::new()),
    })
}

/// A track's follower with `store`'s windows, and the processor that plays
/// what it schedules, to read it back.
fn follower(store: &Arc<Store>) -> (crate::Follower, AudioItemPlayerProcessor) {
    let (controller, processor) = AudioItemPlayer::pair();
    let follower = crate::Follower {
        retained: Default::default(),
        anticipated: Default::default(),
        cursor: processor.cursor.clone(),
        playing: Default::default(),
        controller,
        media: store.clone(),
        rate: RATE,
        windows: Default::default(),
        shared: Default::default(),
        landings: Default::default(),
        voices: Default::default(),
        missing: Default::default(),
        tuner: Arc::new(vocal_tuning::FakeTuner::new()),
        tuned: Default::default(),
        room: Default::default(),
    };
    (follower, processor)
}

/// `follower` given the track's `items`.
fn follow(follower: &crate::Follower, items: &[&Item]) {
    use item::ItemPlayer as _;
    let tempo = tempo_map::TempoMap::default();
    let timebases = timebase::Timebases::default();
    follower.follow(items, &item::Song::new(&tempo, &timebases));
}

/// What the player schedules from `items`, following them with `store`'s
/// windows; the processor whose schedule it is, to read it back.
fn follow_with(store: &Arc<Store>, items: &[&Item]) -> AudioItemPlayerProcessor {
    let (follower, processor) = follower(store);
    follow(&follower, items);
    processor
}

/// Looped from 3 s to 8 s, further than a window keeps behind: every pass
/// starts sounding at once, whatever the reader is doing.
#[test]
fn every_pass_of_a_long_loop_starts_at_once() {
    use item::ItemPlayer as _;
    let item = item();
    let (follower, _processor) = follower(&counting_store());
    follow(&follower, &[&item]);
    follower.land_loop(3.0);
    let window = follower.shared.lock().unwrap().values().next().unwrap()[0].window();
    let mut scratch = Vec::new();
    for pass in 0..3 {
        // At the loop's end, the ring there.
        window.want(7 * u64::from(HZ));
        while window.fill(&mut Ramp { pause: Duration::ZERO }, &mut scratch, 4_800) > 0 {}
        // 3 s is 2.5 s into the item, 2.75 s into its media.
        let from = 132_000;
        let reading = window
            .read(from, from + u64::from(BLOCK) + 1)
            .unwrap_or_else(|| panic!("pass {pass} is silent"));
        assert_eq!(reading.sample(from + 7, 0), ramp(from + 7, 0));
    }
}

/// The window each clip `processor` plays is read through.
fn windows_of(processor: &mut AudioItemPlayerProcessor) -> Vec<Arc<Window>> {
    let schedule = &processor.schedule.read().contents.clips;
    schedule
        .iter()
        .map(|entry| match &entry.clip.media {
            Source::Streamed(window) => window.clone(),
            Source::Resident(_) => panic!("streamed"),
        })
        .collect()
}

/// `length` seconds of the media from `offset`, at `position` in the song.
fn cut(id: u64, position: f64, length: f64, offset: f64) -> Item {
    let mut cut = AudioItem::new("long.wav").item(ItemId(id), TrackId(1), position, length);
    cut.offset = offset;
    cut
}

#[test]
fn a_reversed_or_looping_item_is_streamed_its_own_way() {
    // The store is asked for a window the item's way: reversed, or looped
    // past the end of its file. A looped item that ends inside its file
    // plays its file's window from the start, as a forward one does.
    let store = counting_store();
    let mut reversed = warped(1.5, true, 0.0);
    reversed.reversed = true;
    let mut looped = item();
    looped.loop_source = true;
    let mut round = item();
    round.loop_source = true;
    round.length = 12.0;
    follow_with(&store, &[&reversed, &looped, &round]);
    let ways = store.ways.lock().unwrap().clone();
    assert_eq!(
        ways,
        [
            media::Way {
                reversed: true,
                looped: false
            },
            media::Way::FORWARD,
            media::Way {
                reversed: false,
                looped: true
            }
        ]
    );
}

/// REAPER loops every item it imports: the Coco mix's drum tracks were
/// 268 looped slices of one take each, and each slice opened its own
/// window and read a second of its file to start (a quarter of a second
/// a track, every time the track was followed). Slices that end inside
/// the take share its one window, and play as they did.
#[test]
fn looped_slices_of_one_take_share_its_window_and_play_unlooped() {
    let store = counting_store();
    let slices: Vec<Item> = (0..268)
        .map(|n| {
            let mut slice = AudioItem::new("long.wav").item(ItemId(n), TrackId(1), 0.03 * n as f64, 0.03);
            slice.offset = 0.03 * n as f64;
            slice.loop_source = true;
            slice
        })
        .collect();
    let mut processor = follow_with(&store, &slices.iter().collect::<Vec<_>>());
    assert_eq!(store.streams.load(Ordering::Relaxed), 1, "one window for the take");
    let schedule = &processor.schedule.read().contents.clips;
    assert_eq!(schedule.len(), 268);
    assert!(
        schedule.iter().all(|entry| !entry.clip.looped),
        "never reaching the take's end, none loops"
    );
    let first = |clip: &crate::Clip| match &clip.media {
        Source::Streamed(window) => Arc::as_ptr(window),
        Source::Resident(_) => panic!("streamed"),
    };
    assert!(
        schedule.iter().all(|entry| first(&entry.clip) == first(&schedule[0].clip)),
        "every slice reads the one window"
    );
}

/// Every clip of one file shared one window, which read on from the clip
/// playing: one cut from minutes further on wasn't read until that one had
/// ended, and was silent at its start (a bounce, which waits, had it).
#[test]
fn a_cut_to_another_place_in_the_file_plays_from_its_first_frame() {
    // The second straight after the first, and crossfaded with it.
    for starts in [2.0, 1.5] {
        let items = [cut(1, 0.0, 2.0, 0.0), cut(2, starts, 2.0, 7.0), cut(3, 4.0, 1.0, 1.0)];
        let store = counting_store();
        let mut processor = follow_with(&store, &items.each_ref());
        let windows = windows_of(&mut processor);
        let streamed: Vec<Clip> = processor
            .schedule
            .read()
            .contents
            .clips
            .iter()
            .map(|entry| entry.clip.clone())
            .collect();
        let held: Vec<Clip> = items
            .iter()
            .filter_map(|item| clip(item, RATE, |_| Some(Source::Resident(decoded()))))
            .collect();
        let mut scratch = Vec::new();
        // The reader, up to date between blocks.
        let mut fill = || {
            for window in &windows {
                while window.fill(&mut Ramp { pause: Duration::ZERO }, &mut scratch, 4_800) > 0 {}
            }
        };
        let play = |clips: Vec<Clip>, between: &mut dyn FnMut()| {
            let mut player = Player::with(&items[0], Source::Resident(decoded()));
            player._controller.play(clips);
            player.play(0, 5 * i64::from(HZ), between)
        };
        let whole = play(held, &mut || {});
        let heard = play(streamed, &mut fill);
        let missed: u64 = windows.iter().map(|window| window.underruns()).sum();
        assert_eq!(missed, 0, "the second at {starts} s");
        assert_eq!(
            whole.iter().zip(&heard).position(|(a, b)| a != b),
            None,
            "the second at {starts} s: the first frame that differs"
        );
        assert_eq!(store.streams.load(Ordering::Relaxed), 2, "the third takes the first's again");
    }
}

#[test]
fn hundreds_of_cuts_about_a_file_are_read_through_a_few_windows() {
    let opened = |length: f64, places: u64, apart: f64| {
        let items: Vec<Item> = (0..300)
            .map(|n| cut(n, length * n as f64, length, apart * (n * 7 % places) as f64))
            .collect();
        let store = counting_store();
        follow_with(&store, &items.iter().collect::<Vec<_>>());
        store.streams.load(Ordering::Relaxed)
    };
    assert_eq!(opened(1.2, 2, 5.0), 2, "back and forth, taking turns with two");
    assert_eq!(
        opened(0.05, 19, 0.5),
        crate::shared::MOST,
        "too quick for that: as many as there may be"
    );
}

#[test]
fn slices_moved_to_the_grid_are_read_through_one_window() {
    let slices: Vec<Item> = (0..90)
        .map(|n| {
            let played = 0.1 * n as f64;
            cut(n, played, 0.1, played + 0.01 * (n * 7 % 9) as f64)
        })
        .collect();
    let store = counting_store();
    follow_with(&store, &slices.iter().collect::<Vec<_>>());
    assert_eq!(store.streams.load(Ordering::Relaxed), 1);
}

#[test]
fn an_edit_elsewhere_leaves_each_clip_the_window_it_plays_through() {
    let store = counting_store();
    let (follower, mut processor) = follower(&store);
    let items = [
        cut(1, 10.0, 2.0, 0.0),
        cut(2, 12.0, 2.0, 7.0),
        cut(3, 14.0, 2.0, 1.0),
        cut(4, 16.0, 2.0, 5.0),
    ];
    follow(&follower, &items.each_ref());
    let before = windows_of(&mut processor);
    assert!(!Arc::ptr_eq(&before[0], &before[1]));
    // Two far cuts put in at the song's start.
    let (first, second) = (cut(5, 0.0, 1.0, 4.0), cut(6, 1.0, 1.0, 8.0));
    follow(&follower, &[&items[0], &items[1], &items[2], &items[3], &first, &second]);
    let after = windows_of(&mut processor);
    assert_eq!(after.len(), 6);
    assert!(before.iter().zip(&after).all(|(before, after)| Arc::ptr_eq(before, after)));
    assert_eq!(store.streams.load(Ordering::Relaxed), 2, "nothing opened again");
    // The first taken out: the window it had is free where the second is.
    follow(&follower, &[&items[1], &items[2], &items[3]]);
    let left = windows_of(&mut processor);
    assert!(before[1..].iter().zip(&left).all(|(before, left)| Arc::ptr_eq(before, left)));
}

/// Placed in the song's order, one edited just before the one playing took
/// its window, and that one went to a window that hadn't read it.
#[test]
fn an_edit_beside_the_clip_that_plays_leaves_it_its_window() {
    // The one playing is the last of each.
    for (what, steps) in [
        (
            "a take split, and its first piece slipped as the second plays",
            vec![
                vec![cut(1, 0.0, 4.0, 0.0)],
                vec![cut(1, 0.0, 2.0, 0.0), cut(2, 2.0, 2.0, 2.0)],
                vec![cut(1, 0.0, 2.0, 7.0), cut(2, 2.0, 2.0, 2.0)],
            ],
        ),
        (
            "a short piece from elsewhere put in just before it",
            vec![vec![cut(1, 2.0, 4.0, 0.0)], vec![cut(2, 1.5, 0.5, 7.0), cut(1, 2.0, 4.0, 0.0)]],
        ),
        (
            "the one before it taken out, and put back",
            vec![
                vec![cut(1, 0.0, 2.0, 0.0), cut(2, 2.0, 2.0, 7.0)],
                vec![cut(2, 2.0, 2.0, 7.0)],
                vec![cut(1, 0.0, 2.0, 0.0), cut(2, 2.0, 2.0, 7.0)],
            ],
        ),
    ] {
        let store = counting_store();
        let (follower, mut processor) = follower(&store);
        let mut windows: Vec<Arc<Window>> = Vec::new();
        for items in &steps {
            follow(&follower, &items.iter().collect::<Vec<_>>());
            let now = windows_of(&mut processor);
            if let (Some(before), Some(after)) = (windows.last(), now.last()) {
                assert!(Arc::ptr_eq(before, after), "{what}");
            }
            windows = now;
        }
        assert_eq!(windows.len(), 2, "{what}");
        assert!(
            !Arc::ptr_eq(&windows[0], &windows[1]),
            "{what}: the other is read through one of its own"
        );
    }
}

#[test]
fn a_guide_further_on_in_the_file_is_read_through_a_window_of_its_own() {
    let mut guided = warped(0.9, true, 0.0);
    guided.length = 2.0;
    guided.data = AudioItem {
        guide: Some(audio_item::Guide {
            source: "long.wav".into(),
            later: 5.0,
        }),
        ..AudioItem::new("long.wav")
    }
    .to_data();
    let store = counting_store();
    let mut processor = follow_with(&store, &[&guided]);
    let schedule = &processor.schedule.read().contents.clips;
    let (Source::Streamed(own), Some((Source::Streamed(guide), _))) = (&schedule[0].clip.media, &schedule[0].clip.guide) else {
        panic!("both streamed");
    };
    assert!(!Arc::ptr_eq(own, guide));
}

#[test]
fn a_landing_claims_its_actual_window_and_respects_an_existing_writer() {
    use item::ItemPlayer as _;

    let (player, mut processor) = follower(&store_at(HZ));
    follow(&player, &[&cut(1, 1.0, 8.0, 0.5)]);
    let window = windows_of(&mut processor).remove(0);
    let id = Arc::as_ptr(&window) as usize;
    assert!(player.claim_landing(&mut |key| key == id));
    assert!(!player.claim_landing(&mut |key| key != id));
}

/// A locate read the file's own frames into a window at the engine's rate:
/// a 44.1 kHz file played another place for a quarter of a second.
#[test]
fn a_locate_lands_on_the_frames_there_or_on_none_when_the_file_is_at_another_rate() {
    use item::ItemPlayer as _;
    let landed = |rate: u32| {
        let store = store_at(rate);
        let (follower, mut processor) = follower(&store);
        follow(&follower, &[&cut(1, 1.0, 8.0, 0.5)]);
        follower.land(6.0);
        let window = windows_of(&mut processor).remove(0);
        // Five seconds into the item, from half a second into the file.
        let at = 5 * u64::from(HZ) + u64::from(HZ) / 2;
        window.read(at, at + 100).map(|reading| reading.sample(at, 0))
    };
    assert_eq!(landed(HZ), Some(ramp(5 * u64::from(HZ) + u64::from(HZ) / 2, 0)));
    assert_eq!(landed(44_100), None);
}

/// A window `way` for `item`, from its first frame as it plays.
fn window_for(item: &Item, way: media::Way, reader: &mut Ramp) -> Arc<Window> {
    let from = u64::try_from(crate::first_frame(item, RATE)).unwrap();
    Arc::new(Window::open_way(info(), reader, from, SHAPE, way))
}

#[test]
fn reversed_and_looping_clips_streamed_play_sample_for_sample_what_decoding_whole_plays() {
    // Reversed at rate 1 (frame for frame back from 8.25 s of media), at
    // 2 tape and at 1.5 with pitch kept (the vocoder reading its window
    // downward); looped from 9 s (the seam a second in) at 1 and at 2 tape.
    let reversed = |rate: f64, keep: bool| {
        let mut item = warped(rate, keep, 0.0);
        item.reversed = true;
        item.length = 3.0;
        item
    };
    let looped = |rate: f64| {
        let mut item = warped(rate, false, 0.0);
        (item.loop_source, item.offset) = (true, 9.0);
        item
    };
    for item in [
        reversed(1.0, false),
        reversed(2.0, false),
        reversed(1.5, true),
        looped(1.0),
        looped(2.0),
    ] {
        let way = media::Way {
            reversed: item.reversed,
            looped: item.loop_source,
        };
        let whole = Player::with(&item, Source::Resident(decoded())).play(0, 3 * i64::from(HZ), || {});
        let mut source = Ramp { pause: Duration::ZERO };
        let window = window_for(&item, way, &mut source);
        let stop = Arc::new(AtomicBool::new(false));
        let reading = reader(window.clone(), source, stop.clone());
        let mut blocks = 0;
        let streamed = Player::with(&item, Source::Streamed(window.clone())).play(0, 3 * i64::from(HZ), paced(Instant::now(), &mut blocks));
        stop.store(true, Ordering::Relaxed);
        reading.join().unwrap();
        let what = format!("rate {}, reversed {}, looped {}", item.rate, item.reversed, item.loop_source);
        assert_eq!(window.underruns(), 0, "{what}");
        assert!(whole.iter().any(|(l, _)| *l != 0.0), "{what}: it played something");
        for (k, (a, b)) in whole.iter().zip(&streamed).enumerate() {
            assert_eq!((a.0.to_bits(), a.1.to_bits()), (b.0.to_bits(), b.1.to_bits()), "{what}: frame {k}");
        }
    }
}

#[test]
fn a_seek_into_a_reversed_streamed_clip_misses_once_then_plays_back_from_there() {
    // Reversed at rate 1 over 3 s from 0.25 s: item frame k plays media
    // frame 12,000 + 143,999 − k. After a seek to 2 s (item frame 72,000)
    // the first block misses; once the reader has been, it plays.
    let mut item = warped(1.0, false, 0.0);
    (item.reversed, item.length) = (true, 3.0);
    let mut source = Ramp { pause: Duration::ZERO };
    let window = window_for(
        &item,
        media::Way {
            reversed: true,
            looped: false,
        },
        &mut source,
    );
    let mut scratch = Vec::new();
    let mut fill = || while window.fill(&mut source.clone(), &mut scratch, 4_800) > 0 {};
    let mut player = Player::with(&item, Source::Streamed(window.clone()));
    let mut at = 0;
    while at < i64::from(HZ) {
        player.block(at, &mut Vec::new());
        fill();
        at += i64::from(BLOCK);
    }
    assert_eq!(window.underruns(), 0, "the reader kept up, downward");
    let to = 2 * i64::from(HZ) + 24_000;
    player.block(to, &mut Vec::new());
    assert_eq!(window.underruns(), 1);
    fill();
    let mut there = Vec::new();
    player.block(to + i64::from(BLOCK), &mut there);
    let k0 = (to + i64::from(BLOCK) - 24_000) as u64;
    assert!(
        there
            .iter()
            .enumerate()
            .all(|(j, (l, _))| *l == ramp(12_000 + 143_999 - (k0 + j as u64), 0) * (j.min(64) as f32 / 64.)),
        "after the seek"
    );
}

#[test]
fn reversed_and_looped_streaming_allocates_nothing_while_the_reader_and_every_core_are_busy() {
    for way in [
        media::Way {
            reversed: true,
            looped: false,
        },
        media::Way {
            reversed: false,
            looped: true,
        },
        media::Way {
            reversed: true,
            looped: true,
        },
    ] {
        let mut item = warped(1.5, true, 0.0);
        (item.reversed, item.loop_source, item.length) = (way.reversed, way.looped, 3.0);
        if way.looped {
            item.offset = 9.5;
        }
        let mut source = Ramp { pause: Duration::ZERO };
        let window = window_for(&item, way, &mut source);
        let stop = Arc::new(AtomicBool::new(false));
        let reading = reader(window.clone(), source, stop.clone());
        let spinning: Vec<_> = (0..thread::available_parallelism().map_or(2, |n| n.get()).max(2))
            .map(|_| {
                let stop = stop.clone();
                thread::spawn(move || {
                    let mut x = 0u64;
                    while !stop.load(Ordering::Relaxed) {
                        x = std::hint::black_box(x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1));
                    }
                })
            })
            .collect();
        let mut player = Player::with(&item, Source::Streamed(window.clone()));
        let mut out = Vec::with_capacity(4 * BLOCK as usize);
        player.block(0, &mut out);
        architect::rt::assert_no_alloc(|| {
            for round in 0..2_000_i64 {
                out.clear();
                let at = 24_000 + (round * i64::from(BLOCK)) % i64::from(HZ) + if round % 500 == 499 { i64::from(HZ) } else { 0 };
                player.block(at, &mut out);
            }
        });
        stop.store(true, Ordering::Relaxed);
        reading.join().unwrap();
        spinning.into_iter().for_each(|spinning| spinning.join().unwrap());
    }
}

/// A stretched item phased by a guide, both read while they play, minutes
/// of reading past the start of either: as with both decoded whole, and no
/// read of the guide missed.
#[test]
fn a_guide_is_read_ahead_beside_the_item_it_guides() {
    let mut stretched = item();
    (stretched.rate, stretched.preserve_pitch) = (0.9, true);
    stretched.data = AudioItem {
        guide: Some(audio_item::Guide {
            source: "over.wav".into(),
            later: 0.0025,
        }),
        ..AudioItem::new("long.wav")
    }
    .to_data();
    let play = |own: Source, guide: Source, mut between: Box<dyn FnMut() + '_>| {
        let mut player = Player::with(&item(), own.clone());
        let made = clip(&stretched, RATE, |audio: &AudioItem| {
            Some(if audio.source.0 == "over.wav" { guide.clone() } else { own.clone() })
        });
        assert!(made.as_ref().is_some_and(|clip| clip.guide.is_some()));
        player._controller.play(made);
        player.play(0, 4 * i64::from(HZ), &mut *between)
    };
    let whole = play(Source::Resident(decoded()), Source::Resident(decoded()), Box::new(|| {}));
    let mut source = Ramp { pause: Duration::ZERO };
    let own = Arc::new(Window::open(info(), &mut source, 0, SHAPE));
    let guide = Arc::new(Window::open(info(), &mut source, 0, SHAPE));
    let mut scratch = Vec::new();
    // The reader, up to date between blocks.
    let fill = || {
        for window in [&own, &guide] {
            while window.fill(&mut source, &mut scratch, 4_800) > 0 {}
        }
    };
    let streamed = play(Source::Streamed(own.clone()), Source::Streamed(guide.clone()), Box::new(fill));
    assert_eq!((own.underruns(), guide.underruns()), (0, 0));
    assert!(whole.iter().any(|(l, _)| l.abs() > 0.1), "it played something");
    assert_eq!(
        whole.iter().zip(&streamed).position(|(a, b)| a != b),
        None,
        "the first frame that differs"
    );
}

#[test]
fn a_stopped_start_with_a_shared_crossfade_lands_at_the_earlier_offset() {
    use item::ItemPlayer as _;
    for offsets in [[1.01, 1.0], [1.0, 1.01]] {
        let store = counting_store();
        let (follower, mut processor) = follower(&store);
        let clips = [cut(1, 0., 8., offsets[0]), cut(2, 0., 8., offsets[1])];
        follow(&follower, &clips.each_ref());
        let windows = windows_of(&mut processor);
        assert!(Arc::ptr_eq(&windows[0], &windows[1]));
        let at = u64::from(HZ) * 6;
        assert!(!windows[0].ready_to_land(at));
        follower.land(5.);
        assert!(windows[0].ready_to_land(at));
        assert_eq!(windows[0].read(at, at + 100).unwrap().sample(at, 0), ramp(at, 0));
    }
}

#[test]
fn a_landing_does_not_open_a_file_needed_only_much_later() {
    let store = counting_store();
    let (follower, _processor) = follower(&store);
    follow(&follower, &[&cut(1, 20., 3., 5.)]);
    let mut frames = Vec::new();
    follower.land_each(0., media::LANDING, |_, _, frame| frames.push(frame));
    assert!(frames.is_empty());
    follower.land_each(19.999, media::LANDING, |_, _, frame| frames.push(frame));
    assert_eq!(frames, [5 * u64::from(HZ)]);
}

#[test]
fn undo_primes_the_restored_take_before_publishing_it() {
    let (follower, mut processor) = follower(&counting_store());
    let take = item();
    follow(&follower, &[&take]);
    follow(&follower, &[]);
    let at = 5 * i64::from(HZ);
    processor.cursor.store(at, Ordering::Relaxed);
    follow(&follower, &[&take]);
    let window = windows_of(&mut processor).remove(0);
    let frame = (at - 12_000 + i64::from(BLOCK)) as u64;
    let reading = window.read(frame, frame + u64::from(BLOCK)).expect("already primed");
    assert_eq!(reading.sample(frame, 0), ramp(frame, 0));
}

#[test]
fn a_starved_take_fades_without_ducking_the_other_take() {
    let mut source = Ramp { pause: Duration::ZERO };
    let window = window(&mut source);
    let mut player = Player::new(Source::Streamed(window.clone()));
    let other = decoded();
    let take = item();
    player._controller.play([
        clip(&take, RATE, |_| Some(Source::Resident(other.clone()))).unwrap(),
        clip(&take, RATE, |_| Some(Source::Streamed(window.clone()))).unwrap(),
    ]);
    let at = 24_000 + 4_800 - i64::from(BLOCK) - 1;
    player.block(at, &mut Vec::new());
    let mut out = Vec::new();
    player.block(at + i64::from(BLOCK), &mut out);
    let mut scratch = Vec::new();
    window.fill(&mut source, &mut scratch, 4_800);
    player.block(at + 2 * i64::from(BLOCK), &mut out);
    assert_eq!(window.underruns(), 1);
    for (i, &(left, right)) in out.iter().enumerate() {
        let other = ramp(16_799 + i as u64, 0);
        let take = if i < BLOCK as usize {
            ramp(16_798, 0) * (63_usize.saturating_sub(i) as f32 / 64.)
        } else {
            other * ((i - BLOCK as usize).min(64) as f32 / 64.)
        };
        assert!((left - other - take).abs() < 1e-6 && (right + 0.5 * left).abs() < 1e-6, "frame {i}");
    }
}

#[test]
fn a_cut_just_after_a_seek_can_read_earlier_in_the_file() {
    use item::ItemPlayer as _;
    let (follower, mut processor) = follower(&counting_store());
    let clips = [cut(1, 0., 5.02, 1.), cut(2, 5.01, 2., 5.96)];
    follow(&follower, &clips.each_ref());
    let windows = windows_of(&mut processor);
    assert!(Arc::ptr_eq(&windows[0], &windows[1]));
    follower.land(5.);
    let first = 6 * u64::from(HZ);
    let next = first - 1920;
    assert!(windows[0].read(first, first + 1025).is_some());
    assert!(windows[0].read(next, next + 1025).is_some());
}

#[test]
fn reversing_a_cut_restores_the_prepared_landings_until_a_normal_follow() {
    use item::ItemPlayer as _;
    let (follower, mut processor) = follower(&store_at(HZ));
    let part = |at| {
        let mut piece = item();
        piece.position = at;
        Arc::new(item::PlayerPart {
            pieces: vec![piece],
            song: Arc::new(item::PlayerSong {
                tempo: Default::default(),
                timebases: Default::default(),
                envelopes: Default::default(),
            }),
        })
    };
    let before = part(0.5);
    let after = part(1.0);
    let play = |part: &Arc<item::PlayerPart>| {
        follower.follow_part(part);
        follower.landings.lock().unwrap().clone()
    };
    let initial = processor.schedule.read().clone();
    follower.prepare_parts().unwrap()(&after, &before);
    assert!(Arc::ptr_eq(&initial.contents, &processor.schedule.read().contents));
    let warmed = follower.anticipated.lock().unwrap().ready[1].landings.clone();
    let first = play(&before);
    assert!(Arc::ptr_eq(&first, &warmed));
    let earlier = processor.schedule.read().clone();
    let second = play(&after);
    assert!(!Arc::ptr_eq(&first, &second));
    assert!(Arc::ptr_eq(&first, &play(&before)));
    let restored = processor.schedule.read().clone();
    assert!(Arc::ptr_eq(&earlier.contents, &restored.contents));
    assert_ne!(earlier.activation, restored.activation);
    assert_eq!(processor.schedule.read().contents.clips[0].clip.start, i64::from(HZ) / 2);
    assert!(Arc::ptr_eq(&second, &play(&after)));
    assert_eq!(processor.schedule.read().contents.clips[0].clip.start, i64::from(HZ));
    assert!(!Arc::ptr_eq(&second, &play(&part(1.0))));
    let late = follower.prepare_parts().unwrap();
    follow(&follower, &[&item()]);
    late(&after, &before);
    assert!(follower.anticipated.lock().unwrap().ready.is_empty());
    assert!(follower.retained.lock().unwrap().is_empty());
    assert!(!Arc::ptr_eq(&second, &play(&after)));
}

#[test]
fn a_guided_stretch_returns_to_its_prepared_schedule_and_seeks_at_its_old_next_frame() {
    use item::ItemPlayer as _;
    let make = |rate| {
        let mut piece = warped(rate, true, 0.);
        piece.offset = 0.;
        piece.data = AudioItem {
            guide: Some(audio_item::Guide {
                source: "guide.wav".into(),
                later: 0.,
            }),
            ..AudioItem::new("long.wav")
        }
        .to_data();
        Arc::new(item::PlayerPart {
            pieces: vec![piece],
            song: Arc::new(item::PlayerSong {
                tempo: Default::default(),
                timebases: Default::default(),
                envelopes: Default::default(),
            }),
        })
    };
    let (before, after) = (make(1.), make(0.9));
    let play = |resume| {
        let (follower, mut processor) = follower(&store_at(HZ));
        let mut rig = Rig::new(
            &processor,
            &Format {
                max_frames: BLOCK,
                channels: 2,
                events: 8,
            },
        );
        let mut block = Block::new(0, BLOCK, RATE);
        let mut render = |processor: &mut AudioItemPlayerProcessor, at| {
            rig.clear_inputs(BLOCK);
            assert!(rig.input::<Timeline>(0).unwrap().push(TimelineEvent {
                offset: 0,
                position: Samples(at),
                playing: true,
                bpm: 120.,
                quarters_past: 0.,
                metronome: false,
                rate: 1.,
                fraction: 0.,
                looping: Default::default(),
                meter: Default::default(),
            }));
            rig.run(processor, &block);
            block = block.next();
            rig.output::<Audio>(0).unwrap().channel(0)[..BLOCK as usize].to_vec()
        };
        let at = i64::from(HZ) / 2;
        follower.follow_part(&after);
        let first = processor.schedule.read().contents.clone();
        assert!(first.clips[0].clip.guide.is_some());
        if resume {
            render(&mut processor, at);
            follower.follow_part(&before);
            render(&mut processor, at);
            follower.follow_part(&after);
            assert!(Arc::ptr_eq(&first, &processor.schedule.read().contents));
        }
        render(&mut processor, at + i64::from(BLOCK))
    };
    let expected = play(false);
    assert!(expected.iter().any(|x| x.abs() > 0.));
    assert_eq!(play(true), expected);
}
