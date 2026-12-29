//! **The render ahead's plan and its player** (old Studio's dual-buffer
//! engine, `daw/standalone/src/audio_engine/ahead.rs` at `6985ad98f`; Cubase's
//! ASIO-Guard, REAPER's anticipative FX): the parts that say what a thread
//! rendering ahead of the playhead renders next, and what the real-time
//! block plays of what it rendered.
//!
//! The design kept from old Studio:
//!
//! - The tracks nothing live touches are rendered by a thread of their own,
//!   up to a depth ahead of the playhead, in **chunks** ([`Chunk`]); the
//!   real-time block renders only the live tracks, starting from the chunks'
//!   **feed** ([`Feed`]) for its frames ([`Player::window`]).
//! - Both sides agree on where the song is by **run**: every chunk says
//!   which run of the transport it belongs to (its generation), the frame of
//!   the run it starts at, and where that is on the timeline. Anything not
//!   foreseen (a locate, play after stop, a changed live set) starts a new
//!   run ([`Heard::Elsewhere`], [`Player::restart`]). A loop is foreseen: the
//!   plan wraps where the transport wraps, on the loop's end exactly, and
//!   never once past it ([`Course`]). (Old Studio's transport wrapped at the
//!   end of the device block that reached the loop's end; the new one wraps
//!   on the sample.)
//! - **An edit is heard at once**: a change to what was rendered ahead makes
//!   a new **edition** from a cut just past the playhead ([`Control::cut`],
//!   [`Place::rewind`]); the block plays the freshest edition of each frame,
//!   crossfades where it changes edition, and plays the old edition where
//!   the new hasn't come yet: the edit a little late, never a gap.
//! - How far ahead it aims follows the machine ([`Aim`]); chunks start small
//!   near the playhead and grow ([`chunk_size`]).
//!
//! Real-time safe on the player's side: the chunks come and go through
//! ring buffers made with the player, its lists have their room from the
//! start, and [`Control`] and [`Counters`] are atomics. A window longer than
//! the frames it was made for ([`Player::new`]'s `frames`) grows its buffer
//! once.

mod ahead;
mod feed;
mod live;
#[cfg(test)]
mod tests;

pub use ahead::{Ahead, AheadThread, Prefs};
pub use feed::{Feed, Lane, PEAK_GRAIN, Tail, peak};
pub use live::{Routed, Side, live_print, live_set};

use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
};

/// A loop the transport wraps at, timeline samples.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wrap {
    pub start: f64,
    pub end: f64,
}

impl Wrap {
    /// Where the playhead is `frames` frames on from `at`, as the transport
    /// moves it: round the loop from its end, if it is before the end.
    #[must_use]
    pub fn advanced(wrap: Option<Wrap>, at: f64, frames: u64) -> f64 {
        let ran = at + frames as f64;
        match wrap.filter(|w| w.end > w.start && at < w.end) {
            Some(w) if ran >= w.end => w.start + (ran - w.end).rem_euclid(w.end - w.start),
            _ => ran,
        }
    }
}

/// Where the render ahead stands on the timeline: the next frame it
/// renders, and how far into one of the device's blocks that frame falls
/// (the transport wraps a loop only at the end of a block).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Course {
    pub at: f64,
    pub block: usize,
    pub into_block: usize,
}

impl Course {
    /// The next chunk of at most `want` frames: how many to render from
    /// [`at`](Self::at), and where the course stands after them. A chunk
    /// never runs past the loop's end; the course after it starts at the
    /// loop's start, as the transport does. A course already past the end
    /// plays on (the transport never comes back from there).
    #[must_use]
    pub fn next(self, want: usize, wrap: Option<Wrap>) -> (usize, Course) {
        let block = self.block.max(1);
        let want = want.max(1);
        let to_end = wrap
            .filter(|w| w.end > w.start && self.at < w.end)
            .map(|w| ((w.end - self.at).ceil() as usize).max(1));
        let frames = to_end.map_or(want, |to_end| want.min(to_end));
        let at = Wrap::advanced(wrap, self.at, frames as u64);
        (
            frames,
            Course {
                at,
                block,
                into_block: (self.into_block + frames) % block,
            },
        )
    }

    /// The course `frames` on, wrapping where the transport would.
    #[must_use]
    pub fn skip(mut self, mut frames: usize, wrap: Option<Wrap>) -> Course {
        while frames > 0 {
            let (went, next) = self.next(frames, wrap);
            self = next;
            frames -= went;
        }
        self
    }
}

