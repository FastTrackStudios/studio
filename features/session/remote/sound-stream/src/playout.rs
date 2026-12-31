//! The listener's buffer.
//!
//! What arrives is played once, in order, and never changed: no sample is
//! resampled, faded or made up. When the line is late there is silence, and
//! the delay is that much longer from then on, which is exactly what this
//! line needed. It's only made shorter again where the mix is silent, by
//! playing less of the silence; the same silence, played longer, takes up
//! two machines' clocks that don't run alike.
//!
//! Sound is left out in two cases, both counted ([`Counts::skipped`]): the
//! delay has passed [`Buffer::most`], after a long break in the line; and,
//! where a short delay matters more than every note ([`Buffer::catches_up`]),
//! one break long ago still costs a delay the line has done without since.
//! Then it jumps ahead once, faded over [`FADE`] frames. A line that breaks
//! again soon after is given twice as long before the next jump.
//!
//! There, too, it doesn't run dry when it can help it: about to, it plays the
//! last [`AGAIN`] frames once more, faded, and is that much further behind
//! ([`Counts::repeated`]). Two sound cards that don't run alike meet that way
//! while the music plays, every few minutes and hardly heard.
//!
//! Nothing here allocates or frees once it's made ([`Playout::spent`] hands
//! back what's been played), so a device's callback may own it.

use std::{collections::VecDeque, time::Duration};

use crate::{Packet, Place};

/// How long the delay may be, in frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Buffer {
    /// What trimming leaves in hand, and what it goes back to on a line that
    /// has long been steady.
    pub least: usize,
    /// Held before the first sound: `least`, or what the same line needed a
    /// moment ago ([`Buffer::beginning_with`]).
    pub begins: usize,
    /// Past this it catches up with home.
    pub most: usize,
    /// It jumps ahead when the delay has long been longer than it need be,
    /// and plays a moment twice rather than run dry.
    pub catches_up: bool,
}

impl Buffer {
    /// For mixing over a line that takes `round_trip`: 10 ms to start with
    /// and a quarter of that, for the longer the line the more it wavers;
    /// longer only as the line proves it needs to be. One that takes more
    /// than [`SLOW`] goes a long way round, or is full: it begins with all of
    /// what's past that as well, up to 300 ms.
    #[must_use]
    pub fn mixing(rate: u32, round_trip: Duration) -> Buffer {
        let wavers = (round_trip / 4).min(Duration::from_millis(100)) + round_trip.saturating_sub(SLOW);
        let reserve = (Duration::from_millis(10) + wavers).min(Duration::from_millis(300));
        let least = (reserve.as_secs_f64() * f64::from(rate)) as usize;
        Buffer {
            least,
            begins: least,
            most: rate as usize,
            catches_up: true,
        }
    }

    /// For listening: a second and a half, so a break in the line is not heard.
    #[must_use]
    pub fn listening(rate: u32) -> Buffer {
        Buffer {
            least: rate as usize * 3 / 2,
            begins: rate as usize * 3 / 2,
            most: rate as usize * 10,
            catches_up: false,
        }
    }

    /// The same, holding `needed` frames before the first sound: what the
    /// player before this one had learned of the line. It's given back as
    /// any reserve is, once the line has been steady.
    #[must_use]
    pub fn beginning_with(self, needed: usize) -> Buffer {
        Buffer {
            begins: needed.clamp(self.least, self.ceiling().max(self.least)),
            ..self
        }
    }

    /// The most it grows to by itself: 300 ms, or twice what so slow a line
    /// begins with.
    fn ceiling(self) -> usize {
        // `most` is a second where it grows at all.
        (self.most * 3 / 10).max(self.least * 2).min(self.most)
    }
}

/// A round trip longer than any between two places joined directly, but for
/// the far side of the world.
const SLOW: Duration = Duration::from_millis(150);

/// A jump ahead is faded over this many frames.
pub const FADE: usize = 240;

/// Frames played twice rather than run dry.
pub const AGAIN: usize = 480;

/// Packets held at most: past that it catches up, whatever the buffer.
const MOST_PACKETS: usize = 4_096;

/// What [`Playout::fill`] played.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Played {
    /// Home's frame that is the last of these, if any of home's was played.
    pub clock: Option<u64>,
    /// Where the song is on that frame.
    pub place: Option<Place>,
}

/// What has gone wrong, or been put right, since it began: in frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counts {
    pub played: u64,
    /// Current reserve target and unplayed frames, at the source rate.
    pub buffer: u64,
    pub held: u64,
    /// Silence because nothing had arrived in time, and how often that began.
    pub late: u64,
    pub breaks: u64,
    /// Silence of the mix's own left out, and played longer.
    pub trimmed: u64,
    pub padded: u64,
    /// Sound played twice rather than run dry.
    pub repeated: u64,
    /// Sound left out to catch up, and lost at home before it was sent.
    pub skipped: u64,
    pub lost: u64,
}

