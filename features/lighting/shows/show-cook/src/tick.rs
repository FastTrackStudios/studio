//! Where live frames are evaluated, and how each reaches the wire on its
//! exact sample.
//!
//! Three parts, joined by preallocated lock-free queues (`rtrb`):
//!
//! - [`Control`] (the control side): builds what plays ([`Evaluate`]: the
//!   cue list's [`Lights`](crate::live::Lights), a track's
//!   [`ItemLights`](crate::live_items::ItemLights)) whenever the show
//!   changes and hands it over; takes hand commands; frees what comes back.
//! - [`Tick`] (the lighting tick): owns what plays and evaluates each DMX
//!   frame when it's about to be due, by the **audio clock**: the processor
//!   says, every block, where the playhead is and on which engine sample
//!   ([`Where`]); the tick works out the frames that start in the next
//!   stretch of the timeline (a block and two DMX frames ahead), each
//!   stamped with its timeline frame and the engine sample it's due on.
//!   It runs on a thread of its own ([`spawn`]), or, for an offline
//!   render, inside the processor before it reads ([`Stamp::block`] with
//!   the tick), or by hand in a test: the same code each way.
//! - [`Stamp`] (in the processor): follows the transport and, on every
//!   sample a DMX frame starts on, writes that frame's changes against what
//!   it last sent, as `dmx` events at that offset. It reads only frames the
//!   tick has already evaluated: a frame isn't ready when it's due (a
//!   jump, the tick behind) is counted and sent at the next point it is.
//!
//! Nothing here allocates, frees, locks or waits once made: frames are a
//! fixed pool of boxes going round, versions and hand takes come back on a
//! queue to be freed where they were made.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread::{JoinHandle, Thread};
use std::time::Duration;

use dmx::DmxEvent;
use dmx_encode::CHANNELS;
use light_safety_engine::SafetyReading;
use processor::Events;
use rtrb::{Consumer, Producer, RingBuffer};
use time::Block;
use transport::{Follow, TimelineEvent};

use crate::live::{Frame, UNIVERSES};

/// What plays, as the tick evaluates it.
pub trait Evaluate: Send + 'static {
    /// A hand take, made on the control side and swapped in.
    type Hand: Send + 'static;
    /// Work out timeline frame `k`, `wall_dt` seconds of the engine's
    /// clock after the frame evaluated before. Allocates nothing.
    fn evaluate(&mut self, k: u64, wall_dt: f32) -> &Frame;
    /// The next frame evaluated shows engine sample `shows`: those evaluated
    /// before that show it or later were dropped, never shown. What remembers
    /// what was sent (the safety stage) takes them back. Allocates nothing.
    fn showing(&mut self, _shows: u64) {}
    /// Carry what plays on (a hand take, hits ringing, where it was) from
    /// `older`, which this replaces. Allocates nothing.
    fn carry_from(&mut self, older: &mut Self);
    /// Swap in `hand`; the one it replaces comes back in it.
    fn take_hand(&mut self, hand: &mut Self::Hand);
    /// `older` took a hand while this waited to land ([`Control::land_at`]):
    /// that one is the newest. Allocates nothing.
    fn keep_hand(&mut self, _older: &mut Self) {}
    /// A hand has what plays held still (the lights by hand).
    fn holds_still(&self) -> bool {
        false
    }
    /// A hand take plays, or a head is still turning: frames are due on the
    /// engine's clock even with the transport stopped (its fades run).
    fn hand_on(&self) -> bool {
        false
    }
    /// A new hand take was swapped in and hasn't been evaluated yet: its
    /// wall time starts at the next frame.
    fn hand_starts(&self) -> bool {
        false
    }
    /// The hand take's clock, in seconds.
    fn hand_clock(&self) -> f32 {
        0.0
    }
    /// The engine's sample rate and the DMX frames a second it plays at.
    fn rate_hz(&self) -> (u32, u32);
    /// What the safety stage did to the frame evaluated last.
    fn safety(&self) -> SafetyReading {
        SafetyReading::default()
    }
    /// The lighting outlet holds the frame of a stop, whatever is worked out
    /// here, until [`release`](Self::release): the one evaluated `ago` frames
    /// before the last (`None`: not known). A head with movement limits stays
    /// where it is there, to go on from it. Allocates nothing.
    fn hold(&mut self, _ago: Option<usize>) {}
    /// The outlet shows what's worked out again.
    fn release(&mut self) {}
    /// It sends nothing at all (a lighting track whose items another
    /// track's player plays): what was sent stays as it was.
    fn silent(&self) -> bool {
        false
    }
}

/// Where the playhead is, as a block found it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Where {
    /// The engine sample the run starts on.
    pub clock: u64,
    /// The timeline sample under it.
    pub position: i64,
    pub playing: bool,
    pub frames: u32,
    /// The lighting outlet holds the frame of a stop (`dmx-outlet`'s
    /// on-stop): which it was, by [`Stamped::nth`] (0: none was shown yet).
    pub held: Option<u64>,
    /// The timeline samples playback goes round, its end the one it goes
    /// back before.
    pub looping: Option<(i64, i64)>,
}

