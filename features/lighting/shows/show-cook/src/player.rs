//! Plays a [`Schedule`] on the real-time thread: follows the transport's
//! timeline, and on every frame where a DMX frame starts writes the
//! channels that frame changes, as `dmx` events on that frame. Allocates,
//! frees, locks and waits for nothing.
//!
//! - **Playing on**: each DMX frame starting in the block sends its own
//!   changes, at the block offset its first sample falls on.
//! - **A jump** (play from somewhere else, a seek, a loop going round), a
//!   **new schedule** (an edit), or **stopped somewhere new**: the whole
//!   state of the frame under the playhead, compared with what was last
//!   sent, at the first frame of the run. Stopped, the lights hold the
//!   state at the playhead.
//! - **No room** in the block's events (the port holds at most so many):
//!   what didn't fit is sent first thing in the next block, against the
//!   state then. Counted.
//! - A universe a new schedule no longer drives has whatever it last sent
//!   brought down to zero.
//! - A chunk of the show not cooked yet sends nothing: the lights hold
//!   until the playhead reaches a cooked one, which is sent whole.

use dmx::DmxEvent;
use dmx_encode::CHANNELS;
use processor::Events;
use transport::{Follow, Run, TimelineEvent};

use crate::cooked::Cooked;
use crate::schedule::{MAX_UNIVERSES, Schedule};

/// What the player keeps between blocks. Made on the control side
/// ([`Player::new`] allocates its two state tables); used on the real-time
/// side.
pub struct Player {
    follow: Follow,
    /// What was last sent, per slot, and which universe each slot is.
    sent: Box<[[u8; CHANNELS]; MAX_UNIVERSES]>,
    numbers: [Option<u16>; MAX_UNIVERSES],
    /// Scratch: a frame's whole state, in the schedule's slots.
    target: Box<[[u8; CHANNELS]; MAX_UNIVERSES]>,
    /// The frame last shown, and the timeline sample the next run starts
    /// on if the playhead moves on without a jump.
    shown: Option<u64>,
    next: Option<i64>,
    /// A whole-state send didn't fit: the next run starts with one.
    owed: bool,
    /// Scratch for a hand take: the timeline's and the hand's frames, in
    /// their schedules' slots.
    timeline_state: Box<[[u8; CHANNELS]; MAX_UNIVERSES]>,
    hand_state: Box<[[u8; CHANNELS]; MAX_UNIVERSES]>,
    /// A hand take was playing last block.
    had_hand: bool,
    /// Events that found no room, ever.
    pub dropped: u64,
}

/// A hand take as the player is handed it: its cooked frames, and the
/// engine-clock sample its frame 0 starts on.
#[derive(Clone, Copy)]
pub struct HandTake<'a> {
    pub cooked: &'a Cooked,
    pub origin: u64,
}

impl Default for Player {
    fn default() -> Self {
        Self::new()
    }
}

impl Player {
    #[must_use]
    pub fn new() -> Player {
        Player {
            follow: Follow::default(),
            sent: Box::new([[0; CHANNELS]; MAX_UNIVERSES]),
            numbers: [None; MAX_UNIVERSES],
            target: Box::new([[0; CHANNELS]; MAX_UNIVERSES]),
            shown: None,
            next: None,
            owed: false,
            timeline_state: Box::new([[0; CHANNELS]; MAX_UNIVERSES]),
            hand_state: Box::new([[0; CHANNELS]; MAX_UNIVERSES]),
            had_hand: false,
            dropped: 0,
        }
    }