struct Held {
    packet: Packet,
    silent: bool,
}

pub struct Playout {
    /// Its `least` is the reserve now: a dry queue adds 105 ms, up to the
    /// ceiling.
    buffer: Buffer,
    /// The route's own reserve, and the most it grows to.
    initial: usize,
    ceiling: usize,
    /// Frames since a significant dip and the high water mark for that dip.
    steady: usize,
    highest: usize,
    queue: VecDeque<Held>,
    /// Frames of the first in the queue already played.
    at: usize,
    /// Frames in the queue still to play.
    held: usize,
    playing: bool,
    /// It has played before: a break counts as one.
    begun: bool,
    /// The least held after a fill, since the last look; frames until the next.
    lowest: usize,
    look_in: usize,
    /// Frames of the mix's own silence to leave out.
    spare: usize,
    /// Frames to play it longer by.
    owed: usize,
    place: Option<Place>,
    /// The frame that should arrive next.
    next: Option<u64>,
    counts: Counts,
    /// Frames between looks at how much is spare.
    window: usize,
    jump: Jump,
    past: Past,
    /// Played, or left out, and not yet handed back.
    spent: Vec<Packet>,
}

/// What was just played, to play again.
struct Past {
    /// The last [`AGAIN`] frames, `at` the oldest.
    frames: [f32; AGAIN * 2],
    at: usize,
    /// Frames in it since the last time.
    fresh: usize,
    /// What's being played again, and how much of it has been.
    again: [f32; AGAIN * 2],
    done: usize,
}

impl Past {
    fn new() -> Past {
        Past {
            frames: [0.0; AGAIN * 2],
            at: 0,
            fresh: 0,
            again: [0.0; AGAIN * 2],
            done: AGAIN,
        }
    }

    fn keep(&mut self, played: &[f32]) {
        for frame in played.as_chunks::<2>().0 {
            self.frames[self.at * 2..][..2].copy_from_slice(frame);
            self.at = (self.at + 1) % AGAIN;
        }
        self.fresh += played.len() / 2;
    }

    /// Play it again, faded over from what would have come, `next`.
    fn begin(&mut self, next: impl Iterator<Item = f32>) {
        let (newer, older) = self.frames.split_at(self.at * 2);
        let (first, second) = self.again.split_at_mut(older.len());
        first.copy_from_slice(older);
        second.copy_from_slice(newer);
        for (n, (sample, next)) in self.again[..FADE * 2].iter_mut().zip(next).enumerate() {
            let old = (n / 2) as f32 / FADE as f32;
            *sample = *sample * old + next * (1.0 - old);
        }
        (self.done, self.fresh) = (0, 0);
    }
}

/// When to jump ahead, and the jump being faded.
struct Jump {
    /// How long the line must have been steady: frames, and those left.
    patience: usize,
    wait: usize,
    /// The least held in all that time.
    lowest: usize,
    /// Frames since the last one.
    since: usize,
    /// What was about to be played, for [`FADE`] frames, and how many of
    /// them have been.
    old: [f32; FADE * 2],
    faded: usize,
}

impl Jump {
    fn new(patience: usize) -> Jump {
        Jump {
            patience,
            wait: patience,
            lowest: usize::MAX,
            since: usize::MAX,
            old: [0.0; FADE * 2],
            faded: FADE,
        }
    }

    /// The line broke: it wasn't steady after all.
    fn broke(&mut self, most: usize) {
        if self.since < self.patience {
            self.patience = (self.patience * 2).min(most);
        }
        (self.wait, self.lowest) = (self.patience, usize::MAX);
    }

    /// Fade what was about to be played into `out`, which is played instead.
    fn fade(&mut self, out: &mut [f32]) {
        for frame in out.chunks_mut(2) {
            if self.faded == FADE {
                return;
            }
            let new = self.faded as f32 / FADE as f32;
            for (side, sample) in frame.iter_mut().enumerate() {
                *sample = *sample * new + self.old[self.faded * 2 + side] * (1.0 - new);
            }
            self.faded += 1;
        }
    }
}

impl Playout {
    /// An empty one for sound at `rate` frames a second.
    #[must_use]
    pub fn new(rate: u32, buffer: Buffer) -> Playout {
        let window = rate as usize * 5;
        Playout {
            initial: buffer.least,
            ceiling: buffer.ceiling(),
            buffer: Buffer {
                least: buffer.begins,
                ..buffer
            },
            steady: 0,
            highest: 0,
            queue: VecDeque::with_capacity(MOST_PACKETS),
            at: 0,
            held: 0,
            playing: false,
            begun: false,
            lowest: usize::MAX,
            look_in: window,
            spare: 0,
            owed: 0,
            place: None,
            next: None,
            counts: Counts::default(),
            window,
            jump: Jump::new(window * 6),
            past: Past::new(),
            spent: Vec::with_capacity(MOST_PACKETS + 1),
        }
    }