/// How much to render next with `ahead_by` frames ready: one device block
/// while there are fewer than two, doubling from there up to `chunk`, never
/// past the depth; whole device blocks, so a block's frames start where a
/// chunk's do.
#[must_use]
pub fn chunk_size(ahead_by: usize, block: usize, chunk: usize, depth: usize) -> usize {
    let block = block.max(1);
    let grown = if ahead_by < 2 * block {
        block
    } else {
        ahead_by.next_power_of_two().min(chunk)
    };
    let frames = grown.min(depth.saturating_sub(ahead_by).max(block));
    (frames / block).max(1) * block
}

/// Windows the fill must stay above half the aim before the aim is lowered
/// a step.
pub const CALM_WINDOWS: u32 = 5;

/// How far ahead the render ahead aims, between a floor and its depth:
/// deeper the moment its fill dips (the machine took its time from it),
/// shallower again, a step at a time, after a while of keeping well ahead
/// with time to spare. Shallow, an edit throws away less; deep, a busy
/// machine has more to eat into.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aim {
    pub target: usize,
    floor: usize,
    depth: usize,
    /// The least it was ahead by in this window, and windows in a row it
    /// kept well ahead.
    low: usize,
    calm: u32,
}

impl Aim {
    #[must_use]
    pub fn new(floor: usize, depth: usize) -> Self {
        Self {
            target: depth,
            floor: floor.min(depth),
            depth,
            low: usize::MAX,
            calm: 0,
        }
    }

    /// Ahead by `ahead_by` frames now.
    pub fn saw(&mut self, ahead_by: usize) {
        self.low = self.low.min(ahead_by);
    }

    /// A new run: what this window saw is forgotten.
    pub fn forget(&mut self) {
        self.low = usize::MAX;
    }

    /// A window over, which rendered at `load` of real time: up at once if
    /// the fill fell under a quarter of the aim, down a step after
    /// [`CALM_WINDOWS`] above half of it with the render ahead under half a
    /// core.
    pub fn settle(&mut self, load: f64) {
        let low = std::mem::replace(&mut self.low, usize::MAX);
        if low == usize::MAX {
            return;
        }
        if low < self.target / 4 {
            self.target = (self.target * 2).min(self.depth);
            self.calm = 0;
        } else if low > self.target / 2 && load < 0.5 {
            self.calm += 1;
            if self.calm >= CALM_WINDOWS {
                self.target = (self.target * 3 / 4).max(self.floor);
                self.calm = 0;
            }
        } else {
            self.calm = 0;
        }
    }
}

/// The render ahead's place in a run: the next frame it renders, where that
/// is, and where each chunk still ahead of the playhead began, so an edit
/// can take it back to any frame of them.
#[derive(Clone, Debug)]
pub struct Place {
    pub produced: u64,
    pub course: Course,
    marks: std::collections::VecDeque<(u64, Course)>,
}

impl Place {
    #[must_use]
    pub fn new(course: Course) -> Self {
        Self {
            produced: 0,
            course,
            marks: std::collections::VecDeque::with_capacity(POOL * 4),
        }
    }

    /// A chunk of `frames` rendered from here: on past it.
    pub fn advance(&mut self, frames: usize, next: Course) {
        self.marks.push_back((self.produced, self.course));
        self.course = next;
        self.produced += frames as u64;
    }

    /// On to frame `frame` of the run, which the block has reached: what
    /// would come before it is already past.
    pub fn catch_up(&mut self, frame: u64, wrap: Option<Wrap>) {
        if frame > self.produced {
            self.course = self.course.skip((frame - self.produced) as usize, wrap);
            self.produced = frame;
        }
        // Marks behind the playhead are of no use but the last.
        while self.marks.len() >= 2 && self.marks[1].0 <= frame {
            self.marks.pop_front();
        }
    }

    /// Back to frame `frame` of the run, rendered before: the course from
    /// the chunk it fell in.
    pub fn rewind(&mut self, frame: u64, wrap: Option<Wrap>) {
        if frame >= self.produced {
            return;
        }
        let Some(&(from, course)) = self.marks.iter().rev().find(|(f, _)| *f <= frame) else {
            return;
        };
        self.course = course.skip((frame - from) as usize, wrap);
        self.produced = frame;
        while self.marks.back().is_some_and(|(f, _)| *f >= frame) {
            self.marks.pop_back();
        }
    }
}

