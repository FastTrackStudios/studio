//! The render ahead's thread (old Studio's `ahead.rs` `Worker` at
//! `6985ad98f`): renders the tracks ahead into chunks up to its aim ahead
//! of the playhead, small chunks near the playhead and bigger once there is
//! slack, hands them to the [`Player`](crate::Player), takes back the ones
//! it gave back, follows each new run the player starts, and on an edit to
//! what it renders ([`Ahead::print`] moved) starts a new edition a guard
//! past the playhead and renders from there again. What renders is the
//! engine's ([`Ahead`]); everything else is here.

use std::{
    sync::{Arc, atomic::Ordering},
    thread::JoinHandle,
    time::{Duration, Instant},
};

use crate::{Aim, Chunk, Control, Counters, Course, Feed, POOL, Place, Rings, Wrap, chunk_size};

/// What renders the tracks ahead: the engine's part of the render ahead.
pub trait Ahead: Send {
    /// Take hold of what it renders, until [`handed_over`](Self::handed_over).
    /// `false`: it isn't the render ahead's now (the block has taken it
    /// back), so nothing is rendered and nothing handed over. While it's
    /// held the block can't start another run with it.
    fn begin(&mut self) -> bool {
        true
    }
    /// The tracks ahead over `frames` frames from timeline sample `at`, into
    /// `feed` (it resets it: the master, the live tracks' lanes, the
    /// meters).
    fn render(&mut self, at: f64, frames: usize, feed: &mut Feed);
    /// A print of what it renders: an edit to the tracks ahead (a fader, a
    /// parameter, an item) changes it.
    fn print(&mut self) -> u64;
    /// The loop the transport wraps at now, if it loops.
    fn wrap(&self) -> Option<Wrap>;
    /// The chunk last rendered has been handed over (or thrown away): what
    /// held anything for the render may let it go now, and not before, so
    /// whoever takes it back finds every chunk rendered already handed over.
    fn handed_over(&mut self) {}
}

/// How the render ahead runs (old `AheadPrefs`), in frames.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Prefs {
    /// How far ahead of the playhead to render at most.
    pub depth: usize,
    /// Playback reserve to keep while waiting for the next chunk.
    pub floor: usize,
    /// The biggest chunk it renders at once.
    pub chunk: usize,
    /// How far past the playhead an edit is heard from, beyond the block.
    pub guard: usize,
    /// How far ahead to render while edits come in.
    pub edit_depth: usize,
    /// How long after the last edit it goes back to its full depth.
    pub quiet: Duration,
}

impl Prefs {
    /// Leave room for one chunk to drain before a batch starts and one
    /// more to play while it renders. The target can also round down by
    /// up to a device block (at most a chunk for a batched refill).
    /// A 60 ms target alone leaves less than 40 ms when work begins
    /// with 1,024-frame batches at 48 kHz.
    /// A smaller user window always wins.
    pub(crate) fn aim(&self) -> Aim {
        Aim::new(self.floor.saturating_add(self.chunk.saturating_mul(3)), self.depth)
    }

    /// After falling behind, a one-block render can take longer than
    /// the very block it is trying to cover. Amortize the graph walk
    /// over a full batch. A normal start still hands over one block first.
    pub(crate) fn next_chunk(&self, ready: usize, block: usize, depth: usize, missed: bool) -> usize {
        if missed {
            let block = block.max(1);
            (self.chunk.min(depth) / block).max(1) * block
        } else {
            chunk_size(ready, block, self.chunk, depth)
        }
    }

    /// Once the window is comfortably filled, wait until a whole guard
    /// block fits. Topping it up at each wake would run the graph at the
    /// device's block size. A shallow window still takes what fits now.
    pub(crate) fn full(&self, buffered: usize, depth: usize, block: usize) -> bool {
        if buffered >= depth {
            return true;
        }
        let block = block.max(1);
        let batch = self.chunk / block * block;
        batch <= depth / 2 && depth - buffered < batch
    }

    /// Old Studio's defaults at `rate`: 200 ms deep (REAPER's), 60 ms
    /// floor, chunks of 1,024, a guard of 3 ms, 25 ms deep while editing,
    /// back after 300 ms quiet.
    #[must_use]
    pub fn at(rate: u32) -> Prefs {
        let ms = |ms: u32| (u64::from(ms) * u64::from(rate) / 1_000) as usize;
        Prefs {
            depth: ms(200),
            floor: ms(60),
            chunk: 1_024,
            guard: ms(3),
            edit_depth: ms(25),
            quiet: Duration::from_millis(300),
        }
    }
}

/// How long it rests when far enough ahead, or paused.
const REST: Duration = Duration::from_millis(1);

/// How often the aim is looked at.
const AIM_WINDOW: Duration = Duration::from_secs(1);

/// The render ahead's thread: stopped and joined when dropped.
pub struct AheadThread {
    control: Arc<Control>,
    thread: Option<JoinHandle<()>>,
}