    #[must_use]
    pub fn counts(&self) -> Counts {
        Counts {
            buffer: self.buffer.least as u64,
            held: self.held as u64,
            ..self.counts
        }
    }

    /// Frames that have arrived and aren't played.
    #[must_use]
    pub fn held(&self) -> usize {
        self.held
    }

    /// Longer or shorter from now on.
    pub fn set_buffer(&mut self, buffer: Buffer) {
        self.initial = buffer.least;
        self.ceiling = buffer.ceiling();
        self.buffer = Buffer {
            least: buffer.begins,
            ..buffer
        };
        self.spare = 0;
        self.owed = 0;
        self.steady = 0;
        self.highest = 0;
    }

    /// The packets that are done with, for whoever frees them off the
    /// device's thread.
    pub fn spent(&mut self) -> impl Iterator<Item = Packet> {
        self.spent.drain(..)
    }

    /// `packet` arrived: in the order it was sent.
    pub fn arrive(&mut self, packet: Packet) {
        if let Some(next) = self.next {
            let lost = packet.clock.saturating_sub(next);
            self.counts.lost += lost;
            // What's from before so long a gap is of no use to anyone.
            if lost > self.buffer.most as u64 {
                self.counts.skipped += self.leave_out(self.held) as u64;
                self.playing = false;
            }
        }
        self.next = Some(packet.end());
        if packet.frames() == 0 {
            self.done_with(packet);
            return;
        }
        if self.queue.len() == MOST_PACKETS {
            let first = self.queue[0].packet.frames() - self.at;
            self.counts.skipped += self.leave_out(first) as u64;
        }
        self.held += packet.frames();
        let silent = packet.samples.iter().all(|sample| *sample == 0.0);
        self.queue.push_back(Held { packet, silent });
        if self.held > self.buffer.most.max(self.buffer.least) {
            let behind = self.held - self.buffer.least;
            self.counts.skipped += self.leave_out(behind) as u64;
        }
    }

    /// `frames` came since the device last asked. More than would ever be
    /// held: it was closed (a call), and goes on where home is now.
    pub fn asked_after(&mut self, frames: usize) {
        if frames > self.buffer.most.max(self.buffer.least) {
            let behind = self.held.saturating_sub(self.buffer.least);
            self.counts.skipped += self.leave_out(behind) as u64;
        }
    }

    /// The next frames for the listener's device, interleaved stereo.
    pub fn fill(&mut self, out: &mut [f32]) -> Played {
        let frames = out.len() / 2;
        let mut played = Played::default();
        let mut done = 0;
        if !self.playing && self.held >= self.buffer.least.max(frames) {
            self.playing = true;
            self.begun = true;
            self.lowest = usize::MAX;
        }
        self.look_at_running_dry(frames);
        while self.playing && done < frames {
            if self.past.done < AGAIN {
                let now = (AGAIN - self.past.done).min(frames - done);
                let again = &self.past.again[self.past.done * 2..][..now * 2];
                out[done * 2..][..now * 2].copy_from_slice(again);
                self.past.done += now;
                self.counts.repeated += now as u64;
                done += now;
                continue;
            }
            self.trim();
            let Some(front) = self.queue.front() else {
                self.playing = false;
                self.counts.breaks += 1;
                if self.buffer.catches_up {
                    // Add enough for a second burst even on a short route.
                    let grown = (self.buffer.least + self.growth()).min(self.ceiling);
                    self.buffer.least = self.buffer.least.max(grown);
                    self.steady = 0;
                    self.spare = 0;
                    self.owed = 0;
                }
                self.jump.broke(self.window * 120);
                break;
            };
            if front.silent && self.owed > 0 {
                let now = self.owed.min(frames - done);
                out[done * 2..(done + now) * 2].fill(0.0);
                self.owed -= now;
                self.counts.padded += now as u64;
                done += now;
                continue;
            }
            let now = (front.packet.frames() - self.at).min(frames - done);
            let from = self.at * 2;
            let out = &mut out[done * 2..(done + now) * 2];
            out.copy_from_slice(&front.packet.samples[from..from + now * 2]);
            self.jump.fade(out);
            self.past.keep(out);
            played.clock = Some(self.pass(now));
            self.counts.played += now as u64;
            done += now;
        }
        if done < frames {
            out[done * 2..].fill(0.0);
            if self.begun {
                self.counts.late += (frames - done) as u64;
            }
        }
        played.place = played.clock.and_then(|clock| self.place.map(|place| place.at(clock)));
        self.look(frames);
        played
    }