/// One evaluated frame, on its way to the processor.
pub struct Stamped {
    /// The timeline frame.
    pub k: u64,
    /// The engine sample it's due on.
    pub due: u64,
    /// Which evaluation: a jump, an edit or a hand command starts a new
    /// one, and the processor drops frames of an older one.
    pub epoch: u64,
    /// The how manieth evaluated, ever, from 1.
    pub nth: u64,
    pub hand: bool,
    pub silent: bool,
    /// DMX frames a second.
    pub hz: u32,
    pub frame: Frame,
}

/// How many frames go round: the most out at once.
pub const POOL: usize = 16;
/// How many versions (and hand takes) may wait to be taken.
pub const VERSIONS: usize = 16;

/// What the safety stage held, a [`SafetyReading`]'s counts: in the frame
/// evaluated last, and every frame's added up.
#[derive(Default)]
struct SafetyHeld {
    now: [AtomicU32; 5],
    ever: [AtomicU64; 5],
    /// Frames with a strobe slowed, ever, and the speed the last had.
    slowed: AtomicU64,
    slowed_to: AtomicU32,
}

/// The fixtures the safety stage held, a frame at a time, ever: a
/// [`SafetyReading`]'s counts, every frame's.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SafetyTotals {
    pub strobe_limited: u64,
    pub clamped: u64,
    pub stopped: u64,
    pub darkened: u64,
    pub lit: u64,
    /// Frames with a strobe slowed to a ceiling, ever (the same in both).
    pub slowed: u64,
    /// Flashes a second the last such frame slowed it to; 0: held open.
    pub slowed_to: u32,
}

impl SafetyHeld {
    fn add(&self, reading: SafetyReading) {
        if let Some(hz) = reading.slowed_to {
            self.slowed_to.store(hz, Ordering::Relaxed);
            self.slowed.fetch_add(1, Ordering::Relaxed);
        }
        let counts = [
            reading.strobe_limited,
            reading.clamped,
            reading.stopped,
            reading.darkened,
            reading.lit,
        ];
        for ((now, ever), count) in self.now.iter().zip(&self.ever).zip(counts) {
            now.store(count, Ordering::Relaxed);
            ever.fetch_add(u64::from(count), Ordering::Relaxed);
        }
    }

    fn read(&self) -> (SafetyTotals, SafetyTotals) {
        let totals = |[strobe_limited, clamped, stopped, darkened, lit]: [u64; 5]| SafetyTotals {
            strobe_limited,
            clamped,
            stopped,
            darkened,
            lit,
            slowed: self.slowed.load(Ordering::Relaxed),
            slowed_to: self.slowed_to.load(Ordering::Relaxed),
        };
        (
            totals(self.now.each_ref().map(|n| u64::from(n.load(Ordering::Relaxed)))),
            totals(self.ever.each_ref().map(|n| n.load(Ordering::Relaxed))),
        )
    }
}

/// What the three parts read of each other, for measuring.
#[derive(Default)]
pub struct Shared {
    /// The timeline frame last shown.
    pub shown: AtomicU64,
    /// Frames evaluated, ever.
    pub evaluated: AtomicU64,
    /// Versions the tick has taken, ever.
    pub taken: AtomicU64,
    /// Frames not ready when due (sent at the next point they were).
    pub missed: AtomicU64,
    /// Events that found no room in a block (sent a block late).
    pub dropped: AtomicU64,
    /// The hand take's clock, as `f32` bits.
    pub hand_clock: AtomicU32,
    /// The tick ran out of frames to evaluate into (the processor isn't
    /// running): it waits.
    pub starved: AtomicU64,
    /// The engine sample new versions wait for ([`Control::land_at`]).
    land: AtomicU64,
    safety: SafetyHeld,
}

/// What comes back to the control side to be freed.
pub enum Garbage<E: Evaluate> {
    Version(Box<E>),
    Hand(Box<E::Hand>),
}

/// The control side's end.
pub struct Control<E: Evaluate> {
    versions: Producer<Box<E>>,
    hands: Producer<Box<E::Hand>>,
    garbage: Consumer<Garbage<E>>,
    shared: Arc<Shared>,
    waker: Arc<OnceLock<Thread>>,
}

/// The lighting tick: owns what plays, evaluates frames as they come due.
pub struct Tick<E: Evaluate> {
    lights: Option<Box<E>>,
    versions: Consumer<Box<E>>,
    hands: Consumer<Box<E::Hand>>,
    garbage: Producer<Garbage<E>>,
    wheres: Consumer<Where>,
    frames: Producer<Box<Stamped>>,
    free: Consumer<Box<Stamped>>,
    shared: Arc<Shared>,
    waker: Arc<OnceLock<Thread>>,
    rate: u32,
    hz: u32,
    /// The newest place the processor reported.
    at: Option<Where>,
    /// Playing on: the next timeline frame to evaluate.
    next: Option<u64>,
    /// The engine sample of the latest frame evaluated (what the hand's
    /// wall time runs on), and that frame.
    last_due: Option<u64>,
    last_k: Option<u64>,
    /// The engine sample the latest frame shows (the last of its span):
    /// the hand's wall time.
    last_shows: Option<u64>,
    epoch: u64,
    /// Frames evaluated, ever.
    nth: u64,
    /// The frame of a stop the outlet holds ([`Where::held`]).
    held: Option<u64>,
    /// Something changed since the frames ahead were evaluated.
    dirty: bool,
    /// The newest version waiting to land, and whether what plays took a
    /// hand meanwhile.
    coming: Option<Box<E>>,
    hand_since: bool,
}

