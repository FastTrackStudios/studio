//! Plays one track's video items: a controller/processor pair, as
//! `audio-item-player` is, producing `video` frames instead of samples.
//!
//! - The **follower** (control side) turns the track's video items into
//!   clips: each item where it plays in seconds (a beats item retimed on
//!   the song's tempo map, `timebase`), what its media is (its own
//!   `VideoInfo`, or the decoder's probe), and a [`FrameCache`] of its own,
//!   kept while the item plays the same media.
//! - The **reader** (a thread of its own, [`Reader`]) fills each clip's
//!   cache ahead of where its clip is wanted: frames decoded into the
//!   engine's [`FramePool`] by the decoder service, a frame it replaces let
//!   go a quarter of a second later (longer than any handle to it can be in
//!   flight: the graph's latency, a display's frame).
//! - The **processor** (the graph thread) follows the transport's timeline.
//!   On each run's first frame, and on every frame where the picture
//!   changes, it sends the [`FrameHandle`] of the frame showing: the clip
//!   on top ([`video_item::timing`]'s rule on one track: the latest
//!   started, then the larger id), its source frame at the playhead
//!   (paused or playing: a stopped transport shows its frame). Where no
//!   clip shows, a black frame. A frame not decoded yet repeats the last
//!   one sent and is counted on its clip ([`FrameCache::late`]): the graph
//!   thread never waits, reads a file or allocates.
//!
//! The picture and its linked sound stay together because they are timed
//! by the same item fields (`video_item::keep_linked` moves both) and the
//! same timeline frame.

use std::{
    cell::RefCell,
    collections::HashMap,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use item::{Item, ItemId, ItemPlayer, KindPlayer, Song};
use media::MediaId;
use processor::{Inputs, Outputs, Port, Processor};
use time::Block;
use transport::{Follow, Run, Timeline};
use video::{FrameEvent, FrameHandle, FramePool, FrameRate, Video, rgba};
use video_decoder::{FrameReader, VideoDecoderRef};
use video_item::{KIND, VideoItem};

/// Frames a clip's cache holds, and of them how many are kept behind
/// where it's wanted.
pub const CACHED: u64 = 16;
pub const BEHIND: u64 = 3;
/// How long a replaced frame is kept before its slot is written again.
pub const KEEP: Duration = Duration::from_millis(250);

const EMPTY: u64 = u64::MAX;

/// A clip's decoded frames near where it plays: slots of (source frame,
/// handle), read by the graph thread without waiting, filled by the reader.
pub struct FrameCache {
    slots: Box<[AtomicU64]>,
    wanted: AtomicU64,
    late: AtomicU64,
}

impl std::fmt::Debug for FrameCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FrameCache")
            .field("wanted", &self.wanted.load(Ordering::Relaxed))
            .field("late", &self.late())
            .finish()
    }
}

impl FrameCache {
    pub fn new() -> FrameCache {
        FrameCache {
            slots: (0..CACHED).map(|_| AtomicU64::new(EMPTY)).collect(),
            wanted: AtomicU64::new(0),
            late: AtomicU64::new(0),
        }
    }

    /// The handle of source frame `frame`, if it's decoded. Real-time safe.
    pub fn get(&self, frame: u64) -> Option<FrameHandle> {
        let slot = self.slots[(frame % CACHED) as usize].load(Ordering::Acquire);
        (slot != EMPTY && slot >> 32 == frame).then_some(FrameHandle(slot as u32))
    }

    /// The clip plays from `frame` now. Real-time safe.
    pub fn want(&self, frame: u64) {
        self.wanted.store(frame, Ordering::Relaxed);
    }

    /// Frames shown late (the last one repeated in their place) so far.
    pub fn late(&self) -> u64 {
        self.late.load(Ordering::Relaxed)
    }

    fn missed(&self) {
        self.late.fetch_add(1, Ordering::Relaxed);
    }