impl Place {
    /// To frame `frame` of the run, the timeline there at `at` (a jump: no
    /// mark is needed, the course is new from there); what was rendered
    /// past it is forgotten.
    pub fn jump(&mut self, frame: u64, at: f64) {
        let block = self.course.block.max(1) as i64;
        let back = self.produced as i64 - frame as i64;
        let into_block = (self.course.into_block as i64 - back).rem_euclid(block) as usize;
        self.course = Course {
            at,
            block: block as usize,
            into_block,
        };
        self.produced = frame;
        while self.marks.back().is_some_and(|(f, _)| *f >= frame) {
            self.marks.pop_back();
        }
    }
}

/// One chunk rendered ahead.
#[derive(Clone, Debug, Default)]
pub struct Chunk {
    /// The run it belongs to, and its edition of that run.
    pub generation: u64,
    pub edition: u64,
    /// The frame of the run it starts at, and where that is on the timeline.
    pub first: u64,
    pub start: f64,
    pub frames: usize,
    pub feed: Feed,
}

impl Chunk {
    #[must_use]
    pub fn end(&self) -> u64 {
        self.first + self.frames as u64
    }

    #[must_use]
    pub fn covers(&self, frame: u64) -> bool {
        self.first <= frame && frame < self.end()
    }
}

/// How near a frame's timeline position has to be to count as it, samples.
const SAME_FRAME: f64 = 0.5;

/// Editions remembered: an edition more than this many behind the newest
/// is all stale.
pub const CUTS: usize = 64;

/// Chunks there are at most: what the render ahead has in hand and the
/// player holds, stale ones kept until passed or replaced.
pub const POOL: usize = 256;

/// Frames into a run before a block short of the render ahead fades on an
/// underrun (about 85 ms): until then the first chunks are on their way.
pub const STARTUP: u64 = 4096;

/// Frames an underrun fades to silence over (about 1.3 ms at 48 kHz).
pub const UNDERRUN_FADE: usize = 64;

/// What the player tells the render ahead, and the render ahead the
/// player: all atomics.
#[derive(Debug)]
pub struct Control {
    /// A new run needs its first block before the very next device tick.
    worker: std::sync::OnceLock<std::thread::Thread>,
    /// The run the render ahead follows; the player moves it on to start
    /// the render ahead again.
    pub generation: AtomicU64,
    /// Where that run starts (f64 bits), the device's block, how far into
    /// one it starts.
    pub restart_at: AtomicU64,
    pub block: AtomicUsize,
    pub into_block: AtomicUsize,
    /// The block renders whole meanwhile: render nothing.
    pub paused: AtomicBool,
    /// The frame of the run the render ahead goes on from.
    pub restart_frame: AtomicU64,
    /// Jumps already obsolete when this run began. A later jump can
    /// arrive before the worker first sees the new generation.
    restart_jumps: AtomicU64,
    /// Frames of the run the player has played.
    pub played: AtomicU64,
    /// The newest edition, and each edition's cut: the frame of the run it
    /// starts at (`cuts[e % CUTS]`). Edition 0 has none.
    pub edition: AtomicU64,
    cuts: [AtomicU64; CUTS],
    pub stop: AtomicBool,
    /// A jump of the timeline foreseen (a locate): from frame `jump_frame`
    /// of the run the course is at `jump_to` (f64 bits), heard from frame
    /// `jump_heard`; counted up by `jumps` once the rest are written.
    pub jumps: AtomicU64,
    pub jump_frame: AtomicU64,
    pub jump_to: AtomicU64,
    pub jump_heard: AtomicU64,
    /// The jumps the render ahead has taken in (their editions cut).
    pub jumps_taken: AtomicU64,
    /// The render ahead's thread runs, and the rounds it has gone (each
    /// renders a chunk or rests): what an offline wait on it counts, not
    /// the clock.
    pub running: AtomicBool,
    pub rounds: AtomicU64,
}

