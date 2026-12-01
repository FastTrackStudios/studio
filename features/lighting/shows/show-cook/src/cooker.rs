//! The cook: one thread per player that turns what's playing into
//! [`Cooked`] chunks, **the playhead's first**, and publishes each version
//! as it goes, off the audio thread and without anyone waiting on it.
//!
//! On an edit ([`Cooker::cook`]): the two chunks from the playhead on are
//! cooked and published at once (a cue near the playhead is on the lights
//! as soon as they are), then every chunk after them, then the ones before,
//! published every [`PUBLISH_EVERY`] of cooking and at the end. Chunks not
//! recooked yet are the last version's, so the far parts of the show play
//! as they were until their turn comes. A newer edit stops the cook between
//! two frames and starts over from the newest playhead.
//!
//! A source with state (a cue list: tracking, fades) is played from the
//! start of the timeline, unencoded up to the playhead (a fraction of the
//! cost of cooking a frame); a stateless one (lighting items) cooks any
//! frame on its own.
//!
//! Publishing hands the version to the real-time side through `publish`;
//! when that's busy (too many versions not yet given back) the cook keeps
//! the newest and tries again, cooking on in between.

use std::{
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use dmx_encode::Universes;
use time::SampleRate;

use crate::cooked::{CHUNK, Cooked};
use crate::schedule::Builder;

/// How often a cook in progress publishes what it has.
pub const PUBLISH_EVERY: Duration = Duration::from_millis(100);

/// Plays one frame after another: `frame(k, encode)` with `k` rising, the
/// frame's bytes when `encode`.
pub type Play<'a> = Box<dyn FnMut(u64, bool) -> Option<Universes> + Send + 'a>;

/// What can be cooked.
pub trait Source: Send + Sync + 'static {
    fn rate(&self) -> SampleRate;
    /// DMX frames a second.
    fn hz(&self) -> u32;
    /// The universes it drives.
    fn universes(&self) -> Vec<u16>;
    /// How many frames to cook, from the start of the timeline.
    fn frames(&self) -> u64;
    /// Whether a frame can be cooked without playing the ones before it.
    fn stateless(&self) -> bool;
    /// A player from the start of the timeline.
    fn play(&self) -> Play<'_>;
    /// The hand take it cooks, if it's one.
    fn take(&self) -> u64 {
        0
    }
}

/// Hands a version to the real-time side, or gives it back when busy.
pub type Publish = Box<dyn FnMut(Box<Cooked>) -> Result<(), Box<Cooked>> + Send>;

struct Job {
    generation: u64,
    source: Arc<dyn Source>,
    /// The frame under the playhead when it was asked for.
    playhead: u64,
    asked: Instant,
}

#[derive(Default)]
struct State {
    job: Option<Job>,
    /// The newest edit asked for, and the newest cooked whole and published.
    requested: u64,
    finished: u64,
    /// The newest version built (published or waiting to be).
    last: Cooked,
    /// How long the newest edit took to reach the real-time side (its
    /// first publish), and to be cooked whole.
    first_published: Option<Duration>,
    whole: Option<Duration>,
    stop: bool,
}

struct Shared {
    state: Mutex<State>,
    wake: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The cook thread of one player. Stops when dropped.
pub struct Cooker {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Cooker {
    /// A cook thread publishing through `publish`.
    #[must_use]
    pub fn start(publish: Publish) -> Cooker {
        let shared = Arc::new(Shared {
            state: Mutex::new(State::default()),
            wake: Condvar::new(),
        });
        let thread = {
            let shared = shared.clone();
            thread::Builder::new().name("show cook".into()).spawn(move || cook_thread(&shared, publish)).ok()
        };
        Cooker { shared, thread }
    }

    /// Cook `source`, the chunks from frame `playhead` first. Returns the
    /// edit's number. Never waits for a cook in progress.
    pub fn cook(&self, source: Arc<dyn Source>, playhead: u64) -> u64 {
        let mut state = self.shared.lock();
        state.requested += 1;
        let generation = state.requested;
        state.job = Some(Job {
            generation,
            source,
            playhead,
            asked: Instant::now(),
        });
        state.first_published = None;
        state.whole = None;
        self.shared.wake.notify_all();
        generation
    }

    /// Block until the newest edit is cooked whole and handed over, for at
    /// most `within`. `false` if it wasn't by then. For tests and for
    /// whoever must know the show is complete (an offline render).
    #[must_use]
    pub fn wait(&self, within: Duration) -> bool {
        let deadline = Instant::now() + within;
        let mut state = self.shared.lock();
        while state.finished < state.requested {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            state = self.shared.wake.wait_timeout(state, left).unwrap_or_else(PoisonError::into_inner).0;
        }
        true
    }

