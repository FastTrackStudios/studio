//! Several rigs on one device: a rack every open rig has a seat in, their
//! sounds summed. A rig sounds or it doesn't ([`Seat::sound`]); the one let
//! go of keeps its delays and reverbs ringing while the next plays, so
//! going from one to another has no gap and no click.
//!
//! - **A switch** fades the instrument out of one rig's input and into the
//!   other's over [`signal::FADE_MS`] (equal power), as a patch switch does
//!   inside a rig ([`crate::patches`]). Turned back in the middle, it goes
//!   on from where it is.
//! - **A rig let go of** runs on silence until it's quiet, or for
//!   [`signal::TAIL_SECONDS`]; then it isn't run at all, and costs nothing.
//! - **A seat** is taken and given up from the control side ([`Rack::join`],
//!   dropping the [`Seat`]), through rings: the audio thread allocates,
//!   frees and locks nothing.

use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicBool, Ordering::Relaxed},
};

use crate::ringing::{Lengths, Ringing, equal_power};

/// How many rigs the rack holds.
pub const SEATS: usize = 16;

/// A rig as the rack runs it: the instrument (mono) in, left and right out,
/// all of one length. Real-time safe.
pub type Play = Box<dyn FnMut(&[f32], &mut [f32], &mut [f32]) + Send>;

/// Why a rig has no seat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Full;

impl std::fmt::Display for Full {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{SEATS} rigs are open: close one first")
    }
}

impl std::error::Error for Full {}

/// A rig in the rack.
struct Slot {
    play: Play,
    on: Arc<AtomicBool>,
    left: Arc<AtomicBool>,
    ring: Ringing,
    /// It is run: sounding, fading, or ringing on.
    running: bool,
}

/// The rack, from the control side.
pub struct Rack {
    ends: Mutex<Ends>,
    lengths: Lengths,
}

struct Ends {
    joins: rtrb::Producer<Box<Slot>>,
    returns: rtrb::Consumer<Box<Slot>>,
    /// Seats taken and not yet handed back.
    taken: usize,
}

/// A rig's seat. Dropped, the rig fades out, rings on and leaves.
pub struct Seat {
    on: Arc<AtomicBool>,
    left: Arc<AtomicBool>,
}

impl Seat {
    /// Whether the rig sounds, from the next block.
    pub fn sound(&self, on: bool) {
        self.on.store(on, Relaxed);
    }

    /// Whether it was last asked to sound.
    #[must_use]
    pub fn sounds(&self) -> bool {
        self.on.load(Relaxed)
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        self.left.store(true, Relaxed);
    }
}

impl Rack {
    /// A seat for `play`, silent until it's asked to sound.
    ///
    /// # Errors
    ///
    /// Every seat is taken.
    pub fn join(&self, play: Play) -> Result<Seat, Full> {
        self.collect();
        let mut ends = self.ends.lock().unwrap_or_else(PoisonError::into_inner);
        if ends.taken == SEATS {
            return Err(Full);
        }
        let seat = Seat {
            on: Arc::default(),
            left: Arc::default(),
        };
        let slot = Slot {
            play,
            on: seat.on.clone(),
            left: seat.left.clone(),
            ring: Ringing::new(false, &self.lengths),
            running: false,
        };
        ends.joins.push(Box::new(slot)).map_err(|_| Full)?;
        ends.taken += 1;
        Ok(seat)
    }

    /// Free the rigs that have left (on this thread). Called at each
    /// [`join`](Self::join), and now and then by whoever holds the rack.
    pub fn collect(&self) {
        let mut ends = self.ends.lock().unwrap_or_else(PoisonError::into_inner);
        while ends.returns.pop().is_ok() {
            ends.taken -= 1;
        }
    }

    /// Seats taken, those still ringing out among them.
    #[must_use]
    pub fn taken(&self) -> usize {
        self.ends.lock().unwrap_or_else(PoisonError::into_inner).taken
    }
}