impl Default for Control {
    fn default() -> Self {
        Self {
            worker: std::sync::OnceLock::new(),
            generation: AtomicU64::new(0),
            restart_at: AtomicU64::new(0),
            block: AtomicUsize::new(0),
            into_block: AtomicUsize::new(0),
            paused: AtomicBool::new(true),
            restart_frame: AtomicU64::new(0),
            restart_jumps: AtomicU64::new(0),
            played: AtomicU64::new(0),
            edition: AtomicU64::new(0),
            cuts: std::array::from_fn(|_| AtomicU64::new(0)),
            stop: AtomicBool::new(false),
            jumps: AtomicU64::new(0),
            jump_frame: AtomicU64::new(0),
            jump_to: AtomicU64::new(0),
            jump_heard: AtomicU64::new(0),
            jumps_taken: AtomicU64::new(0),
            running: AtomicBool::new(false),
            rounds: AtomicU64::new(0),
        }
    }
}

impl Control {
    /// A new edition from frame `cut` of the run on: its cut first, then the
    /// edition, so a player that sees the edition sees its cut.
    pub fn cut(&self, edition: u64, cut: u64) {
        self.cuts[edition as usize % CUTS].store(cut, Ordering::Relaxed);
        self.edition.store(edition, Ordering::Release);
    }

    fn cut_of(&self, edition: u64) -> u64 {
        self.cuts[edition as usize % CUTS].load(Ordering::Relaxed)
    }
}

/// The render ahead's counters, read into the engine's audio health
/// (`AudioHealth::ahead_*`).
#[derive(Debug, Default)]
pub struct Counters {
    /// Blocks after a run's start that found less rendered than they needed.
    pub underruns: AtomicU64,
    /// Runs started.
    pub restarts: AtomicU64,
    /// Edits that took the render ahead back to just past the playhead.
    pub rewinds: AtomicU64,
    /// Frames played from an edition an edit had made stale.
    pub stale_frames: AtomicU64,
    /// How far ahead of the playhead it has rendered now, and aims to.
    pub fill_frames: AtomicU64,
    pub depth_frames: AtomicU64,
    /// Frames rendered ahead, and the time it took, all told: its load.
    pub frames: AtomicU64,
    pub render_ns: AtomicU64,
}

/// A switch from one edition to another under way: from which, and the
/// frame of the run it began at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Fade {
    from: u64,
    at: u64,
}

/// The frames a block plays from one chunk: which, and up to which frame of
/// the run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pick {
    slot: usize,
    until: u64,
    stale: bool,
}

/// A run's start, before the render ahead takes it over: the next frame of
/// the run it would render and where that is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Prime {
    pub course: Course,
    pub produced: u64,
}

/// What a block heard of the tracks ahead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    /// The window holds them (silence where there were none), of one live
    /// set (`Some(print)`) or none taken.
    Took(Option<u64>),
    /// What was rendered ahead is for somewhere else from this very block's
    /// start: nothing taken; a new run from here.
    Elsewhere,
}

/// The real-time side: the chunks handed over, the window a live block
/// reads, and where in the run it is.
pub struct Player {
    control: Arc<Control>,
    counters: Arc<Counters>,
    filled: rtrb::Consumer<Box<Chunk>>,
    spent: rtrb::Producer<Box<Chunk>>,
    /// Every chunk of this run handed over and not yet passed.
    #[expect(clippy::vec_box, reason = "the chunks come in and go back through the rings as boxes")]
    pending: Vec<Box<Chunk>>,
    window: Feed,
    generation: u64,
    /// Frames of the run played.
    at: u64,
    /// The block a run was started for (0: none running).
    block: usize,
    /// The newest edition, and up to which frame each edition is fresh
    /// (`valid[e % CUTS]`, for the [`CUTS`] newest).
    latest: u64,
    valid: [u64; CUTS],
    /// The edition the last frame played came from, and a switch from
    /// another under way.
    playing: Option<u64>,
    fade: Option<Fade>,
    fade_len: u64,
    prime: Option<Prime>,
    /// Each signal's last frame played, and frames of fade-in still owed
    /// after an underrun.
    tail: Tail,
    rising: u64,
    /// Frames of the run before which a chunk's place on the timeline
    /// isn't checked: a jump foreseen plays the old place up to where it
    /// is heard.
    lenient: u64,
    jump_pending: bool,
}

/// The two ends of the player's rings the render ahead holds: chunks to
/// hand over, and chunks given back to render into again.
pub struct Rings {
    pub filled: rtrb::Producer<Box<Chunk>>,
    pub spent: rtrb::Consumer<Box<Chunk>>,
}