impl AheadThread {
    /// Start rendering with `ahead` at `rate`, handing chunks through
    /// `rings`, told what to do by `control`, counting in `counters`. On the
    /// control side. `priority` runs first on the thread (the engine makes
    /// it real-time there).
    #[must_use]
    pub fn start(
        ahead: Box<dyn Ahead>,
        rings: Rings,
        control: Arc<Control>,
        counters: Arc<Counters>,
        prefs: Prefs,
        rate: u32,
        priority: Box<dyn FnOnce() + Send>,
    ) -> AheadThread {
        let worker = Worker {
            control: Arc::clone(&control),
            ahead,
            rings,
            counters,
            prefs,
            rate,
        };
        control.running.store(true, Ordering::Release);
        let thread = std::thread::Builder::new()
            .name("render ahead".into())
            .spawn(move || {
                let _running = Running(Arc::clone(&worker.control));
                priority();
                worker.run();
            })
            .expect("the render ahead's thread starts");
        AheadThread {
            control,
            thread: Some(thread),
        }
    }
}

impl AheadThread {
    /// Its thread, to wake (an edit: look now, not at the next rest's end).
    #[must_use]
    pub fn thread(&self) -> Option<std::thread::Thread> {
        self.thread.as_ref().map(|handle| handle.thread().clone())
    }
}

impl Drop for AheadThread {
    fn drop(&mut self) {
        self.control.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

/// Clears [`Control::running`] when the thread ends, by returning or by a
/// panic: a wait on it then ends too.
struct Running(Arc<Control>);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.running.store(false, Ordering::Release);
    }
}

struct Worker {
    control: Arc<Control>,
    ahead: Box<dyn Ahead>,
    rings: Rings,
    counters: Arc<Counters>,
    prefs: Prefs,
    rate: u32,
}