    /// Decode up to `most` frames from where it's wanted that aren't
    /// there; what each replaces goes to `retired`. How many it decoded.
    fn fill(&self, reader: &mut dyn FrameReader, pool: &FramePool, retired: &mut Vec<(FrameHandle, Instant)>, most: usize) -> usize {
        let frames = reader.info().frames;
        let wanted = self.wanted.load(Ordering::Relaxed);
        let mut decoded = 0;
        for frame in wanted..(wanted + CACHED - BEHIND).min(frames) {
            if decoded == most {
                break;
            }
            if self.get(frame).is_some() {
                continue;
            }
            let Some(writing) = pool.take() else { break };
            if reader.frame(frame, &writing).is_err() {
                break; // dropped: its slot is free again
            }
            let handle = writing.finish(frame);
            let old = self.slots[(frame % CACHED) as usize].swap((frame << 32) | u64::from(handle.0), Ordering::AcqRel);
            if old != EMPTY {
                retired.push((FrameHandle(old as u32), Instant::now()));
            }
            decoded += 1;
        }
        decoded
    }

    /// Every frame it holds, let go.
    fn empty(&self, retired: &mut Vec<(FrameHandle, Instant)>) {
        for slot in self.slots.iter() {
            let old = slot.swap(EMPTY, Ordering::AcqRel);
            if old != EMPTY {
                retired.push((FrameHandle(old as u32), Instant::now()));
            }
        }
    }
}

impl Default for FrameCache {
    fn default() -> FrameCache {
        FrameCache::new()
    }
}

/// What the reader thread and its players share.
struct Shared {
    pool: Arc<FramePool>,
    clips: Mutex<Vec<(Arc<FrameCache>, Box<dyn FrameReader>)>>,
    stop: AtomicBool,
}

/// The reader thread: fills every clip's cache it's given, and lets go of
/// frames nothing can be showing any more.
pub struct Reader {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Reader {
    /// A reader decoding into `pool`, looking again every `rest` when
    /// nothing needed decoding.
    pub fn start(pool: Arc<FramePool>, rest: Duration) -> std::io::Result<Reader> {
        let shared = Arc::new(Shared {
            pool,
            clips: Mutex::new(Vec::new()),
            stop: AtomicBool::new(false),
        });
        let thread = {
            let shared = shared.clone();
            std::thread::Builder::new().name("video reader".into()).spawn(move || {
                let mut retired = Vec::new();
                while !shared.stop.load(Ordering::Relaxed) {
                    let decoded = pass(&shared, &mut retired);
                    let now = Instant::now();
                    retired.retain(|(handle, when)| {
                        let keep = now.duration_since(*when) < KEEP;
                        if !keep {
                            shared.pool.release(*handle);
                        }
                        keep
                    });
                    if decoded == 0 {
                        std::thread::sleep(rest);
                    }
                }
            })?
        };
        Ok(Reader {
            shared,
            thread: Some(thread),
        })
    }

    pub fn pool(&self) -> &Arc<FramePool> {
        &self.shared.pool
    }