impl Player {
    /// A player whose blocks are at most `frames` long, of a song of at
    /// most `tracks` tracks with at most `lanes` lanes, fading `fade_len`
    /// frames from one edition to the next; and the rings' other ends.
    #[must_use]
    pub fn new(control: Arc<Control>, counters: Arc<Counters>, frames: usize, fade_len: usize) -> (Player, Rings) {
        Player::sized(control, counters, frames, 0, 0, fade_len)
    }

    /// [`new`](Self::new), room made for `lanes` lanes and `tracks` tracks'
    /// meters in its window.
    #[must_use]
    pub fn sized(
        control: Arc<Control>,
        counters: Arc<Counters>,
        frames: usize,
        lanes: usize,
        tracks: usize,
        fade_len: usize,
    ) -> (Player, Rings) {
        let (filled_in, filled) = rtrb::RingBuffer::new(POOL);
        let (spent, spent_out) = rtrb::RingBuffer::new(POOL);
        let mut window = Feed::default();
        window.reset(0, 0, tracks);
        window.reserve(frames, lanes, tracks);
        let player = Player {
            control,
            counters,
            filled,
            spent,
            pending: Vec::with_capacity(POOL),
            window,
            generation: 0,
            at: 0,
            block: 0,
            latest: 0,
            valid: [u64::MAX; CUTS],
            playing: None,
            fade: None,
            fade_len: fade_len.max(1) as u64,
            prime: None,
            tail: Tail::with_room(lanes),
            rising: 0,
            lenient: 0,
            jump_pending: false,
        };
        (
            player,
            Rings {
                filled: filled_in,
                spent: spent_out,
            },
        )
    }

    /// The window the last block read.
    #[must_use]
    pub fn heard(&self) -> &Feed {
        &self.window
    }

    /// Frames of the run played.
    #[must_use]
    pub const fn played(&self) -> u64 {
        self.at
    }

    /// The rounds the render ahead's thread has gone, while it runs (none:
    /// it never started, or has stopped): what an offline wait on it
    /// measures its patience in.
    #[must_use]
    pub fn ahead_rounds(&self) -> Option<u64> {
        self.control
            .running
            .load(Ordering::Acquire)
            .then(|| self.control.rounds.load(Ordering::Acquire))
    }

    /// The run being played.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// A new run at `at`, `into_block` frames into a device block of
    /// `block`: the render ahead stops, and the run's start waits to be
    /// handed over ([`hand_over`](Self::hand_over)).
    pub fn begin_run(&mut self, at: f64, block: usize, into_block: usize) {
        self.recycle_all();
        self.generation = self.generation.wrapping_add(1);
        self.block = block;
        self.at = 0;
        self.playing = None;
        self.fade = None;
        self.rising = 0;
        self.lenient = 0;
        self.tail = Tail {
            master: [0.0; 2],
            lanes: std::mem::take(&mut self.tail.lanes),
        };
        self.tail.lanes.clear();
        self.prime = Some(Prime {
            course: Course { at, block, into_block },
            produced: 0,
        });
        self.control.played.store(0, Ordering::Relaxed);
        self.control.paused.store(true, Ordering::SeqCst);
        self.counters.restarts.fetch_add(1, Ordering::Relaxed);
    }

    /// The render ahead goes on from where the run's start left off.
    pub fn hand_over(&mut self) {
        let Some(prime) = self.prime.take() else { return };
        let c = &self.control;
        c.played.store(self.at, Ordering::Relaxed);
        c.restart_at.store(prime.course.at.to_bits(), Ordering::Relaxed);
        c.block.store(prime.course.block, Ordering::Relaxed);
        c.into_block.store(prime.course.into_block, Ordering::Relaxed);
        c.restart_frame.store(prime.produced, Ordering::Relaxed);
        c.restart_jumps.store(c.jumps.load(Ordering::Relaxed), Ordering::Relaxed);
        c.generation.store(self.generation, Ordering::Release);
        c.paused.store(false, Ordering::SeqCst);
        if let Some(worker) = c.worker.get() {
            worker.unpark();
        }
    }

    /// [`begin_run`](Self::begin_run) handed over at once: the render ahead
    /// renders the run from its first frame, and the first blocks find
    /// nothing until it has.
    pub fn restart(&mut self, at: f64, block: usize, into_block: usize) {
        self.begin_run(at, block, into_block);
        self.hand_over();
    }

