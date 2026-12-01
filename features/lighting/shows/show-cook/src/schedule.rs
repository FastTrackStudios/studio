//! What a cook produces: the DMX of every frame of a stretch of the
//! timeline, stored as a full keyframe every [`KEY_EVERY`] frames and,
//! for every frame, only the channels that changed. Made on the control
//! side; read on the real-time side without allocating
//! ([`Schedule::state_into`], [`Schedule::changes`]).
//!
//! **Frames are on the timeline.** DMX frame `k` starts on timeline sample
//! `show_player::frame_start(k, rate, hz)` and carries the state at the
//! last sample of its span, so a cue whose time falls anywhere in a frame's
//! span is in that frame and not in the one before, whatever the block
//! size and wherever the transport started.

use dmx_encode::{CHANNELS, Universes};

/// The most universes one schedule (and one player) drives.
pub const MAX_UNIVERSES: usize = 2 * dmx::UNIVERSES;

/// A full state is stored every this many frames, so a seek rebuilds a
/// frame from at most this many frames of changes.
pub const KEY_EVERY: u64 = 32;

/// One channel's new level on a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Change {
    /// Which of the schedule's universes ([`Schedule::universes`]).
    pub slot: u8,
    /// 0 to 511.
    pub channel: u16,
    pub level: u8,
}

/// The cooked DMX of frames `first .. first + len` on the timeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schedule {
    /// The engine's sample rate the frames are counted at.
    pub rate: u32,
    /// DMX frames a second.
    pub hz: u32,
    /// The universe numbers, by slot.
    pub universes: Vec<u16>,
    /// The first frame cooked.
    pub first: u64,
    /// Where each frame's changes start in `changes`; one more entry than
    /// there are frames.
    starts: Vec<u32>,
    changes: Vec<Change>,
    /// Every `KEY_EVERY`th frame's whole state (from `first`), slot after
    /// slot, 512 bytes each.
    keys: Vec<u8>,
}

impl Default for Schedule {
    /// Nothing cooked: no universes, no frames.
    fn default() -> Self {
        Schedule {
            rate: 48_000,
            hz: show_player::DEFAULT_RATE_HZ,
            universes: Vec::new(),
            first: 0,
            starts: vec![0],
            changes: Vec::new(),
            keys: Vec::new(),
        }
    }
}

impl Schedule {
    /// How many frames it holds.
    #[must_use]
    pub fn len(&self) -> u64 {
        u64::try_from(self.starts.len().saturating_sub(1)).unwrap_or(u64::MAX)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The frame that holds timeline sample `at`: before the first frame
    /// cooked, the first; past the last, the last.
    #[must_use]
    pub fn frame_at(&self, at: i64) -> u64 {
        let at = u128::try_from(at.max(0)).unwrap_or(0);
        let k = at * u128::from(self.hz.max(1)) / u128::from(self.rate.max(1));
        let k = u64::try_from(k).unwrap_or(u64::MAX);
        self.clamp(k)
    }

    /// `k`, held inside the frames cooked.
    #[must_use]
    pub fn clamp(&self, k: u64) -> u64 {
        k.clamp(self.first, self.first + self.len().saturating_sub(1))
    }

    /// The timeline sample frame `k` starts on.
    #[must_use]
    pub fn start_of(&self, k: u64) -> i64 {
        i64::try_from(show_player::frame_start(k, self.rate, self.hz)).unwrap_or(i64::MAX)
    }

    /// The changes frame `k` makes to the frame before it (frame `first`'s
    /// are its whole state against silence). Empty outside what's cooked.
    #[must_use]
    pub fn changes(&self, k: u64) -> &[Change] {
        let Some(i) = k.checked_sub(self.first).and_then(|i| usize::try_from(i).ok()) else {
            return &[];
        };
        match (self.starts.get(i), self.starts.get(i + 1)) {
            (Some(from), Some(to)) => self.changes.get(*from as usize..*to as usize).unwrap_or(&[]),
            _ => &[],
        }
    }

    /// Frame `k`'s whole state into `out`, slot by slot (only the
    /// schedule's universes are written). Allocates nothing.
    pub fn state_into(&self, k: u64, out: &mut [[u8; CHANNELS]; MAX_UNIVERSES]) {
        let k = self.clamp(k);
        let slots = self.universes.len().min(MAX_UNIVERSES);
        let Some(offset) = k.checked_sub(self.first) else {
            return;
        };
        let key = offset / KEY_EVERY;
        let size = slots * CHANNELS;
        let from = usize::try_from(key).unwrap_or(usize::MAX).saturating_mul(size);
        match self.keys.get(from..from + size) {
            Some(state) => {
                for (slot, chunk) in out.iter_mut().zip(state.chunks_exact(CHANNELS)) {
                    slot.copy_from_slice(chunk);
                }
            }
            None => out.iter_mut().take(slots).for_each(|slot| slot.fill(0)),
        }
        for frame in self.first + key * KEY_EVERY + 1..=k {
            for change in self.changes(frame) {
                if let Some(level) = out.get_mut(usize::from(change.slot)).and_then(|u| u.get_mut(usize::from(change.channel))) {
                    *level = change.level;
                }
            }
        }
    }
}

impl Schedule {
    /// Frames `from .. until` of this schedule as one of their own.
    #[must_use]
    pub fn slice(&self, from: u64, until: u64) -> Schedule {
        let mut builder = Builder::new(&self.universes, from, self.rate, self.hz);
        let mut state = [[0; CHANNELS]; MAX_UNIVERSES];
        for k in from..until {
            self.state_into(k, &mut state);
            let mut universes = Universes::new();
            for (slot, number) in self.universes.iter().enumerate() {
                universes.set_channels(state[slot].iter().enumerate().map(|(c, l)| (*number, c as u16, *l)));
            }
            builder.push(&universes);
        }
        builder.finish()
    }
}

/// Builds a [`Schedule`] frame by frame from whole states.
pub struct Builder {
    schedule: Schedule,
    last: Vec<[u8; CHANNELS]>,
}

impl Builder {
    /// A schedule of `universes` (at most [`MAX_UNIVERSES`] are kept), its
    /// first frame `first`, at `rate` and `hz`.
    #[must_use]
    pub fn new(universes: &[u16], first: u64, rate: u32, hz: u32) -> Builder {
        let universes: Vec<u16> = universes.iter().copied().take(MAX_UNIVERSES).collect();
        Builder {
            last: vec![[0; CHANNELS]; universes.len()],
            schedule: Schedule {
                rate,
                hz: hz.max(1),
                universes,
                first,
                starts: vec![0],
                changes: Vec::new(),
                keys: Vec::new(),
            },
        }
    }