    /// Keep `cache` filled from `reader` while anyone holds the cache.
    pub fn add(&self, cache: Arc<FrameCache>, reader: Box<dyn FrameReader>) {
        self.shared
            .clips
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((cache, reader));
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// One round of every clip; the frames decoded.
fn pass(shared: &Shared, retired: &mut Vec<(FrameHandle, Instant)>) -> usize {
    let mut clips = shared.clips.lock().unwrap_or_else(PoisonError::into_inner);
    clips.retain(|(cache, _)| {
        let played = Arc::strong_count(cache) > 1;
        if !played {
            cache.empty(retired);
        }
        played
    });
    clips
        .iter_mut()
        .map(|(cache, reader)| cache.fill(reader.as_mut(), &shared.pool, retired, 4))
        .sum()
}

/// One video item, as the processor plays it.
#[derive(Debug, Clone)]
pub struct Clip {
    pub id: ItemId,
    /// Where it plays on the timeline, seconds.
    pub start: f64,
    pub end: f64,
    /// Seconds into its media at its start, and how fast it plays them.
    pub offset: f64,
    pub rate: f64,
    pub media_rate: FrameRate,
    pub frames: u64,
    pub cache: Arc<FrameCache>,
}

impl Clip {
    /// Its source frame at `t` seconds, if it shows then.
    pub fn frame_at(&self, t: f64) -> Option<u64> {
        if t < self.start || t >= self.end {
            return None;
        }
        u64::try_from(self.media_rate.frame_at(self.offset + (t - self.start) * self.rate))
            .ok()
            .filter(|frame| *frame < self.frames)
    }

    /// Where on the timeline its source frame `frame` starts.
    fn starts(&self, frame: u64) -> f64 {
        self.start + (self.media_rate.seconds(frame as i64) - self.offset) / self.rate
    }
}

/// What the processor plays: the clips, and the black frame shown where
/// none does.
#[derive(Debug, Clone, Default)]
pub struct Schedule {
    pub clips: Vec<Clip>,
    pub black: Option<FrameHandle>,
}

/// The clip on top at `t` (latest started, then the larger id) and its frame.
fn on_top(clips: &[Clip], t: f64) -> Option<(&Clip, u64)> {
    clips
        .iter()
        .filter_map(|clip| Some((clip, clip.frame_at(t)?)))
        .max_by(|(a, _), (b, _)| a.start.total_cmp(&b.start).then(a.id.cmp(&b.id)))
}

/// The video items of one track, played.
#[architect::processor(name = "video items")]
pub struct VideoItemPlayer {
    /// What to play: published by the controller, read by the processor.
    #[value]
    #[init(Schedule::default())]
    schedule: Schedule,
    #[init(Follow::default())]
    follow: Follow,
    /// The last frame sent: what a late frame repeats.
    #[init(None)]
    last: Option<FrameHandle>,
    /// Frames shown in the last block (changes of picture sent).
    #[measure]
    pub shown: u32,
}

const PORTS: &[Port] = &[Port::input::<Timeline>("timeline"), Port::output::<Video>("out")];

impl Processor for VideoItemPlayerProcessor {
    fn name(&self) -> &'static str {
        "video items"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(timeline), Some(out)) = (inputs.get::<Timeline>(0), outputs.get_mut::<Video>(0)) else {
            return;
        };
        let schedule: &Schedule = self.schedule.read();
        let hz = f64::from(block.rate.hz());
        let last = &mut self.last;
        let mut shown = 0;
        self.follow.block(timeline, block.frames, |run| {
            shown += play(schedule, &run, hz, last, |event| out.push(event));
        });
        self.shown.set(shown);
    }
}

/// One run: each clip told where it's wanted, and the frames to show sent
/// through `send`: on the run's first frame, and where the picture
/// changes. How many it sent.
fn play(schedule: &Schedule, run: &Run, hz: f64, last: &mut Option<FrameHandle>, mut send: impl FnMut(FrameEvent) -> bool) -> u32 {
    let first = run.position.0;
    let seconds = |frame: i64| frame as f64 / hz;
    let at = seconds(first);
    for clip in &schedule.clips {
        // Where it plays now, or its first frame while it's ahead.
        if at < clip.end {
            let from = if at < clip.start {
                clip.frame_at(clip.start)
            } else {
                clip.frame_at(at)
            };
            if let Some(frame) = from {
                clip.cache.want(frame);
            }
        }
    }
    let mut sent = 0;
    let mut offset: i64 = 0;
    let frames = i64::from(run.frames);
    let mut showing: Option<(ItemId, u64)> = None;
    while offset < frames {
        let t = seconds(first + offset);
        let top = on_top(&schedule.clips, t);
        let now = top.map(|(clip, frame)| (clip.id, frame));
        if offset == 0 || now != showing {
            let handle = match top {
                Some((clip, frame)) => match clip.cache.get(frame) {
                    Some(handle) => Some(handle),
                    None => {
                        clip.cache.missed();
                        *last
                    }
                },
                None => schedule.black,
            };
            if let Some(handle) = handle {
                if send(FrameEvent {
                    offset: run.offset + offset as u32,
                    frame: handle,
                }) {
                    sent += 1;
                }
                *last = Some(handle);
            }
            showing = now;
        }
        // The next timeline frame the picture may change on: the clip on
        // top's next source frame, or where any clip starts or ends.
        let mut next = f64::INFINITY;
        if let Some((clip, frame)) = top {
            next = next.min(clip.starts(frame + 1));
        }
        for clip in &schedule.clips {
            for edge in [clip.start, clip.end] {
                if edge > t {
                    next = next.min(edge);
                }
            }
        }
        let step = ((next * hz).ceil() as i64 - first).max(offset + 1);
        offset = if next.is_finite() { step } else { frames };
    }
    sent
}

impl VideoItemPlayerController {
    /// Play `schedule` from the next block on. Never waits; what it
    /// replaces is freed here, on the control side.
    pub fn play(&self, schedule: Schedule) {
        self.set_schedule_with(|playing| *playing = schedule);
    }
}

/// The video kind's player part, registered in the engine's
/// `item::ItemKinds`: a player per track, decoding through `decoder` into
/// the reader's pool.
#[derive(Clone)]
pub struct VideoItems {
    pub decoder: VideoDecoderRef,
    pub reader: Arc<Reader>,
    /// The black frame shown where no item does, held for good.
    pub black: Option<FrameHandle>,
}

impl VideoItems {
    /// The kind's player part, its reader started on `pool`, one of whose
    /// frames it keeps black.
    pub fn start(decoder: VideoDecoderRef, pool: Arc<FramePool>) -> std::io::Result<VideoItems> {
        let black = pool.take().map(|writing| {
            writing.fill(rgba(0, 0, 0, 255));
            writing.finish(u64::MAX)
        });
        Ok(VideoItems {
            decoder,
            reader: Arc::new(Reader::start(pool, Duration::from_millis(2))?),
            black,
        })
    }
}

impl KindPlayer for VideoItems {
    fn kind(&self) -> &'static str {
        KIND
    }