    /// The block renders whole for now: the render ahead rests, and its run
    /// is over.
    pub fn pause(&mut self) {
        if self.block != 0 {
            self.block = 0;
            self.prime = None;
            self.control.paused.store(true, Ordering::SeqCst);
            self.recycle_all();
        }
    }

    /// A jump of the timeline foreseen in this run (a locate): from frame
    /// `frame` of the run the transport is at timeline position `to`, and
    /// what comes of it is heard from frame `heard` (the graph's latency
    /// on). The render ahead renders the new place from `frame` and hands
    /// it over from `heard` as a new edition; until then the block plays
    /// the old place, as everything delayed in the graph still does. Never
    /// waits. `false`: too late (`heard` already playing), nothing to
    /// render before it is heard (no latency: the caller runs whole through
    /// it instead), or no run.
    pub fn jump(&mut self, frame: u64, to: f64, heard: u64) -> bool {
        if self.block == 0 || self.prime.is_some() || heard <= self.at || frame >= heard {
            return false;
        }
        let c = &self.control;
        c.jump_frame.store(frame, Ordering::Relaxed);
        c.jump_to.store(to.to_bits(), Ordering::Relaxed);
        c.jump_heard.store(heard, Ordering::Relaxed);
        c.jumps.fetch_add(1, Ordering::Release);
        self.lenient = heard;
        true
    }

    /// The render ahead renders no more of this run, and what it handed
    /// over is kept to play: a block plays it to its end ([`covers`]),
    /// then renders whole from exactly there (Buffer Guard's switch: the
    /// processors ahead stopped on the frame the block takes them up).
    ///
    /// [`covers`]: Self::covers
    pub fn hold(&mut self) {
        self.control.paused.store(true, Ordering::SeqCst);
    }

    /// A device can reclaim an empty run without discarding any
    /// already-rendered samples. Leave partial blocks and the private
    /// fill of a pending locate to the normal window path.
    pub fn empty_at_playhead(&mut self) -> bool {
        self.take_handed();
        self.at >= self.lenient && !self.pending.iter().any(|chunk| chunk.end() > self.at)
    }

    /// Whether every frame of the next block of `frames` has been handed
    /// over, of any edition: what a held run still has to play. Real-time
    /// safe.
    pub fn covers(&mut self, frames: usize) -> bool {
        if self.block != frames {
            return false;
        }
        self.take_handed();
        self.learn_cuts();
        let end = self.at + frames as u64;
        let mut frame = self.at;
        while frame < end {
            let Some(pick) = self.pick(frame) else { return false };
            frame = pick.until.min(end).max(frame + 1);
        }
        true
    }

    fn give_back(&mut self, chunk: Box<Chunk>) {
        // Full only if the render ahead made more than POOL: dropped then
        // (off the real-time side's hands at the next hand-over).
        let _ = self.spent.push(chunk);
    }

    fn recycle_all(&mut self) {
        while let Some(chunk) = self.pending.pop() {
            self.give_back(chunk);
        }
    }

    /// The chunks handed over since the last block: this run's kept, any
    /// other's given back.
    fn take_handed(&mut self) {
        while let Ok(chunk) = self.filled.pop() {
            if chunk.generation == self.generation && self.pending.len() < POOL {
                self.pending.push(chunk);
            } else {
                self.give_back(chunk);
            }
        }
    }

    /// Frames of the run's start played whole (every track rendered by the
    /// block): the run goes on past them.
    pub fn skip_whole(&mut self, frames: usize, wrap: Option<Wrap>) {
        let end = self.at + frames as u64;
        if let Some(prime) = self.prime.as_mut()
            && prime.produced < end
        {
            prime.course = prime.course.skip((end - prime.produced) as usize, wrap);
            prime.produced = end;
        }
        self.at = end;
        self.control.played.store(end, Ordering::Relaxed);
    }

    /// The newest edition and how far each edition is fresh: up to the
    /// earliest cut of any edition after it.
    fn learn_cuts(&mut self) {
        // The worker publishes the cut before acknowledging the jump.
        // Read the acknowledgement first so a pick cannot see the new
        // acknowledgement with the old cut table halfway through a block.
        self.jump_pending =
            self.lenient > 0 && self.control.jumps_taken.load(Ordering::Acquire) != self.control.jumps.load(Ordering::Relaxed);
        let latest = self.control.edition.load(Ordering::Acquire);
        if latest == self.latest && latest != 0 {
            return;
        }
        self.latest = latest;
        let mut until = u64::MAX;
        let oldest = latest.saturating_sub(CUTS as u64 - 1);
        let mut e = latest;
        loop {
            self.valid[e as usize % CUTS] = until;
            if e == oldest {
                break;
            }
            until = until.min(self.control.cut_of(e));
            e -= 1;
        }
    }