/// The processor's end: places evaluated frames on their samples.
pub struct Stamp {
    wheres: Producer<Where>,
    frames: Consumer<Box<Stamped>>,
    free: Producer<Box<Stamped>>,
    ready: [Option<Box<Stamped>>; POOL],
    epoch: u64,
    /// What was last sent, per slot, and which universe each slot is.
    numbers: [u16; UNIVERSES],
    /// `None`: nobody knows (another track's lights had the universe).
    sent: Box<[[Option<u8>; CHANNELS]; UNIVERSES]>,
    /// The engine sample the next block starts at, when it's the one after.
    next_block: Option<u64>,
    follow: Follow,
    /// The frame last shown, its due sample, and whether a hand take
    /// played in it.
    shown: Option<(u64, u64)>,
    /// Which that was ([`Stamped::nth`]).
    shown_nth: u64,
    /// The transport played on the last block that said, and the frame it
    /// stopped on, while it stays stopped: as the lighting outlet has them.
    was_playing: bool,
    held: Option<u64>,
    hand: bool,
    /// The frame counted as missed, so it's counted once.
    missing: Option<u64>,
    shared: Arc<Shared>,
    rate: u32,
    hz: u32,
}

/// A tick the processor can run inline (an offline render).
pub trait Step: Send {
    /// Take what's new and evaluate what's due; `false` when there was
    /// nothing to do.
    fn step(&mut self) -> bool;
}

/// The three parts, for frames at `hz` a second on an engine running at
/// `rate`.
#[must_use]
pub fn link<E: Evaluate>(rate: u32, hz: u32) -> (Control<E>, Tick<E>, Stamp) {
    let (versions, versions_rx) = RingBuffer::new(VERSIONS);
    let (hands, hands_rx) = RingBuffer::new(VERSIONS);
    let (garbage_tx, garbage) = RingBuffer::new(2 * VERSIONS + 2);
    let (wheres, wheres_rx) = RingBuffer::new(256);
    let (frames_tx, frames) = RingBuffer::new(POOL);
    let (mut free, free_rx) = RingBuffer::new(POOL);
    for _ in 0..POOL {
        let _ = free.push(Box::new(Stamped {
            k: 0,
            due: 0,
            epoch: 0,
            nth: 0,
            hand: false,
            silent: false,
            hz: hz.max(1),
            frame: Frame::new(&[]),
        }));
    }
    let shared = Arc::new(Shared::default());
    let waker = Arc::new(OnceLock::new());
    let control = Control {
        versions,
        hands,
        garbage,
        shared: shared.clone(),
        waker: waker.clone(),
    };
    let tick = Tick {
        lights: None,
        versions: versions_rx,
        hands: hands_rx,
        garbage: garbage_tx,
        wheres: wheres_rx,
        frames: frames_tx,
        free: free_rx,
        shared: shared.clone(),
        waker,
        rate: rate.max(1),
        hz: hz.max(1),
        at: None,
        next: None,
        last_due: None,
        last_k: None,
        last_shows: None,
        epoch: 0,
        nth: 0,
        held: None,
        dirty: false,
        coming: None,
        hand_since: false,
    };
    let stamp = Stamp {
        wheres,
        frames,
        free,
        ready: Default::default(),
        epoch: 0,
        numbers: [0; UNIVERSES],
        sent: Box::new([[None; CHANNELS]; UNIVERSES]),
        next_block: None,
        follow: Follow::default(),
        shown: None,
        shown_nth: 0,
        was_playing: false,
        held: None,
        hand: false,
        missing: None,
        shared,
        rate: rate.max(1),
        hz: hz.max(1),
    };
    (control, tick, stamp)
}

/// The timeline frame whose span holds timeline sample `position` (frame
/// 0 before the start).
#[must_use]
pub fn frame_at(position: i64, rate: u32, hz: u32) -> u64 {
    let position = u128::try_from(position.max(0)).unwrap_or(0);
    u64::try_from(position * u128::from(hz) / u128::from(rate.max(1))).unwrap_or(u64::MAX)
}

impl<E: Evaluate> Control<E> {
    /// Hand over a new version of what plays: the tick takes it before the
    /// next frame it evaluates. Frees what came back first.
    ///
    /// # Errors
    /// `lights` itself, when [`VERSIONS`] versions are still waiting (the
    /// tick isn't running).
    pub fn publish(&mut self, lights: E) -> Result<(), E> {
        self.collect();
        self.versions.push(Box::new(lights)).map_err(|rtrb::PushError::Full(back)| *back)?;
        if let Some(thread) = self.waker.get() {
            thread.unpark();
        }
        Ok(())
    }

    /// Hand over a hand take (as [`publish`](Self::publish)).
    ///
    /// # Errors
    /// `hand` itself, when too many are still waiting.
    pub fn publish_hand(&mut self, hand: E::Hand) -> Result<(), E::Hand> {
        self.collect();
        self.hands.push(Box::new(hand)).map_err(|rtrb::PushError::Full(back)| *back)?;
        if let Some(thread) = self.waker.get() {
            thread.unpark();
        }
        Ok(())
    }

    /// Versions published from now on play from engine sample `frame` (0: at
    /// once): another song's come in with its first frame, not as soon as
    /// they're built, with the song before still playing. Hands play at once
    /// all the same.
    pub fn land_at(&self, frame: u64) {
        self.shared.land.store(frame, Ordering::Release);
    }

