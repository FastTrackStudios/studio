//! The listener's buffer inside a device's callback.
//!
//! [`speaker()`] makes three ends: [`Feed`] takes packets on whatever thread
//! the line is read on, [`Speaker`] plays them on the device's, and
//! [`Hearing`] says, to anyone, which of home's frames is leaving the
//! speakers and where the song is there. The device's thread never waits,
//! allocates or frees: packets come and go over two queues.

use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering, fence},
};

use crate::{Buffer, Packet, Played, Playout, convert::Convert, playout::Counts};

/// Packets on their way in, and out again.
const WAITING: usize = 4_096;

enum Word {
    Sound(Packet),
    Buffer(Buffer),
}

/// What is heard at one frame of the listener's own device.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Moment {
    /// The listener's device's frame, counted at home's rate.
    pub here: u64,
    /// Home's frame that's heard on it.
    pub clock: u64,
    /// The song's sample on it, how far past it, and samples of it a frame:
    /// 0 when stopped.
    pub position: f64,
    pub rate: f64,
}

/// Numbers written by one thread and read whole by any.
struct Told<const N: usize> {
    /// Odd while they're being written.
    turn: AtomicU64,
    numbers: [AtomicU64; N],
}

impl<const N: usize> Told<N> {
    fn new() -> Told<N> {
        Told {
            turn: AtomicU64::new(0),
            numbers: std::array::from_fn(|_| AtomicU64::new(0)),
        }
    }

    fn tell(&self, numbers: [u64; N]) {
        let turn = self.turn.load(Ordering::Relaxed);
        self.turn.store(turn + 1, Ordering::Relaxed);
        fence(Ordering::Release);
        self.numbers
            .iter()
            .zip(numbers)
            .for_each(|(told, number)| told.store(number, Ordering::Relaxed));
        self.turn.store(turn + 2, Ordering::Release);
    }

    /// None before anything was told.
    fn hear(&self) -> Option<[u64; N]> {
        loop {
            let turn = self.turn.load(Ordering::Acquire);
            if turn == 0 {
                return None;
            }
            let numbers = std::array::from_fn(|n| self.numbers[n].load(Ordering::Relaxed));
            fence(Ordering::Acquire);
            if turn.is_multiple_of(2) && self.turn.load(Ordering::Relaxed) == turn {
                return Some(numbers);
            }
            std::hint::spin_loop();
        }
    }
}

struct Shared {
    moment: Told<4>,
    counts: Told<11>,
}

/// Where the line's packets go.
pub struct Feed {
    words: rtrb::Producer<Word>,
    spent: rtrb::Consumer<Packet>,
}

/// The device's end.
pub struct Speaker {
    words: rtrb::Consumer<Word>,
    spent: rtrb::Producer<Packet>,
    playout: Playout,
    convert: Option<Convert>,
    shared: Arc<Shared>,
}

/// What is heard, for anyone.
#[derive(Clone)]
pub struct Hearing(Arc<Shared>);

/// A speaker for sound at `rate` frames a second. The queues are made here.
#[must_use]
pub fn speaker(rate: u32, buffer: Buffer) -> (Feed, Speaker, Hearing) {
    speaker_at(rate, rate, buffer)
}

/// The same, on a device that plays `here` frames a second and can't play
/// `rate`: converted, unless they're the same.
#[must_use]
pub fn speaker_at(rate: u32, here: u32, buffer: Buffer) -> (Feed, Speaker, Hearing) {
    let (words, heard) = rtrb::RingBuffer::new(WAITING);
    let (done, spent) = rtrb::RingBuffer::new(WAITING * 2);
    let shared = Arc::new(Shared {
        moment: Told::new(),
        counts: Told::new(),
    });
    let speaker = Speaker {
        words: heard,
        spent: done,
        playout: Playout::new(rate, buffer),
        convert: Convert::between(rate, here),
        shared: Arc::clone(&shared),
    };
    (Feed { words, spent }, speaker, Hearing(shared))
}

impl Feed {
    /// `packet` came, in its turn. Lost, and counted as home's loss, when the
    /// device has taken nothing for so long that no more fit.
    pub fn give(&mut self, packet: Packet) {
        while self.spent.pop().is_ok() {}
        // Full: the next that fits says by its clock what was lost.
        let _: Result<(), _> = self.words.push(Word::Sound(packet));
    }

    /// Longer or shorter from now on. False when it must be asked again.
    pub fn set_buffer(&mut self, buffer: Buffer) -> bool {
        self.words.push(Word::Buffer(buffer)).is_ok()
    }
}

impl Speaker {
    /// The next frames for the device, interleaved stereo; the first is its
    /// frame `here`. Real-time safe.
    pub fn fill(&mut self, here: u64, out: &mut [f32]) {
        let mut came = 0;
        while let Ok(word) = self.words.pop() {
            match word {
                Word::Sound(packet) => {
                    came += packet.frames();
                    self.playout.arrive(packet);
                }
                Word::Buffer(buffer) => self.playout.set_buffer(buffer),
            }
        }
        self.playout.asked_after(came);
        let Speaker {
            playout, spent, convert, ..
        } = self;
        let mut played = Played::default();
        let mut more = |out: &mut [f32]| {
            let these = playout.fill(out);
            if these.clock.is_some() {
                played = these;
            }
            // The feed empties its queue at every packet: it's never full.
            for packet in playout.spent() {
                let _: Result<(), _> = spent.push(packet);
            }
        };
        let (behind, ratio) = match convert {
            Some(convert) => {
                convert.fill(out, more);
                (convert.behind(), convert.ratio())
            }
            None => {
                more(out);
                (0, 1.0)
            }
        };
        let at_homes = |frame: u64| {
            if ratio == 1.0 {
                frame
            } else {
                (frame as f64 * ratio).round() as u64
            }
        };
        if let Some(clock) = played.clock {
            let clock = clock.saturating_sub(behind as u64);
            let place = played
                .place
                .map_or((0.0, 0.0), |place| (place.position - behind as f64 * place.rate, place.rate));
            let last = at_homes(here + (out.len() / 2).saturating_sub(1) as u64);
            self.shared.moment.tell([last, clock, place.0.to_bits(), place.1.to_bits()]);
        }
        let counts = self.playout.counts();
        self.shared.counts.tell([
            self.playout.held() as u64,
            counts.played,
            counts.late,
            counts.breaks,
            counts.trimmed,
            counts.padded,
            counts.repeated,
            counts.skipped,
            counts.lost,
            at_homes(here),
            counts.buffer,
        ]);
    }
}

impl Hearing {
    /// The last of home's frames that was heard, and when; none before the first.
    #[must_use]
    pub fn moment(&self) -> Option<Moment> {
        self.0.moment.hear().map(|[here, clock, position, rate]| Moment {
            here,
            clock,
            position: f64::from_bits(position),
            rate: f64::from_bits(rate),
        })
    }

    /// What has gone wrong or been put right, and the frames in hand.
    #[must_use]
    pub fn counts(&self) -> (Counts, usize) {
        let [held, played, late, breaks, trimmed, padded, repeated, skipped, lost, _, buffer] = self.0.counts.hear().unwrap_or_default();
        let counts = Counts {
            held,
            buffer,
            played,
            late,
            breaks,
            trimmed,
            padded,
            repeated,
            skipped,
            lost,
        };
        (counts, held as usize)
    }

    /// The device's frame it last played at, counted at home's rate.
    #[must_use]
    pub fn now(&self) -> u64 {
        self.0.counts.hear().map_or(0, |told| told[9])
    }
}