    /// Up to which frame of the run `edition` is fresh.
    fn fresh_until(&self, edition: u64) -> u64 {
        if self.latest - edition.min(self.latest) >= CUTS as u64 {
            0
        } else {
            self.valid[edition as usize % CUTS]
        }
    }

    /// Where frame `frame` of the run is played from: the freshest chunk
    /// that has it fresh, or (the newer edition not here yet) the newest
    /// that has it at all; until the chunk ends, its edition goes stale or a
    /// fresher one starts.
    fn pick(&self, frame: u64) -> Option<Pick> {
        // A jump not yet taken in: nothing from where it is heard on is
        // the new place yet (the old place there would be wrong).
        if frame >= self.lenient && self.jump_pending {
            return None;
        }
        let mut fresh: Option<(u64, usize)> = None;
        let mut stale: Option<(u64, usize)> = None;
        for (slot, c) in self.pending.iter().enumerate() {
            if !c.covers(frame) {
                continue;
            }
            // An old edit can cover a late edit, but audio from before
            // a locate can never stand in for the new timeline.
            if self.lenient > 0 && frame >= self.lenient && self.fresh_until(c.edition) <= self.lenient {
                continue;
            }
            let best = if frame < self.fresh_until(c.edition) {
                &mut fresh
            } else {
                &mut stale
            };
            if best.is_none_or(|(e, _)| c.edition > e) {
                *best = Some((c.edition, slot));
            }
        }
        let ((edition, slot), is_stale) = match (fresh, stale) {
            (Some(f), _) => (f, false),
            (None, Some(s)) => (s, true),
            (None, None) => return None,
        };
        let mut until = self.pending[slot].end();
        // Even before the worker publishes the cut, a chunk spanning
        // the landing can vouch only for the frames on the old side.
        if frame < self.lenient {
            until = until.min(self.lenient);
        }
        if !is_stale {
            until = until.min(self.fresh_until(edition));
        }
        for c in &self.pending {
            if c.edition > edition && c.first > frame && c.first < until && c.first < self.fresh_until(c.edition) {
                until = c.first;
            }
        }
        Some(Pick {
            slot,
            until,
            stale: is_stale,
        })
    }

    /// Whether every frame of the next block of `frames` has been handed
    /// over fresh (of the newest edition that has it): what an engine that
    /// plays as fast as it can (offline) waits on before it plays a block,
    /// so it never runs ahead of an edit's new edition. Plays nothing.
    /// Real-time safe.
    pub fn ready(&mut self, frames: usize) -> bool {
        if self.block != frames {
            return false;
        }
        self.take_handed();
        self.learn_cuts();
        let end = self.at + frames as u64;
        let mut frame = self.at;
        while frame < end {
            let Some(pick) = self.pick(frame).filter(|pick| !pick.stale) else {
                return false;
            };
            frame = pick.until.min(end).max(frame + 1);
        }
        true
    }