    /// Free what came back.
    pub fn collect(&mut self) {
        while let Ok(garbage) = self.garbage.pop() {
            drop(garbage);
        }
    }

    /// Versions handed over and not taken yet.
    #[must_use]
    pub fn waiting(&self) -> usize {
        VERSIONS - self.versions.slots()
    }

    #[must_use]
    pub fn shared(&self) -> &Shared {
        &self.shared
    }

    /// The fixtures the safety stage held: in the frame evaluated last, and
    /// a frame at a time, ever.
    #[must_use]
    pub fn safety(&self) -> (SafetyTotals, SafetyTotals) {
        self.shared.safety.read()
    }

    /// The timeline frame last shown.
    #[must_use]
    pub fn shown(&self) -> u64 {
        self.shared.shown.load(Ordering::Relaxed)
    }

    /// The hand take's clock as the tick last left it, in seconds.
    #[must_use]
    pub fn hand_clock(&self) -> f32 {
        f32::from_bits(self.shared.hand_clock.load(Ordering::Relaxed))
    }
}

impl<E: Evaluate> Tick<E> {
    /// What plays now, if anything.
    #[must_use]
    pub fn lights(&self) -> Option<&E> {
        self.lights.as_deref()
    }

    /// Take new versions and hand takes, read where the playhead is, and
    /// evaluate every frame that comes due before the processor's next
    /// stretch ends. `false` when there was nothing to do.
    pub fn step(&mut self) -> bool {
        let mut worked = self.take();
        if let Some(lights) = self.lights.as_ref() {
            let (rate, hz) = lights.rate_hz();
            (self.rate, self.hz) = (rate.max(1), hz.max(1));
        }
        let mut jumped = false;
        while let Ok(at) = self.wheres.pop() {
            // Played on, or stood still: the frames ahead still hold.
            let follows = self.at.is_some_and(|before| match (before.playing, at.playing) {
                (true, true) => before.position + i64::from(before.frames) == at.position,
                (false, false) => before.position == at.position,
                _ => false,
            });
            jumped |= !follows;
            self.at = Some(at);
            self.follow_outlet(at.held);
            worked = true;
        }
        // What waited to land does with this block.
        if self.coming.is_some() {
            worked |= self.take();
        }
        let (Some(at), Some(_)) = (self.at, self.lights.as_ref()) else {
            return worked;
        };
        // A jump or a change: a new evaluation from the playhead, and the
        // frames ahead of the old one dropped.
        let fresh = jumped || std::mem::take(&mut self.dirty);
        if fresh {
            self.next = None;
            self.epoch += 1;
            // The frames ahead are dropped: evaluated again from here.
            self.last_due = None;
        }
        let spf = u64::from(self.rate).div_ceil(u64::from(self.hz));
        let lead = u64::from(at.frames).max(spf) + spf;
        let first = frame_at(at.position, self.rate, self.hz);
        if at.playing {
            let horizon = at
                .position
                .saturating_add(i64::from(at.frames))
                .saturating_add(i64::try_from(lead).unwrap_or(i64::MAX));
            let mut k = self.next.unwrap_or(first).max(first);
            loop {
                let start = i64::try_from(show_player::frame_start(k, self.rate, self.hz)).unwrap_or(i64::MAX);
                if start >= horizon {
                    break;
                }
                let due = at.clock + u64::try_from(start - at.position).unwrap_or(0);
                let end = i64::try_from(show_player::frame_start(k + 1, self.rate, self.hz)).unwrap_or(i64::MAX) - 1;
                // It would show what's past the loop, which isn't played: the
                // one before stays till it goes round. (A loop inside one
                // frame has no other to show.)
                if at.looping.is_some_and(|(from, until)| start > from && end >= until) {
                    break;
                }
                let shows = at.clock + u64::try_from(end - at.position).unwrap_or(0);
                if !self.evaluate(k, due, shows) {
                    break;
                }
                worked = true;
                k += 1;
            }
            self.next = Some(k);
            return worked;
        }
        self.next = None;
        let hand = self.lights.as_ref().is_some_and(|lights| lights.hand_on());
        if fresh || self.last_k != Some(first) {
            worked |= self.evaluate(first, at.clock, at.clock);
        }
        if hand {
            // The engine clock's frames, the transport stopped: the hand's
            // fades run on them, from the first not evaluated yet that
            // starts at or after the run (the past is past).
            let end = at.clock + u64::from(at.frames) + lead;
            let after =
                |sample: u64| u64::try_from((u128::from(sample) * u128::from(self.hz)).div_ceil(u128::from(self.rate))).unwrap_or(u64::MAX);
            let mut j = after(at.clock).max(self.last_due.map_or(0, |last| after(last + 1)));
            loop {
                let due = show_player::frame_start(j, self.rate, self.hz);
                let shows = show_player::frame_start(j + 1, self.rate, self.hz) - 1;
                if due >= end || !self.evaluate(first, due, shows) {
                    break;
                }
                worked = true;
                j += 1;
            }
        }
        worked
    }