    /// One block with a hand take (or none): as [`block`](Self::block), and
    /// while a take plays, a frame at every timeline frame start and every
    /// DMX frame start on the engine's clock (its fades run while the
    /// transport stands still), each the timeline's frame with the take's
    /// laid over it. `hand_changed` says the take is new or gone since the
    /// last block. Real-time safe.
    #[expect(clippy::too_many_arguments, reason = "one block's every input, as `process` has them")]
    pub fn block_with_hand(
        &mut self,
        cooked: &Cooked,
        changed: bool,
        hand: Option<HandTake<'_>>,
        hand_changed: bool,
        block: &time::Block,
        timeline: &Events<TimelineEvent>,
        out: &mut Events<DmxEvent>,
    ) {
        let Some(hand) = hand else {
            let released = std::mem::take(&mut self.had_hand) || hand_changed;
            self.block(cooked, changed || released, timeline, block.frames, out);
            return;
        };
        self.had_hand = true;
        if changed {
            self.retarget(&cooked.universes, out);
        }
        if hand_changed {
            let real: [u16; MAX_UNIVERSES] = core::array::from_fn(|i| hand.cooked.universes.get(i).copied().unwrap_or(0));
            for number in real.iter().filter(|n| **n != 0 && **n & crate::hand::MASK == 0) {
                self.claim(*number);
            }
        }
        // The engine-clock frame starts of the take in this block.
        let mut grid = [u32::MAX; 8];
        for (slot, frame) in grid.iter_mut().zip(show_player::frames_in(block, hand.cooked.hz)) {
            *slot = frame.offset;
        }
        let mut follow = self.follow;
        follow.block(timeline, block.frames, |run| {
            let position = run.position.0;
            let at = |offset: u32| if run.playing { position + i64::from(offset - run.offset) } else { position };
            let end = run.offset + run.frames;
            // The run's first frame, the timeline's frame starts, the grid's.
            let mut points = [u32::MAX; 24];
            let mut n = 0;
            let mut add = |offset: u32| {
                if n < points.len() && offset >= run.offset && offset < end {
                    points[n] = offset;
                    n += 1;
                }
            };
            add(run.offset);
            if run.playing && cooked.frames() > 0 {
                let mut k = cooked.frame_at(position) + 1;
                while k < cooked.frames() {
                    let start = cooked.start_of(k);
                    if start >= position + i64::from(run.frames) {
                        break;
                    }
                    add(run.offset + u32::try_from(start - position).unwrap_or(0));
                    k += 1;
                }
            }
            grid.iter().copied().for_each(&mut add);
            let points = &mut points[..n];
            points.sort_unstable();
            let mut last = None;
            for offset in points.iter().copied() {
                if last == Some(offset) {
                    continue;
                }
                last = Some(offset);
                let clock = block.start + u64::from(offset);
                self.send_over(cooked, at(offset), hand, clock, offset, out);
            }
            self.next = run.playing.then_some(position + i64::from(run.frames));
        });
        self.follow = follow;
    }

    /// Give universe `number` a slot, if it has none.
    fn claim(&mut self, number: u16) {
        if self.numbers.contains(&Some(number)) {
            return;
        }
        if let Some(free) = self.numbers.iter().position(Option::is_none) {
            self.numbers[free] = Some(number);
            self.sent[free] = [0; CHANNELS];
        }
    }

    /// The timeline's frame at timeline sample `at` with the hand's frame
    /// at engine sample `clock` laid over it, against what was sent.
    fn send_over(&mut self, cooked: &Cooked, at: i64, hand: HandTake<'_>, clock: u64, offset: u32, out: &mut Events<DmxEvent>) {
        // Start from what was sent: a timeline chunk not cooked yet holds.
        *self.target = *self.sent;
        if cooked.frames() > 0 {
            let k = cooked.frame_at(at);
            if let Some(chunk) = cooked.chunk(k) {
                chunk.state_into(k, &mut self.timeline_state);
                for (index, number) in cooked.universes.iter().enumerate().take(MAX_UNIVERSES) {
                    if let Some(slot) = self.slot_of(*number) {
                        self.target[slot] = self.timeline_state[index];
                    }
                }
                self.shown = Some(k);
            }
        }
        let since = clock.saturating_sub(hand.origin);
        let j = u64::try_from(u128::from(since) * u128::from(hand.cooked.hz) / u128::from(hand.cooked.rate.max(1))).unwrap_or(u64::MAX);
        let j = j.min(hand.cooked.frames().saturating_sub(1));
        if let Some(chunk) = hand.cooked.chunk(j) {
            chunk.state_into(j, &mut self.hand_state);
            let universes = &hand.cooked.universes;
            for (levels, number) in universes.iter().enumerate().take(MAX_UNIVERSES) {
                if number & crate::hand::MASK != 0 {
                    continue;
                }
                let (Some(mask), Some(slot)) = (universes.iter().position(|u| *u == crate::hand::MASK | number), self.slot_of(*number)) else {
                    continue;
                };
                if mask >= MAX_UNIVERSES {
                    continue;
                }
                for channel in 0..CHANNELS {
                    let level = self.hand_state[levels][channel];
                    match self.hand_state[mask][channel] {
                        crate::hand::TAKES => self.target[slot][channel] = level,
                        crate::hand::HIGHER => self.target[slot][channel] = self.target[slot][channel].max(level),
                        _ => {}
                    }
                }
            }
        }
        let mut all = true;
        for slot in 0..MAX_UNIVERSES {
            let Some(number) = self.numbers[slot] else { continue };
            for channel in 0..CHANNELS {
                let level = self.target[slot][channel];
                if self.sent[slot][channel] == level {
                    continue;
                }
                let event = DmxEvent {
                    offset,
                    universe: number,
                    channel: u16::try_from(channel).unwrap_or(0),
                    level,
                };
                if out.push(event) {
                    self.sent[slot][channel] = level;
                } else {
                    self.dropped += 1;
                    all = false;
                }
            }
        }
        self.owed = !all;
    }

    /// The frame the player last showed.
    #[must_use]
    pub const fn shown(&self) -> Option<u64> {
        self.shown
    }