    /// Pictures, to the track's video outlet.
    fn outputs(&self) -> &'static [Port] {
        &PORTS[1..]
    }

    fn player(&self) -> (Box<dyn Processor>, Box<dyn ItemPlayer>) {
        let (controller, processor) = VideoItemPlayer::pair();
        let follower = Follower {
            controller,
            decoder: self.decoder.clone(),
            reader: self.reader.clone(),
            black: self.black,
            caches: Mutex::new(HashMap::new()),
        };
        (Box::new(processor), Box::new(follower))
    }
}

/// Follows one track's video items.
pub struct Follower {
    controller: VideoItemPlayerController,
    decoder: VideoDecoderRef,
    reader: Arc<Reader>,
    black: Option<FrameHandle>,
    /// Each item's cache, by the media it plays.
    caches: Mutex<HashMap<ItemId, (MediaId, Arc<FrameCache>)>>,
}

impl Follower {
    /// A follower outside the engine (a test's): `controller`'s processor
    /// plays what it follows.
    pub fn new(
        controller: VideoItemPlayerController,
        decoder: VideoDecoderRef,
        reader: Arc<Reader>,
        black: Option<FrameHandle>,
    ) -> Follower {
        Follower {
            controller,
            decoder,
            reader,
            black,
            caches: Mutex::new(HashMap::new()),
        }
    }

    /// Frames its items showed late (the last repeated) since they opened.
    pub fn late(&self) -> u64 {
        self.caches
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .map(|(_, cache)| cache.late())
            .sum()
    }

    /// The clip `item` plays as, if it plays: a video item, not muted, whose
    /// media the decoder knows. Its cache is the one `open` had for it while
    /// it plays the same media, else a new one the reader fills.
    fn clip(&self, item: &Item, song: &Song<'_>, open: &RefCell<HashMap<ItemId, (MediaId, Arc<FrameCache>)>>) -> Option<Clip> {
        if item.kind != KIND || item.muted {
            return None;
        }
        let video = VideoItem::from_data(&item.data)?;
        let info = match video.info {
            Some(info) => info,
            None => self.decoder.probe(&video.source).ok()?,
        };
        let placed = song.placed(item).retime(song.tempo);
        let cache = match open.borrow_mut().remove(&item.id) {
            Some((source, cache)) if source == video.source => cache,
            _ => {
                let reader = self.decoder.open(&video.source).ok()?;
                let cache = Arc::new(FrameCache::new());
                self.reader.add(cache.clone(), reader);
                cache
            }
        };
        Some(Clip {
            id: item.id,
            start: placed.position,
            end: placed.position + placed.length,
            offset: placed.offset,
            rate: placed.rate,
            media_rate: info.rate,
            frames: info.frames,
            cache,
        })
    }
}

impl ItemPlayer for Follower {
    fn follow(&self, items: &[&Item], song: &Song<'_>) {
        let mut caches = self.caches.lock().unwrap_or_else(PoisonError::into_inner);
        let open = RefCell::new(std::mem::take(&mut *caches));
        let mut kept = HashMap::new();
        let clips: Vec<Clip> = items
            .iter()
            .filter_map(|item| {
                let clip = self.clip(item, song, &open)?;
                let source = VideoItem::from_data(&item.data).map(|video| video.source).unwrap_or_default();
                kept.insert(item.id, (source, clip.cache.clone()));
                Some(clip)
            })
            .collect();
        *caches = kept;
        self.controller.play(Schedule { clips, black: self.black });
    }
}