    /// The feed for a live block of `frames` at timeline `start`, the
    /// transport looping over `wrap` if it does: the frames
    /// rendered ahead for it, freshest first, silence where there are none.
    pub fn window(&mut self, start: f64, frames: usize, wrap: Option<Wrap>) -> Heard {
        if self.block != frames {
            self.restart(start, frames, 0);
        }
        self.take_handed();
        self.learn_cuts();
        self.window.clear_window();
        let end = self.at + frames as u64;
        let mut frame = self.at;
        let mut print = None;
        while frame < end {
            let Some(pick) = self.pick(frame) else {
                // Even the first block is audible when the whole graph
                // has handed off to us. Count every missing block.
                self.counters.underruns.fetch_add(1, Ordering::Relaxed);
                if self.at >= STARTUP {
                    // Short: a quick fade to silence from where it was, and
                    // a fade back in when the render ahead catches up.
                    let gap = self.window.frames();
                    let short = frames.saturating_sub(gap);
                    self.window.append_silence(short);
                    self.window.ramp_out(gap, UNDERRUN_FADE, &self.tail);
                    self.rising = self.fade_len;
                }
                break;
            };
            let (into, its_start, its_print, edition) = {
                let c = &self.pending[pick.slot];
                let into = (frame - c.first) as usize;
                (into, c.start + into as f64, c.feed.print, c.edition)
            };
            let expected = Wrap::advanced(wrap, start, frame - self.at);
            let elsewhere = frame >= self.lenient && (its_start - expected).abs() >= SAME_FRAME;
            let other_set = print.is_some_and(|p| p != its_print);
            if elsewhere || other_set {
                // On another course (a locate, a loop not foreseen), or of
                // another live set from here on: a new run from here.
                if frame == self.at {
                    return Heard::Elsewhere;
                }
                let rest = (end - frame) as usize;
                self.begin_run(expected, frames, frames - rest);
                self.skip_whole(rest, None);
                return Heard::Took(self.finish(frames, print));
            }
            print = Some(its_print);
            let take = (pick.until.min(end) - frame) as usize;
            if pick.stale {
                self.counters.stale_frames.fetch_add(take as u64, Ordering::Relaxed);
            }
            // A jump's edition takes over on its heard frame unfaded: the
            // transport's declick is the fade there.
            if let Some(from) = self.playing.filter(|e| *e != edition)
                && frame != self.lenient
            {
                self.fade = Some(Fade { from, at: frame });
            }
            self.playing = Some(edition);
            let at = self.window.frames();
            self.window.append(&self.pending[pick.slot].feed, into, take);
            self.fade_in(frame, at, take);
            if self.rising > 0 {
                let (len, owed) = (self.fade_len, self.rising);
                let n = (take as u64).min(owed) as usize;
                self.window.scale(at, n, |k| (len - owed + k as u64 + 1) as f32 / (len + 1) as f32);
                self.rising -= n as u64;
            }
            frame += take as u64;
        }
        self.at = end;
        let took = self.finish(frames, print);
        self.window.tail_into(&mut self.tail);
        self.recycle_passed();
        Heard::Took(took)
    }

    /// The block's window padded to `frames` with silence, the frames
    /// played told to the render ahead.
    fn finish(&mut self, frames: usize, print: Option<u64>) -> Option<u64> {
        let short = frames.saturating_sub(self.window.frames());
        if short > 0 {
            self.window.append_silence(short);
        }
        self.window.print = print.unwrap_or(0);
        self.control.played.store(self.at, Ordering::Relaxed);
        print
    }

    /// Frames `frame..frame + frames` of the run, at `at` in the window,
    /// faded in over the edition a switch is from, while the switch lasts.
    fn fade_in(&mut self, frame: u64, at: usize, frames: usize) {
        let Some(fade) = self.fade else { return };
        let fade_end = fade.at + self.fade_len;
        let end = (frame + frames as u64).min(fade_end);
        let mut k = frame;
        while k < end {
            let Some(old) = self.pending.iter().find(|c| c.edition == fade.from && c.covers(k)) else {
                // Nothing of it rendered this far: the switch is a jump.
                break;
            };
            let n = (old.end().min(end) - k) as usize;
            let (len, began) = (self.fade_len as f32, fade.at);
            self.window
                .fade_from(at + (k - frame) as usize, &old.feed, (k - old.first) as usize, n, |j| {
                    ((k + j as u64 - began + 1) as f32 / (len + 1.0)).min(1.0)
                });
            k += n as u64;
        }
        if frame + frames as u64 >= fade_end {
            self.fade = None;
        }
    }

    /// The chunks no frame to come will be played from given back: those
    /// behind the playhead, and stale ones a fresher edition covers; never
    /// the edition playing or one a switch is fading from.
    fn recycle_passed(&mut self) {
        let mut slot = 0;
        while slot < self.pending.len() {
            let c = &self.pending[slot];
            let held = Some(c.edition) == self.playing || self.fade.is_some_and(|f| f.from == c.edition);
            let passed = c.end() <= self.at;
            let replaced = !held
                && c.first >= self.fresh_until(c.edition)
                && self
                    .pending
                    .iter()
                    .any(|o| o.edition > c.edition && o.covers(c.first) && c.first < self.fresh_until(o.edition));
            if passed || replaced {
                let chunk = self.pending.swap_remove(slot);
                self.give_back(chunk);
            } else {
                slot += 1;
            }
        }
    }
}
