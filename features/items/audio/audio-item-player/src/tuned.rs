//! A clip whose recording's notes are tuned: what it plays is worked out
//! from the media here, a stretch at a time, then read as any clip's media
//! is ([`How`](crate::How)).
//!
//! The take itself ([`TunedTake`]) only reads; the room it works in is one a
//! track, taken without waiting, that nothing but the track's player takes.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use media::{Decoded, Window};
use vocal_tuning::TunedTake;

/// Content frames held at a time: more than the vocoder asks for at once,
/// and than [`STRETCH`] item frames read at any rate up to sixteen.
const HELD: usize = 1 << 14;
/// Item frames played at a time from what's held.
pub(crate) const STRETCH: i64 = 1024;
/// Room for the take to work in ([`TunedTake::render`]).
const SCRATCH: usize = 1 << 13;
/// Channels tuned: a voice is recorded on one, now and then on two.
const CHANNELS: usize = 2;

/// What plays a clip's recording tuned, and the room it does it in.
#[derive(Debug, Clone)]
pub struct Tuned {
    pub take: Arc<dyn TunedTake>,
    pub room: Arc<Room>,
}

impl PartialEq for Tuned {
    fn eq(&self, other: &Tuned) -> bool {
        Arc::ptr_eq(&self.take, &other.take)
    }
}

/// Room for a track's tuned clips, made on the control side.
#[derive(Debug)]
pub struct Room(Mutex<Held>);

impl Room {
    pub fn new() -> Room {
        let room = Room(Mutex::new(Held {
            channels: std::array::from_fn(|_| vec![0.0; HELD].into_boxed_slice()),
            scratch: vec![0.0; SCRATCH].into_boxed_slice(),
            from: 0,
            until: 0,
        }));
        // Locked once here: on macOS the first lock of a std mutex allocates.
        drop(room.0.lock().unwrap_or_else(PoisonError::into_inner));
        room
    }

    /// The room, if no one's in it (never: only the player takes it).
    pub(crate) fn take(&self) -> Option<MutexGuard<'_, Held>> {
        self.0.try_lock().ok()
    }
}

impl Default for Room {
    fn default() -> Room {
        Room::new()
    }
}

/// Tuned frames, `from..until` of the content.
#[derive(Debug)]
pub(crate) struct Held {
    channels: [Box<[f32]>; CHANNELS],
    scratch: Box<[f32]>,
    from: i64,
    until: i64,
}

impl Held {
    /// Hold content frames `from..until` of `raw` as `take` plays them.
    /// False if that's more than fits.
    pub fn fill(&mut self, take: &dyn TunedTake, raw: Raw<'_>, looped: bool, (from, until): (i64, i64)) -> bool {
        let Some(count) = usize::try_from(until - from).ok().filter(|count| *count <= HELD) else {
            return false;
        };
        (self.from, self.until) = (from, until);
        let frames = raw.frames();
        for (n, channel) in self.channels.iter_mut().enumerate().take(raw.channel_count()) {
            let mut done = 0;
            while done < count {
                let at = from + done as i64;
                // The take is of the media once through: a looped clip's is
                // found in it, and read from where the clip is.
                let (within, room) = match looped && frames > 0 {
                    true => (at.rem_euclid(frames), frames - at.rem_euclid(frames)),
                    false => (at, i64::MAX),
                };
                let part = usize::try_from(room).unwrap_or(usize::MAX).min(count - done);
                take.render(within, &mut channel[done..done + part], &mut self.scratch, &mut |start, into| {
                    raw.copy(n, start + at - within, looped, into);
                });
                done += part;
            }
        }
        true
    }

    /// Content frame `at` on `channel`: silence outside what's held.
    pub fn get(&self, at: i64, channel: usize) -> f32 {
        if at < self.from || at >= self.until {
            return 0.0;
        }
        self.channels.get(channel).map_or(0.0, |held| held[(at - self.from) as usize])
    }
}

/// How many of a media's channels are tuned.
pub(crate) fn channels(count: usize) -> usize {
    count.min(CHANNELS)
}

/// The recording as it is.
#[derive(Clone, Copy)]
pub(crate) enum Raw<'a> {
    Resident(&'a Decoded),
    Window(&'a Window),
}

impl Raw<'_> {
    pub fn frames(self) -> i64 {
        match self {
            Raw::Resident(media) => media.frames() as i64,
            Raw::Window(window) => window.frames() as i64,
        }
    }

    pub fn channel_count(self) -> usize {
        match self {
            Raw::Resident(media) => media.channel_count(),
            Raw::Window(window) => window.channel_count(),
        }
    }

    /// `channel`'s frames from content frame `from` on into `into`: silence
    /// outside the media, and where a window hasn't read them yet (counted).
    fn copy(self, channel: usize, from: i64, looped: bool, into: &mut [f32]) {
        into.fill(0.0);
        let frames = self.frames();
        let (first, last) = match (self, looped) {
            (Raw::Resident(_), true) => (from, from + into.len() as i64),
            (Raw::Window(_), true) => (from.max(0), from + into.len() as i64),
            (_, false) => (from.max(0), (from + into.len() as i64).min(frames)),
        };
        if first >= last || frames == 0 {
            return;
        }
        let into = &mut into[(first - from) as usize..(last - from) as usize];
        match self {
            Raw::Resident(media) => {
                let samples = media.channel(channel);
                into.iter_mut()
                    .zip(first..)
                    .for_each(|(x, at)| *x = samples.get(at.rem_euclid(frames) as usize).copied().unwrap_or(0.0));
            }
            Raw::Window(window) => {
                // Offline, a waiting window waits for its frames.
                let Some(reading) = window.read_waiting(first as u64, last as u64) else {
                    return window.missed();
                };
                into.iter_mut()
                    .zip(first as u64..)
                    .for_each(|(x, at)| *x = reading.sample(at, channel));
                if !reading.kept() {
                    window.missed();
                }
            }
        }
    }
}