    /// The outlet holds the frame of a stop now, or lets go of it.
    fn follow_outlet(&mut self, held: Option<u64>) {
        if held == self.held {
            return;
        }
        // Another stop's frame than the last heard of: it played between.
        let was = std::mem::replace(&mut self.held, held);
        let Some(lights) = self.lights.as_mut() else { return };
        if was.is_some() {
            lights.release();
        }
        if let Some(nth) = held {
            lights.hold(usize::try_from(self.nth - nth).ok().filter(|_| nth > 0));
        }
    }

    /// Take the new versions and hand takes.
    fn take(&mut self) -> bool {
        let mut worked = false;
        let land = self.shared.land.load(Ordering::Acquire);
        if self.lights.is_some() && self.at.is_some_and(|at| at.playing && at.clock < land) {
            while self.garbage.slots() > 0
                && let Ok(new) = self.versions.pop()
            {
                self.hand_since = false;
                if let Some(old) = self.coming.replace(new) {
                    let _ = self.garbage.push(Garbage::Version(old));
                }
                self.shared.taken.fetch_add(1, Ordering::Relaxed);
            }
        } else {
            worked = self.take_versions();
        }
        while self.garbage.slots() > 0
            && let Some(lights) = self.lights.as_mut()
            && let Ok(mut hand) = self.hands.pop()
        {
            lights.take_hand(&mut hand);
            self.hand_since = true;
            let _ = self.garbage.push(Garbage::Hand(hand));
            self.dirty = true;
            worked = true;
        }
        worked
    }

    fn take_versions(&mut self) -> bool {
        let mut worked = false;
        while self.garbage.slots() > 0 {
            let waited = self.coming.take();
            let kept = waited.is_some() && self.hand_since;
            let Some(mut new) = waited.or_else(|| self.versions.pop().ok()) else {
                break;
            };
            if kept && let Some(old) = self.lights.as_mut() {
                if old.holds_still() {
                    // Taken by hand while it waited: that song's lights stay
                    // (whoever takes the show back builds this one's again).
                    let _ = self.garbage.push(Garbage::Version(new));
                    continue;
                }
                new.keep_hand(old);
            }
            if let Some(old) = self.lights.as_mut() {
                new.carry_from(old);
            }
            if self.held.is_some() {
                new.hold(None);
            }
            if let Some(old) = self.lights.replace(new) {
                let _ = self.garbage.push(Garbage::Version(old));
            }
            self.shared.taken.fetch_add(1, Ordering::Relaxed);
            self.dirty = true;
            worked = true;
        }
        worked
    }

    /// Evaluate frame `k`, due on engine sample `due` and showing the
    /// state at engine sample `shows` (the last of its span; what the
    /// hand's wall time runs to), into a frame from the pool and send it.
    /// `false` when the pool is empty.
    fn evaluate(&mut self, k: u64, due: u64, shows: u64) -> bool {
        let Some(lights) = self.lights.as_mut() else { return false };
        let Ok(mut out) = self.free.pop() else {
            self.shared.starved.fetch_add(1, Ordering::Relaxed);
            return false;
        };
        if lights.hand_starts() {
            self.last_shows = None;
        }
        #[expect(clippy::cast_precision_loss, reason = "sample counts between frames are far below 2^24")]
        let wall_dt = self
            .last_shows
            .map_or(0.0, |last| shows.saturating_sub(last) as f32 / self.rate as f32);
        lights.showing(shows);
        let frame = lights.evaluate(k, wall_dt);
        out.frame.numbers = frame.numbers;
        *out.frame.levels = *frame.levels;
        out.k = k;
        out.due = due;
        out.epoch = self.epoch;
        self.nth += 1;
        out.nth = self.nth;
        out.hand = lights.hand_on();
        out.silent = lights.silent();
        out.hz = self.hz;
        self.shared.hand_clock.store(lights.hand_clock().to_bits(), Ordering::Relaxed);
        self.shared.safety.add(lights.safety());
        self.last_due = Some(self.last_due.map_or(due, |last| last.max(due)));
        self.last_shows = Some(self.last_shows.map_or(shows, |last| last.max(shows)));
        self.last_k = Some(k);
        self.shared.evaluated.fetch_add(1, Ordering::Relaxed);
        // The pool's frames all fit in the queue.
        let _ = self.frames.push(out);
        true
    }
}

impl<E: Evaluate> Step for Tick<E> {
    fn step(&mut self) -> bool {
        Tick::step(self)
    }
}