impl Worker {
    fn run(mut self) {
        let _ = self.control.worker.set(std::thread::current());
        let mut spare: Vec<Box<Chunk>> = Vec::new();
        let mut made = 0usize;
        let mut generation = u64::MAX;
        let mut place = Place::new(Course {
            at: 0.0,
            block: 1,
            into_block: 0,
        });
        let mut edition = self.control.edition.load(Ordering::Relaxed);
        let mut print: Option<u64> = None;
        let mut edited: Option<Instant> = None;
        let mut aim = self.prefs.aim();
        let mut filled = false;
        let mut jumps = self.control.jumps.load(Ordering::Acquire);
        // A jump foreseen not yet reached (frame, to, heard), and the frames
        // rendered of the new place before it is heard: rendered, not handed
        // over (the old edition is heard there).
        let mut jump: Option<(u64, f64, u64)> = None;
        let mut hidden_until = 0u64;
        let (mut window, mut window_frames, mut window_ns) = (Instant::now(), 0u64, 0u64);
        loop {
            self.control.rounds.fetch_add(1, Ordering::Release);
            if self.control.stop.load(Ordering::Acquire) {
                return;
            }
            while let Ok(chunk) = self.rings.spent.pop() {
                spare.push(chunk);
            }
            if self.control.paused.load(Ordering::SeqCst) {
                self.counters.fill_frames.store(0, Ordering::Relaxed);
                std::thread::park_timeout(REST);
                continue;
            }
            let now = self.control.generation.load(Ordering::Acquire);
            if now != generation {
                // A new run, from where the player says.
                generation = now;
                place = Place::new(Course {
                    at: f64::from_bits(self.control.restart_at.load(Ordering::Relaxed)),
                    block: self.control.block.load(Ordering::Relaxed).max(1),
                    into_block: self.control.into_block.load(Ordering::Relaxed),
                });
                place.produced = self.control.restart_frame.load(Ordering::Relaxed);
                aim.forget();
                filled = false;
                edition = self.control.edition.load(Ordering::Relaxed);
                print = Some(self.ahead.print());
                jumps = self.control.restart_jumps.load(Ordering::Relaxed);
                self.control.jumps_taken.store(jumps, Ordering::Release);
                jump = None;
                hidden_until = 0;
            }
            let now_jumps = self.control.jumps.load(Ordering::Acquire);
            if now_jumps != jumps {
                jumps = now_jumps;
                jump = Some((
                    self.control.jump_frame.load(Ordering::Relaxed),
                    f64::from_bits(self.control.jump_to.load(Ordering::Relaxed)),
                    self.control.jump_heard.load(Ordering::Relaxed),
                ));
            }
            let wrap = self.ahead.wrap();
            let played = self.control.played.load(Ordering::Relaxed);
            // Behind the playhead: on past what is played, but never past a
            // jump's new place before it is heard: those frames fill the
            // graph's delays with it (rendered, not heard).
            // A chunk ending exactly at the playhead is also expired.
            // At one period per round, asking for just one more block
            // would otherwise deliver expired audio indefinitely.
            let missed = played != 0 && place.produced >= hidden_until && place.produced <= played;
            if place.produced >= hidden_until {
                place.catch_up(played, wrap);
            }
            // The new course fills the compensation lines in private. The
            // old course must cover every frame until those lines play the
            // new place, even when the reserve is shorter than the delay.
            if let Some((frame, to, heard)) = jump
                && place.produced >= heard
            {
                place.jump(frame, to);
                edition += 1;
                self.control.cut(edition, heard);
                self.control.jumps_taken.store(jumps, Ordering::Release);
                hidden_until = heard;
                jump = None;
                self.counters.rewinds.fetch_add(1, Ordering::Relaxed);
            }

            // An edit to what is rendered ahead: what was rendered past the
            // guard is stale, a new edition from there.
            let fresh = self.ahead.print();
            if print.is_some_and(|was| was != fresh) {
                edited = Some(Instant::now());
                let cut = played + (place.course.block + self.prefs.guard) as u64;
                if cut < place.produced {
                    edition += 1;
                    self.control.cut(edition, cut);
                    place.rewind(cut, wrap);
                    self.counters.rewinds.fetch_add(1, Ordering::Relaxed);
                }
            }
            print = Some(fresh);

            if window.elapsed() >= AIM_WINDOW {
                let frames = self.counters.frames.load(Ordering::Relaxed);
                let ns = self.counters.render_ns.load(Ordering::Relaxed);
                let audio_ns = (frames - window_frames.min(frames)) as f64 * 1e9 / f64::from(self.rate.max(1));
                let load = if audio_ns > 0.0 {
                    (ns - window_ns.min(ns)) as f64 / audio_ns
                } else {
                    0.0
                };
                aim.settle(load);
                (window, window_frames, window_ns) = (Instant::now(), frames, ns);
            }
            let editing = edited.is_some_and(|at| at.elapsed() < self.prefs.quiet);
            let depth = if editing {
                self.prefs.edit_depth.min(aim.target)
            } else {
                aim.target
            };
            self.counters.depth_frames.store(depth as u64, Ordering::Relaxed);
            let ahead_by = place.produced.saturating_sub(played) as usize;
            filled |= ahead_by >= depth / 2;
            if filled && !editing {
                aim.saw(ahead_by);
            }
            self.counters.fill_frames.store(ahead_by as u64, Ordering::Relaxed);
            if self.prefs.full(ahead_by, depth, place.course.block) || self.rings.filled.is_full() {
                std::thread::park_timeout(REST);
                continue;
            }
            let Some(mut chunk) = spare.pop().or_else(|| {
                (made < POOL).then(|| {
                    made += 1;
                    Box::<Chunk>::default()
                })
            }) else {
                std::thread::park_timeout(REST);
                continue;
            };
            // Small chunks while little is ready (the frames nearest the
            // playhead first), big ones once there is slack.
            let mut want = self.prefs.next_chunk(ahead_by, place.course.block, depth, missed);
            // End both courses on the frame the new place is heard.
            for edge in [jump.map(|(_, _, heard)| heard), Some(hidden_until)].into_iter().flatten() {
                if edge > place.produced {
                    want = want.min((edge - place.produced) as usize);
                }
            }
            let (frames, next) = place.course.next(want, wrap);
            // The block may have taken the steps back since this round
            // began. Then there is nothing to render, and an empty chunk
            // handed over would be played: the tracks ahead silent for it,
            // and a block behind the rest from there.
            if !self.ahead.begin() {
                spare.push(chunk);
                std::thread::park_timeout(REST);
                continue;
            }
            // Or taken them back, and handed them over again for another
            // run: rendered at this one's place, they would be somewhere
            // else when the new run renders. From here none can start.
            if self.control.paused.load(Ordering::SeqCst) || self.control.generation.load(Ordering::Acquire) != generation {
                spare.push(chunk);
                self.ahead.handed_over();
                continue;
            }
            let started = Instant::now();
            self.ahead.render(place.course.at, frames, &mut chunk.feed);
            self.counters
                .render_ns
                .fetch_add(u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX), Ordering::Relaxed);
            self.counters.frames.fetch_add(frames as u64, Ordering::Relaxed);
            if self.control.generation.load(Ordering::Acquire) != generation {
                spare.push(chunk);
                self.ahead.handed_over();
                continue;
            }
            if place.produced + frames as u64 <= hidden_until {
                // The new place before it is heard: rendered (the graph's
                // delays fill with it), not handed over.
                place.advance(frames, next);
                spare.push(chunk);
                self.ahead.handed_over();
                continue;
            }
            chunk.generation = generation;
            chunk.edition = edition;
            chunk.first = place.produced;
            chunk.start = place.course.at;
            chunk.frames = frames;
            if let Err(rtrb::PushError::Full(chunk)) = self.rings.filled.push(chunk) {
                spare.push(chunk);
                self.ahead.handed_over();
                continue;
            }
            place.advance(frames, next);
            self.ahead.handed_over();
        }
    }
}
