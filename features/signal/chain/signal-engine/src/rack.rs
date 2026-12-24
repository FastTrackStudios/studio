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

use signal::{FADE_MS, TAIL_SECONDS};

/// How many rigs the rack holds.
pub const SEATS: usize = 16;

/// Below this a rig let go of is done ringing (about −100 dBFS).
const QUIET: f32 = 1e-5;
/// Once it has been for this long: between two repeats of a delay it's as
/// quiet.
const QUIET_SECONDS: f64 = 2.5;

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
    /// How far into the fade it is: 0 silent, the fade's length full.
    faded: u32,
    /// Frames it has rung since it was let go of.
    rung: u32,
    /// The last of them it was quiet for.
    quiet: u32,
    /// It is run: sounding, fading, or ringing on.
    running: bool,
}

/// The rack, from the control side.
pub struct Rack {
    ends: Mutex<Ends>,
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
            faded: 0,
            rung: 0,
            quiet: 0,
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
    fade: u32,
    tail: u32,
    quiet: u32,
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
    let work = || vec![0.0; max_frames.max(1) as usize];
    let player = RackPlayer {
        slots: Vec::with_capacity(SEATS),
        joins: joined,
        returns: returned,
        fade: ((f64::from(rate) * FADE_MS / 1000.0) as u32).max(1),
        tail: (f64::from(rate) * TAIL_SECONDS) as u32,
        quiet: (f64::from(rate) * QUIET_SECONDS) as u32,
        input: work(),
        left: work(),
        right: work(),
    };
    (
        Rack {
            ends: Mutex::new(Ends { joins, returns, taken: 0 }),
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
            if on {
                slot.running = true;
                (slot.rung, slot.quiet) = (0, 0);
            }
            if !slot.running {
                continue;
            }
            let (work, out_left, out_right) = (&mut self.input[..frames], &mut self.left[..frames], &mut self.right[..frames]);
            let target = if on { self.fade } else { 0 };
            if slot.faded == target {
                if on {
                    work.copy_from_slice(input);
                } else {
                    work.fill(0.0);
                }
            } else {
                for (to, from) in work.iter_mut().zip(input) {
                    slot.faded = if on {
                        (slot.faded + 1).min(target)
                    } else {
                        slot.faded.saturating_sub(1)
                    };
                    *to = from * gain(slot.faded, self.fade);
                }
            }
            (slot.play)(work, out_left, out_right);
            let mut loudest = 0.0_f32;
            for (to, from) in left.iter_mut().zip(&*out_left).chain(right.iter_mut().zip(&*out_right)) {
                *to += from;
                loudest = loudest.max(from.abs());
            }
            if !on && slot.faded == 0 {
                slot.rung = slot.rung.saturating_add(frames as u32);
                slot.quiet = if loudest < QUIET {
                    slot.quiet.saturating_add(frames as u32)
                } else {
                    0
                };
                slot.running = slot.quiet < self.quiet && slot.rung < self.tail;
            }
        }
    }
}

/// The instrument's gain `faded` frames into a fade of `fade` (equal power).
fn gain(faded: u32, fade: u32) -> f32 {
    if faded >= fade {
        return 1.0;
    }
    (f64::from(faded) / f64::from(fade) * std::f64::consts::FRAC_PI_2).sin() as f32
}