    /// The next frame's whole state.
    pub fn push(&mut self, state: &Universes) {
        let index = self.schedule.len();
        for (slot, (number, last)) in self.schedule.universes.iter().zip(self.last.iter_mut()).enumerate() {
            let now = state.universe(*number);
            for (channel, old) in last.iter_mut().enumerate() {
                let level = now.map_or(0, |levels| levels[channel]);
                if level != *old || index == 0 {
                    if level != *old {
                        self.schedule.changes.push(Change {
                            slot: u8::try_from(slot).unwrap_or(u8::MAX),
                            channel: u16::try_from(channel).unwrap_or(u16::MAX),
                            level,
                        });
                    }
                    *old = level;
                }
            }
        }
        if index % KEY_EVERY == 0 {
            for last in &self.last {
                self.schedule.keys.extend_from_slice(last);
            }
        }
        self.schedule.starts.push(u32::try_from(self.schedule.changes.len()).unwrap_or(u32::MAX));
    }

    #[must_use]
    pub fn finish(self) -> Schedule {
        self.schedule
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(levels: &[(u16, u16, u8)]) -> Universes {
        let mut universes = Universes::new();
        universes.set_channels(levels.iter().map(|(u, c, l)| (*u, c - 1, *l)));
        universes
    }

    #[test]
    fn every_frame_reads_back_as_it_was_pushed_through_keys_and_changes() {
        let mut builder = Builder::new(&[1, 3], 10, 48_000, 40);
        let frames: Vec<Universes> = (0..100_u16).map(|n| state(&[(1, 1, (n % 7) as u8), (3, 512, (n / 9) as u8), (1, 2, 5)])).collect();
        frames.iter().for_each(|f| builder.push(f));
        let schedule = builder.finish();
        assert_eq!(schedule.len(), 100);
        let mut out = [[0; CHANNELS]; MAX_UNIVERSES];
        for (n, frame) in frames.iter().enumerate() {
            schedule.state_into(10 + n as u64, &mut out);
            assert_eq!(&out[0], frame.universe(1).unwrap(), "frame {n}");
            assert_eq!(&out[1], frame.universe(3).unwrap(), "frame {n}");
        }
        assert_eq!(schedule.changes(10).len(), 1, "frame one is its state against silence (channel 2; channel 1 starts at 0)");
        assert!(schedule.changes(11).iter().all(|c| c.slot == 0 && c.channel == 0), "then only what changed");
    }

    #[test]
    fn a_sample_is_in_the_frame_whose_span_holds_it() {
        let mut builder = Builder::new(&[1], 0, 48_000, 40);
        (0..10).for_each(|_| builder.push(&Universes::new()));
        let schedule = builder.finish();
        assert_eq!(schedule.frame_at(0), 0);
        assert_eq!(schedule.frame_at(1_199), 0);
        assert_eq!(schedule.frame_at(1_200), 1);
        assert_eq!(schedule.start_of(1), 1_200);
        assert_eq!(schedule.frame_at(-5), 0, "before the start, the first");
        assert_eq!(schedule.frame_at(1_000_000), 9, "past the end, the last");
    }
}