    /// Stop any cook in progress and forget it: nothing more is published
    /// until the next [`cook`](Self::cook).
    pub fn cancel(&self) {
        let mut state = self.shared.lock();
        state.requested += 1;
        state.finished = state.requested;
        state.job = None;
        self.shared.wake.notify_all();
    }

    /// How long the newest edit took to reach the real-time side, and to be
    /// cooked whole, once each has happened.
    #[must_use]
    pub fn timings(&self) -> (Option<Duration>, Option<Duration>) {
        let state = self.shared.lock();
        (state.first_published, state.whole)
    }
}

impl Drop for Cooker {
    fn drop(&mut self) {
        self.shared.lock().stop = true;
        self.shared.wake.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The versions waiting to go, and how they go.
struct Out {
    publish: Publish,
    pending: Option<Box<Cooked>>,
}

impl Out {
    /// Try to hand over what's waiting; whether nothing is left waiting.
    fn flush(&mut self) -> bool {
        if let Some(cooked) = self.pending.take()
            && let Err(back) = (self.publish)(cooked)
        {
            self.pending = Some(back);
        }
        self.pending.is_none()
    }
}

fn cook_thread(shared: &Shared, publish: Publish) {
    let mut out = Out { publish, pending: None };
    loop {
        let (job, base) = {
            let mut state = shared.lock();
            loop {
                if state.stop {
                    return;
                }
                if let Some(job) = state.job.take() {
                    break (job, state.last.clone());
                }
                // Nothing to cook: hand over what's waiting, if anything.
                if !out.flush() {
                    state = shared.wake.wait_timeout(state, Duration::from_millis(1)).unwrap_or_else(PoisonError::into_inner).0;
                    continue;
                }
                state = shared.wake.wait(state).unwrap_or_else(PoisonError::into_inner);
            }
        };
        let started = job.asked;
        let done = cook(shared, &job, &base, &mut out, started);
        // Hand over the last of it, unless a newer edit came.
        loop {
            if out.flush() {
                break;
            }
            let state = shared.lock();
            if state.stop || state.requested != job.generation {
                break;
            }
            drop(shared.wake.wait_timeout(state, Duration::from_millis(1)));
        }
        let mut state = shared.lock();
        if done && out.pending.is_none() && state.requested == job.generation {
            state.finished = job.generation;
            state.whole = Some(started.elapsed());
            shared.wake.notify_all();
        }
    }
}

/// Cook `job` over `base`. `false` when a newer edit stopped it.
fn cook(shared: &Shared, job: &Job, base: &Cooked, out: &mut Out, started: Instant) -> bool {
    let source = &*job.source;
    let (rate, hz, universes) = (source.rate().hz(), source.hz(), source.universes());
    // A new hand take shares nothing with the last.
    let mut cooked = Cooked::empty(rate, hz, universes.clone(), source.frames(), job.generation);
    cooked.take = source.take();
    if base.take == cooked.take {
        cooked = Cooked::after(base, rate, hz, universes.clone(), source.frames(), job.generation);
        cooked.take = source.take();
    }
    let count = u64::try_from(cooked.chunks.len()).unwrap_or(0);
    if count == 0 {
        publish(shared, out, &cooked, started);
        return true;
    }
    let first = (job.playhead / CHUNK).min(count - 1);
    let newer = || shared.lock().requested != job.generation;
    let mut last_publish = Instant::now();
    // From the playhead's chunk to the end, then from the start up to it.
    for (from, until) in [(first, count), (0, first)] {
        if from >= until {
            continue;
        }
        let mut play = source.play();
        let mut k = 0;
        if !source.stateless() {
            while k < from * CHUNK {
                if k % 256 == 0 && newer() {
                    return false;
                }
                play(k, false);
                k += 1;
            }
        }
        for c in from..until {
            let mut builder = Builder::new(&universes, c * CHUNK, rate, hz);
            for frame in c * CHUNK..(c + 1) * CHUNK {
                if newer() {
                    return false;
                }
                let state = play(frame, true).unwrap_or_default();
                builder.push(&state);
            }
            if let Some(slot) = cooked.chunks.get_mut(usize::try_from(c).unwrap_or(usize::MAX)) {
                *slot = Some(Arc::new(builder.finish()));
            }
            // The playhead's two chunks go at once; the rest every so often.
            if c == (first + 1).min(count - 1) && from == first || last_publish.elapsed() >= PUBLISH_EVERY {
                publish(shared, out, &cooked, started);
                last_publish = Instant::now();
            }
        }
    }
    publish(shared, out, &cooked, started);
    true
}

/// Make `cooked` the newest version and try to hand it over.
fn publish(shared: &Shared, out: &mut Out, cooked: &Cooked, started: Instant) {
    shared.lock().last = cooked.clone();
    out.pending = Some(Box::new(cooked.clone()));
    if out.flush() {
        let mut state = shared.lock();
        if state.first_published.is_none() && state.requested == cooked.generation {
            state.first_published = Some(started.elapsed());
        }
    }
}