/// The lighting tick on a thread of its own, until dropped.
pub struct Running {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

/// How long the tick rests when there was nothing to do.
const REST: Duration = Duration::from_millis(1);

/// Run `tick` on a thread of its own: it evaluates whenever there's
/// something new, and otherwise rests a millisecond (a DMX frame is 25).
#[must_use]
pub fn spawn<E: Evaluate>(mut tick: Tick<E>) -> Running {
    let stop = Arc::new(AtomicBool::new(false));
    let stopping = stop.clone();
    let thread = std::thread::Builder::new()
        .name("lighting tick".into())
        .spawn(move || {
            let _ = tick.waker.set(std::thread::current());
            while !stopping.load(Ordering::Relaxed) {
                if !tick.step() {
                    std::thread::park_timeout(REST);
                }
            }
        })
        .ok();
    Running { stop, thread }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

impl Stamp {
    /// One block: the transport's `timeline` in, `out` filled with the
    /// changes of every DMX frame that starts in it, at its offset. With
    /// `tick`, it's run inline first (an offline render: deterministic).
    /// Real-time safe.
    pub fn block(&mut self, block: &Block, timeline: &Events<TimelineEvent>, out: &mut Events<DmxEvent>, mut tick: Option<&mut dyn Step>) {
        self.rate = block.rate.hz().max(1);
        if self.next_block.replace(block.start + u64::from(block.frames)) != Some(block.start) {
            // Not run for a while (its song wasn't the one open): what was
            // sent since is another's, and what waits here is from then.
            self.numbers = [0; UNIVERSES];
            for slot in &mut self.ready {
                if let Some(frame) = slot.take() {
                    let _ = self.free.push(frame);
                }
            }
            self.shown = None;
        }
        self.follow_stop(timeline);
        let mut follow = self.follow;
        follow.block(timeline, block.frames, |run| {
            let at = Where {
                clock: block.start + u64::from(run.offset),
                position: run.position.0,
                playing: run.playing,
                frames: run.frames,
                held: self.held,
                looping: run.looping.map(|round| (round.start.0, round.end.0)),
            };
            let _ = self.wheres.push(at);
            if let Some(tick) = tick.as_mut() {
                tick.step();
            }
            self.drain();
            // The run's first sample, every timeline frame start in it, and
            // with a hand take every engine-clock frame start.
            let mut points = [u32::MAX; 48];
            let mut n = 0;
            let mut add = |offset: u32| {
                if n < points.len() {
                    points[n] = offset;
                    n += 1;
                }
            };
            add(run.offset);
            if run.playing {
                for frame in show_player::frames_in_run(run.position.0, run.frames, self.rate, self.hz) {
                    add(run.offset + frame.offset);
                }
            }
            if self.hand {
                let clock = Block::new(at.clock, run.frames, block.rate);
                for frame in show_player::frames_in(&clock, self.hz) {
                    add(run.offset + frame.offset);
                }
            }
            let points = &mut points[..n];
            points.sort_unstable();
            let mut last = None;
            for offset in points.iter().copied() {
                if last == Some(offset) {
                    continue;
                }
                last = Some(offset);
                let position = if run.playing {
                    run.position.0 + i64::from(offset - run.offset)
                } else {
                    run.position.0
                };
                let k = frame_at(position, self.rate, self.hz);
                self.show(k, block.start + u64::from(offset), offset, out);
            }
        });
        self.follow = follow;
    }

    /// Whether the lighting outlet holds the frame of a stop this block: its
    /// own rule (`dmx-outlet`'s `follow_transport`), the block's last word on
    /// playing, and the frame shown before the block.
    fn follow_stop(&mut self, timeline: &Events<TimelineEvent>) {
        let Some(playing) = timeline.iter().last().map(|event| event.playing) else {
            return;
        };
        if playing {
            self.held = None;
        } else if self.was_playing {
            self.held = Some(self.shown_nth);
        }
        self.was_playing = playing;
    }

    /// Take the frames the tick has sent: a newer evaluation drops what's
    /// left of the older (all but the frame shown).
    fn drain(&mut self) {
        while let Ok(frame) = self.frames.pop() {
            self.hz = frame.hz.max(1);
            if frame.epoch > self.epoch {
                self.epoch = frame.epoch;
                for slot in &mut self.ready {
                    if slot.as_ref().is_some_and(|old| Some((old.k, old.due)) != self.shown) {
                        let _ = self.free.push(slot.take().expect("checked"));
                    }
                }
            }
            match self.ready.iter_mut().find(|slot| slot.is_none()) {
                Some(slot) => *slot = Some(frame),
                // Never: the pool and the table are the same size.
                None => {
                    let _ = self.free.push(frame);
                }
            }
        }
    }

    /// Show frame `k` at `offset` (engine sample `due`): the newest
    /// evaluation of it due by then, against what was sent. When it isn't
    /// ready (the tick behind), the latest frame before it that is: a frame
    /// that came after its own point still shows, at the next point, and
    /// frees its place in the pool (one never shown would hold it for
    /// good, and the tick would run out of frames).
    fn show(&mut self, k: u64, due: u64, offset: u32, out: &mut Events<DmxEvent>) {
        let mut best: Option<usize> = None;
        for (i, slot) in self.ready.iter().enumerate() {
            let Some(frame) = slot else { continue };
            if frame.k > k {
                continue;
            }
            let better = match best.and_then(|b| self.ready[b].as_ref()) {
                None => true,
                Some(chosen) if frame.epoch != chosen.epoch => frame.epoch > chosen.epoch,
                Some(chosen) if frame.k != chosen.k => frame.k > chosen.k,
                Some(chosen) => match (frame.due <= due, chosen.due <= due) {
                    (true, true) => frame.due > chosen.due,
                    (true, false) => true,
                    (false, true) => false,
                    (false, false) => frame.due < chosen.due,
                },
            };
            if better {
                best = Some(i);
            }
        }
        let frame = best.and_then(|b| self.ready[b].take());
        if frame.as_ref().is_none_or(|frame| frame.k != k) {
            if self.missing != Some(k) {
                self.missing = Some(k);
                self.shared.missed.fetch_add(1, Ordering::Relaxed);
            }
        } else {
            self.missing = None;
        }
        let (Some(best), Some(frame)) = (best, frame) else { return };
        if frame.silent {
            // What was sent stays; sent again whole when it speaks again.
            self.numbers = [0; UNIVERSES];
        } else {
            self.send(&frame.frame, offset, out);
        }
        self.hand = frame.hand;
        self.shown = Some((frame.k, frame.due));
        self.shown_nth = frame.nth;
        self.shared.shown.store(frame.k, Ordering::Relaxed);
        // Frames before it are past, and an older evaluation's are void.
        for slot in &mut self.ready {
            if slot
                .as_ref()
                .is_some_and(|old| old.epoch < frame.epoch || old.k < frame.k || (old.k == frame.k && old.due <= frame.due))
            {
                let _ = self.free.push(slot.take().expect("checked"));
            }
        }
        // Kept, so a change that didn't fit is sent again at the next point.
        self.ready[best] = Some(frame);
    }

    /// `frame`'s levels against what was sent; a universe it no longer
    /// carries brought down to zero.
    fn send(&mut self, frame: &Frame, offset: u32, out: &mut Events<DmxEvent>) {
        let mut dropped = 0;
        for slot in 0..UNIVERSES {
            let number = self.numbers[slot];
            if number == 0 || frame.numbers.contains(&number) {
                continue;
            }
            let mut clear = true;
            for (channel, level) in self.sent[slot].iter_mut().enumerate() {
                if *level == Some(0) {
                    continue;
                }
                let event = DmxEvent {
                    offset,
                    universe: number,
                    channel: u16::try_from(channel).unwrap_or(0),
                    level: 0,
                };
                if out.push(event) {
                    *level = Some(0);
                } else {
                    dropped += 1;
                    clear = false;
                }
            }
            if clear {
                self.numbers[slot] = 0;
            }
        }
        for (index, number) in frame.numbers.iter().copied().enumerate() {
            if number == 0 {
                continue;
            }
            let slot = match self.numbers.iter().position(|n| *n == number) {
                Some(slot) => slot,
                None => {
                    let Some(free) = self.numbers.iter().position(|n| *n == 0) else {
                        continue;
                    };
                    self.numbers[free] = number;
                    self.sent[free] = [None; CHANNELS];
                    free
                }
            };
            for channel in 0..CHANNELS {
                let level = frame.levels[index][channel];
                if self.sent[slot][channel] == Some(level) {
                    continue;
                }
                let event = DmxEvent {
                    offset,
                    universe: number,
                    channel: u16::try_from(channel).unwrap_or(0),
                    level,
                };
                if out.push(event) {
                    self.sent[slot][channel] = Some(level);
                } else {
                    dropped += 1;
                }
            }
        }
        if dropped > 0 {
            self.shared.dropped.fetch_add(dropped, Ordering::Relaxed);
        }
    }

    #[must_use]
    pub fn shared(&self) -> &Shared {
        &self.shared
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use dmx::DmxEvent;
    use processor::Events;
    use time::{Block, SampleRate, Samples};
    use transport::TimelineEvent;

    use super::{Evaluate, Stamp, link};
    use crate::live::Frame;

    const RATE: u32 = 48_000;
    const HZ: u32 = 40;
    const BLOCK: u32 = 256;

    /// The processor's side, playing from timeline 0: what it sent, by
    /// timeline sample.
    struct Desk {
        stamp: Stamp,
        block: Block,
        sent: Vec<(u64, DmxEvent)>,
    }

    impl Desk {
        fn block(&mut self) {
            let mut timeline = Events::with_capacity(4);
            let position = i64::try_from(self.block.start).unwrap();
            assert!(timeline.push(TimelineEvent {
                offset: 0,
                position: Samples(position),
                playing: true,
                bpm: 120.0,
                metronome: false,
                rate: 1.0,
                fraction: 0.0,
                looping: Default::default(),
                meter: Default::default(),
            }));
            let mut out = Events::with_capacity(1_024);
            self.stamp.block(&self.block, &timeline, &mut out, None);
            self.sent
                .extend(out.iter().map(|event| (self.block.start + u64::from(event.offset), *event)));
            self.block = self.block.next();
        }
    }

    /// Frame `k` is channel 1 at `k % 250 + 1`; working one out takes
    /// `blocks` of the audio clock (a tick slower than the frames).
    struct Slow {
        frame: Frame,
        desk: Arc<Mutex<Desk>>,
        blocks: u32,
    }

    impl Evaluate for Slow {
        type Hand = ();
        fn evaluate(&mut self, k: u64, _: f32) -> &Frame {
            let mut desk = self.desk.lock().unwrap();
            for _ in 0..self.blocks {
                desk.block();
            }
            self.frame.levels[0][0] = u8::try_from(k % 250 + 1).unwrap();
            &self.frame
        }
        fn carry_from(&mut self, _: &mut Self) {}
        fn take_hand(&mut self, (): &mut ()) {}
        fn rate_hz(&self) -> (u32, u32) {
            (RATE, HZ)
        }
    }

    /// A tick slower than the frames (a frame takes 32 ms to work out, a
    /// show in a debug build): what it evaluates still reaches the wire,
    /// late, and the frames keep coming to the end. A frame that arrived
    /// after its own point used to be never shown nor freed, so the pool
    /// ran dry within a second and what was sent froze for good (the
    /// lights stuck, or black, the whole time the transport played).
    #[test]
    fn a_tick_slower_than_the_frames_still_sends_them_as_it_plays() {
        let (mut control, mut tick, stamp) = link::<Slow>(RATE, HZ);
        let desk = Arc::new(Mutex::new(Desk {
            stamp,
            block: Block::new(0, BLOCK, SampleRate::constant(RATE)),
            sent: Vec::new(),
        }));
        let slow = Slow {
            frame: Frame::new(&[1]),
            desk: desk.clone(),
            blocks: 6,
        };
        assert!(control.publish(slow).is_ok());
        // Four seconds: the tick works whenever it has something to do,
        // and the clock runs on a block when it hasn't.
        let end = u64::from(RATE) * 4;
        while desk.lock().unwrap().block.start < end {
            if !tick.step() {
                desk.lock().unwrap().block();
            }
        }
        control.collect();
        let desk = desk.lock().unwrap();
        let levels: Vec<u8> = desk
            .sent
            .iter()
            .filter(|(_, e)| e.universe == 1 && e.channel == 0)
            .map(|(_, e)| e.level)
            .collect();
        assert!(levels.len() > 80, "frames keep reaching the wire: {} changes in 4 s", levels.len());
        let shown = control.shown();
        assert!(
            shown >= 4 * u64::from(HZ) - 8,
            "the frame shown follows the playhead to the end: {shown}"
        );
        // The last sent is the frame shown.
        assert_eq!(levels.last().copied(), Some(u8::try_from(shown % 250 + 1).unwrap()));
    }

    /// The next song's show, handed over while the last bars of this one
    /// play, comes in with its first block: not before.
    #[test]
    fn a_version_waits_for_the_block_it_lands_on() {
        /// Channel 1 at a level of its own.
        struct Still(Frame);
        impl Still {
            fn at(level: u8) -> Still {
                let mut frame = Frame::new(&[1]);
                frame.levels[0][0] = level;
                Still(frame)
            }
        }
        impl Evaluate for Still {
            type Hand = ();
            fn evaluate(&mut self, _: u64, _: f32) -> &Frame {
                &self.0
            }
            fn carry_from(&mut self, _: &mut Self) {}
            fn take_hand(&mut self, (): &mut ()) {}
            fn rate_hz(&self) -> (u32, u32) {
                (RATE, HZ)
            }
        }
        let (mut control, mut tick, stamp) = link::<Still>(RATE, HZ);
        let mut desk = Desk {
            stamp,
            block: Block::new(0, BLOCK, SampleRate::constant(RATE)),
            sent: Vec::new(),
        };
        assert!(control.publish(Still::at(10)).is_ok());
        let land = u64::from(BLOCK) * 200;
        for n in 0..400 {
            if n == 100 {
                control.land_at(land);
                // Followed twice on the way in: the newest is the one.
                assert!(control.publish(Still::at(15)).is_ok());
                assert!(control.publish(Still::at(20)).is_ok());
            }
            while tick.step() {}
            desk.block();
        }
        let levels: Vec<(u64, u8)> = desk
            .sent
            .iter()
            .filter(|(_, e)| e.channel == 0)
            .map(|(at, e)| (*at, e.level))
            .collect();
        let [(_, 10), (at, 20)] = levels[..] else {
            panic!("this song's, then the next's: {levels:?}")
        };
        let frame = u64::from(RATE / HZ);
        assert!((land..=land + 2 * frame).contains(&at), "landed at {land}, on the wire at {at}");
    }

    /// A loop ends in the middle of a DMX frame, a blackout right after it:
    /// that frame would show the blackout, on every pass.
    #[test]
    fn what_comes_after_a_loop_is_never_shown() {
        struct Numbered(Frame);
        impl Evaluate for Numbered {
            type Hand = ();
            fn evaluate(&mut self, k: u64, _: f32) -> &Frame {
                self.0.levels[0][0] = u8::try_from(k + 1).unwrap_or(u8::MAX);
                &self.0
            }
            fn carry_from(&mut self, _: &mut Self) {}
            fn take_hand(&mut self, (): &mut ()) {}
            fn rate_hz(&self) -> (u32, u32) {
                (RATE, HZ)
            }
        }
        let most_shown = |from: i64, to: i64| {
            let round = transport::LoopRange {
                start: Samples(from),
                end: Samples(to),
            };
            let (mut control, mut tick, mut stamp) = link::<Numbered>(RATE, HZ);
            assert!(control.publish(Numbered(Frame::new(&[1]))).is_ok());
            let (mut block, mut position, mut most) = (Block::new(0, 200, SampleRate::constant(RATE)), round.start.0, 0);
            for _ in 0..63 * 4 {
                let mut timeline = Events::with_capacity(4);
                assert!(timeline.push(TimelineEvent {
                    offset: 0,
                    position: Samples(position),
                    playing: true,
                    bpm: 120.0,
                    metronome: false,
                    rate: 1.0,
                    fraction: 0.0,
                    looping: Some(round),
                    meter: Default::default(),
                }));
                let mut out = Events::with_capacity(1_024);
                stamp.block(&block, &timeline, &mut out, Some(&mut tick));
                most = out.iter().map(|event| event.level).fold(most, u8::max);
                position += 200;
                if position >= round.end.0 {
                    position = round.start.0;
                }
                block = block.next();
            }
            most
        };
        assert_eq!(
            most_shown(0, 12_600),
            10,
            "ten and a half frames: frame 9's; frame 10 is past the loop"
        );
        assert_eq!(most_shown(200, 800), 1, "inside a frame: that frame, not nothing");
    }
}