    /// Whether these `frames` leave less than there should be, where a moment
    /// twice is better than a gap.
    fn look_at_running_dry(&mut self, frames: usize) {
        let low = (FADE..frames + FADE).contains(&self.held);
        if self.playing && self.buffer.catches_up && low && self.past.fresh >= AGAIN && self.past.done == AGAIN {
            let ahead = self.queue.iter().flat_map(|held| &held.packet.samples).skip(self.at * 2);
            self.past.begin(ahead.copied());
        }
    }

    fn growth(&self) -> usize {
        // A window is five seconds of source frames.
        self.window * 105 / 5000
    }

    /// Every few seconds: what was in hand all along is more than the line
    /// needs, or hardly anything.
    fn look(&mut self, frames: usize) {
        if !self.playing {
            return;
        }
        if self.buffer.least > self.initial {
            self.highest = self.highest.max(self.held);
            self.steady += frames;
            // A dip of 50 ms still needed the reserve. Only give it up
            // after two minutes without one, in two steps per increase.
            if self.highest.saturating_sub(self.held) >= self.window / 100 {
                self.steady = 0;
                self.highest = self.held;
            } else if self.steady >= self.window * 24 {
                self.buffer.least = self.initial.max(self.buffer.least.saturating_sub(self.growth() / 2));
                self.steady = self.window * 18;
            }
        }
        self.look_at_jumping(frames);
        self.lowest = self.lowest.min(self.held);
        self.look_in = self.look_in.saturating_sub(frames);
        if self.look_in == 0 {
            self.spare = self.lowest.saturating_sub(self.buffer.least);
            let low = self.lowest < self.buffer.least / 4;
            self.owed = if low { self.buffer.least / 2 - self.lowest } else { 0 };
            self.lowest = usize::MAX;
            self.look_in = self.window;
        }
    }

    /// Whether the line has been steady for long enough, all that time with
    /// more in hand than a jump is worth.
    fn look_at_jumping(&mut self, frames: usize) {
        self.jump.since = self.jump.since.saturating_add(frames);
        self.jump.lowest = self.jump.lowest.min(self.held);
        self.jump.wait = self.jump.wait.saturating_sub(frames);
        if self.jump.wait > 0 {
            return;
        }
        // What the line has needed since then, and half as much again.
        let ahead = self
            .jump
            .lowest
            .saturating_sub(self.buffer.least.max((self.held - self.jump.lowest) / 2));
        (self.jump.wait, self.jump.lowest) = (self.jump.patience, usize::MAX);
        if !self.buffer.catches_up || ahead < self.window / 100 {
            return;
        }
        self.keep_for_fading();
        self.highest = 0;
        self.jump.since = 0;
        self.counts.skipped += self.leave_out(ahead) as u64;
    }

    /// The next [`FADE`] frames, which a jump leaves out.
    fn keep_for_fading(&mut self) {
        let front = self.at * 2;
        let ahead = self.queue.iter().flat_map(|held| &held.packet.samples).skip(front);
        self.jump.old.iter_mut().zip(ahead).for_each(|(old, sample)| *old = *sample);
        self.jump.faded = 0;
    }

    /// Leave out silence there's no need to wait through.
    fn trim(&mut self) {
        while self.spare > 0 && self.queue.front().is_some_and(|front| front.silent) {
            let left = self.queue[0].packet.frames() - self.at;
            let now = left.min(self.spare);
            self.pass(now);
            self.spare -= now;
            self.counts.trimmed += now as u64;
        }
    }

    /// Go past `frames` frames without playing them; how many there were.
    fn leave_out(&mut self, frames: usize) -> usize {
        let mut left = frames;
        while left > 0 {
            let Some(front) = self.queue.front() else { break };
            let now = (front.packet.frames() - self.at).min(left);
            self.pass(now);
            left -= now;
        }
        frames - left
    }

    /// Go past `frames` of the first packet, and the packet when that's all
    /// of it. The last frame passed.
    fn pass(&mut self, frames: usize) -> u64 {
        let front = &self.queue[0].packet;
        let last = front.clock + (self.at + frames).saturating_sub(1) as u64;
        if let Some(place) = front.places.iter().rfind(|place| place.clock <= last) {
            self.place = Some(*place);
        }
        self.at += frames;
        self.held -= frames;
        if self.at >= front.frames() {
            self.at = 0;
            if let Some(held) = self.queue.pop_front() {
                self.done_with(held.packet);
            }
        }
        last
    }

    /// Kept for [`Self::spent`]; freed here only if nobody ever asks.
    fn done_with(&mut self, packet: Packet) {
        if self.spent.len() < self.spent.capacity() {
            self.spent.push(packet);
        }
    }
}
