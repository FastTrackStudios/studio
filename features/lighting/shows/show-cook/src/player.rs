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
    /// Events that found no room, ever.
    pub dropped: u64,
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
            dropped: 0,
        }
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