/// The rack on the audio thread.
pub struct RackPlayer {
    slots: Vec<Box<Slot>>,
    joins: rtrb::Consumer<Box<Slot>>,
    returns: rtrb::Producer<Box<Slot>>,
    lengths: Lengths,
    input: Vec<f32>,
    left: Vec<f32>,
    right: Vec<f32>,
}

/// A rack at `rate` Hz, for blocks of up to `max_frames` (longer ones are
/// split): its control side and its audio side.
#[must_use]
pub fn rack(rate: u32, max_frames: u32) -> (Rack, RackPlayer) {
    let (joins, joined) = rtrb::RingBuffer::new(SEATS);
    // One more than there are seats: handing one back never fails.
    let (returned, returns) = rtrb::RingBuffer::new(SEATS + 1);
    let lengths = Lengths::at(f64::from(rate));
    let work = || vec![0.0; max_frames.max(1) as usize];
    let player = RackPlayer {
        slots: Vec::with_capacity(SEATS),
        joins: joined,
        returns: returned,
        lengths,
        input: work(),
        left: work(),
        right: work(),
    };
    (
        Rack {
            ends: Mutex::new(Ends { joins, returns, taken: 0 }),
            lengths,
        },
        player,
    )
}

impl RackPlayer {
    /// One block: `input` through every rig that sounds, summed into `left`
    /// and `right`. Real-time safe.
    pub fn process(&mut self, input: &[f32], left: &mut [f32], right: &mut [f32]) {
        let frames = input.len().min(left.len()).min(right.len());
        while self.slots.len() < SEATS
            && let Ok(slot) = self.joins.pop()
        {
            self.slots.push(slot);
        }
        let mut at = 0;
        while at < frames {
            let to = (at + self.input.len()).min(frames);
            self.run(&input[at..to], &mut left[at..to], &mut right[at..to]);
            at = to;
        }
        self.see_out();
    }

    /// The rigs that have left and are done, handed back to be freed.
    fn see_out(&mut self) {
        let mut at = 0;
        while at < self.slots.len() {
            if !self.slots[at].running && self.slots[at].left.load(Relaxed) {
                let slot = self.slots.swap_remove(at);
                if let Err(rtrb::PushError::Full(slot)) = self.returns.push(slot) {
                    // Never (the ring has room for every seat): leaked
                    // rather than freed on the audio thread.
                    std::mem::forget(slot);
                }
            } else {
                at += 1;
            }
        }
    }

    fn run(&mut self, input: &[f32], left: &mut [f32], right: &mut [f32]) {
        let frames = input.len();
        left.fill(0.0);
        right.fill(0.0);
        for slot in &mut self.slots {
            let on = slot.on.load(Relaxed) && !slot.left.load(Relaxed);
            slot.running |= on;
            if !slot.running {
                continue;
            }
            let (work, out_left, out_right) = (&mut self.input[..frames], &mut self.left[..frames], &mut self.right[..frames]);
            let lengths = &self.lengths;
            let before = slot.ring;
            let steady = before.steady(on, lengths);
            work.copy_from_slice(input);
            if !steady {
                let mut ring = before;
                work.iter_mut().for_each(|sample| *sample *= equal_power(ring.next_in(on, lengths)));
            }
            (slot.play)(work, out_left, out_right);
            let mut loudest = 0.0_f32;
            for (into, from) in [(&mut *left, &*out_left), (&mut *right, &*out_right)] {
                let mut ring = before;
                for (to, from) in into.iter_mut().zip(from) {
                    *to += from * if steady { 1.0 } else { ring.next_out(on, lengths) };
                    loudest = loudest.max(from.abs());
                }
            }
            slot.ring.pass(on, frames as u32, lengths);
            slot.ring.ran(on, frames as u32, loudest, lengths);
            if !on && (slot.ring.is_quiet(lengths) || slot.ring.is_ended()) {
                slot.running = false;
                slot.ring = Ringing::new(false, lengths);
            }
        }
    }
}