    /// One block of `frames`: the transport's `timeline` events in, `out`
    /// filled. `changed` says the schedule is new since the last block.
    /// Real-time safe.
    pub fn block(&mut self, cooked: &Cooked, changed: bool, timeline: &Events<TimelineEvent>, frames: u32, out: &mut Events<DmxEvent>) {
        if changed {
            self.retarget(&cooked.universes, out);
        }
        let mut whole = changed || self.owed;
        let mut follow = self.follow;
        follow.block(timeline, frames, |run| {
            self.run(cooked, &run, &mut whole, out);
        });
        self.follow = follow;
    }

    fn run(&mut self, cooked: &Cooked, run: &Run, whole: &mut bool, out: &mut Events<DmxEvent>) {
        if cooked.frames() == 0 {
            return;
        }
        let position = run.position.0;
        let jumped = !run.playing || self.next != Some(position);
        let here = cooked.frame_at(position);
        if *whole || (jumped && self.shown != Some(here)) || self.shown.is_none() {
            if self.send_whole(cooked, here, run.offset, out) {
                *whole = false;
            }
        }
        if !run.playing {
            self.next = None;
            return;
        }
        // Every DMX frame that starts inside the run.
        let end = position + i64::from(run.frames);
        let mut k = here;
        while k < cooked.frames() {
            let start = cooked.start_of(k).max(position);
            if start >= end {
                break;
            }
            if self.shown != Some(k) {
                let offset = run.offset + u32::try_from(start - position).unwrap_or(0);
                let follows = k.checked_sub(1).is_some_and(|before| self.shown == Some(before) && Cooked::same_chunk(before, k));
                match cooked.chunk(k) {
                    Some(chunk) if follows && !self.owed => self.send_changes(chunk, k, offset, out),
                    _ => {
                        self.send_whole(cooked, k, offset, out);
                    }
                }
            }
            k += 1;
        }
        self.next = Some(end);
    }

    /// The universes of a new schedule: each keeps the slot it had; one no
    /// longer driven is brought down to zero.
    fn retarget(&mut self, universes: &[u16], out: &mut Events<DmxEvent>) {
        for slot in 0..MAX_UNIVERSES {
            let Some(number) = self.numbers[slot] else { continue };
            if universes.contains(&number) {
                continue;
            }
            for (channel, level) in self.sent[slot].iter_mut().enumerate() {
                if *level != 0 {
                    let event = DmxEvent {
                        offset: 0,
                        universe: number,
                        channel: u16::try_from(channel).unwrap_or(0),
                        level: 0,
                    };
                    if out.push(event) {
                        *level = 0;
                    } else {
                        self.dropped += 1;
                        self.owed = true;
                    }
                }
            }
            if self.sent[slot].iter().all(|level| *level == 0) {
                self.numbers[slot] = None;
            }
        }
        for number in universes {
            if self.numbers.contains(&Some(*number)) {
                continue;
            }
            if let Some(free) = self.numbers.iter().position(Option::is_none) {
                self.numbers[free] = Some(*number);
                self.sent[free] = [0; CHANNELS];
            }
        }
    }

    /// Where the player keeps universe `number`.
    fn slot_of(&self, number: u16) -> Option<usize> {
        self.numbers.iter().position(|n| *n == Some(number))
    }

    /// Frame `k`'s whole state, against what was sent. Nothing, and
    /// `false`, when its chunk isn't cooked yet.
    fn send_whole(&mut self, cooked: &Cooked, k: u64, offset: u32, out: &mut Events<DmxEvent>) -> bool {
        let Some(schedule) = cooked.chunk(k) else {
            return false;
        };
        schedule.state_into(k, &mut self.target);
        let mut all = true;
        for (index, number) in schedule.universes.iter().enumerate().take(MAX_UNIVERSES) {
            let Some(slot) = self.slot_of(*number) else { continue };
            for channel in 0..CHANNELS {
                let level = self.target[index][channel];
                if self.sent[slot][channel] == level {
                    continue;
                }
                let event = DmxEvent {
                    offset,
                    universe: *number,
                    channel: u16::try_from(channel).unwrap_or(0),
                    level,
                };
                if out.push(event) {
                    self.sent[slot][channel] = level;
                } else {
                    self.dropped += 1;
                    all = false;
                }
            }
        }
        self.owed = !all;
        self.shown = Some(k);
        true
    }

    /// Frame `k`'s changes over frame `k - 1`, already sent.
    fn send_changes(&mut self, schedule: &Schedule, k: u64, offset: u32, out: &mut Events<DmxEvent>) {
        let mut all = true;
        for change in schedule.changes(k) {
            let Some(number) = schedule.universes.get(usize::from(change.slot)) else { continue };
            let Some(slot) = self.slot_of(*number) else { continue };
            let channel = usize::from(change.channel);
            if self.sent[slot].get(channel) == Some(&change.level) {
                continue;
            }
            let event = DmxEvent {
                offset,
                universe: *number,
                channel: change.channel,
                level: change.level,
            };
            if out.push(event) {
                self.sent[slot][channel] = change.level;
            } else {
                self.dropped += 1;
                all = false;
            }
        }
        self.owed = !all;
        self.shown = Some(k);
    }
}
