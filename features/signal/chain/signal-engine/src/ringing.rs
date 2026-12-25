//! How something that sounds is let go of and taken up again, with no step
//! and with its delays and reverbs ringing on: a rig in the [`crate::rack`],
//! a patch and a block in [`crate::patches`].
//!
//! Its input fades, from wherever it is, to nothing or to full. Let go of,
//! it runs on silence until it has been quiet for [`QUIET_SECONDS`]; what
//! still sounds near [`signal::TAIL_SECONDS`] is faded out over
//! [`END_SECONDS`], never cut.

use signal::{FADE_MS, TAIL_SECONDS};

/// Below this it is quiet (about −100 dBFS).
const QUIET: f32 = 1e-5;
/// What's left in it is worth hearing again above this (−60 dBFS): below, it
/// may be an amp's hiss, which it always has.
const LEFT: f32 = 1e-3;
/// Quiet for this long it is done: between two repeats of a delay it's as
/// quiet.
const QUIET_SECONDS: f64 = 2.5;
/// How long a tail as long as allowed takes to fade out.
const END_SECONDS: f64 = 1.0;
/// How long what never goes quiet (feedback, an amp's hiss) is run for.
const GIVEN_UP_SECONDS: f64 = 30.0;

/// The lengths it all takes, in frames.
#[derive(Clone, Copy)]
pub(crate) struct Lengths {
    pub fade: u32,
    quiet: u32,
    tail: u32,
    end: u32,
    given_up: u32,
}

impl Lengths {
    pub fn at(hz: f64) -> Lengths {
        Lengths {
            fade: ((FADE_MS / 1000.0 * hz) as u32).max(1),
            quiet: (QUIET_SECONDS * hz) as u32,
            tail: (TAIL_SECONDS * hz) as u32,
            given_up: (GIVEN_UP_SECONDS * hz) as u32,
            end: ((END_SECONDS * hz) as u32).max(1),
        }
    }
}

/// Where it is: sounding, fading, ringing on, or not run.
#[derive(Clone, Copy)]
pub(crate) struct Ringing {
    /// How far its input is into the fade: 0 nothing, the fade's length full.
    faded: u32,
    /// The level of what it makes: 1, but for a tail being ended.
    out: f32,
    /// Its tail is ended now, over a fade: there are others to run.
    dropped: bool,
    /// Frames it has rung since its input was gone, and the last of them it
    /// was quiet for.
    rung: u32,
    quiet: u32,
    /// About how loud it has been lately.
    loud: f32,
}

impl Ringing {
    /// Its input all in (`on`) or not in at all.
    pub const fn new(on: bool, lengths: &Lengths) -> Ringing {
        Ringing {
            faded: if on { lengths.fade } else { 0 },
            out: 1.0,
            dropped: false,
            rung: 0,
            quiet: 0,
            loud: 0.0,
        }
    }

    /// Not run any more. Unless it has rung out, what is left in it comes up
    /// from silence when it's run again, never at full level at once.
    pub const fn let_go(&self, lengths: &Lengths) -> Ringing {
        let rest = Ringing::new(false, lengths);
        if self.is_quiet(lengths) {
            return rest;
        }
        Ringing {
            out: 0.0,
            loud: self.loud,
            ..rest
        }
    }

    /// Its input is all in and what it makes is at full level: nothing to
    /// work out per frame.
    pub const fn steady(&self, on: bool, lengths: &Lengths) -> bool {
        on && self.faded >= lengths.fade && self.out >= 1.0
    }

    /// How much of the input goes in at this frame, 0 to 1; then on to the
    /// next frame.
    pub fn next_in(&mut self, on: bool, lengths: &Lengths) -> f32 {
        let now = self.faded as f32 / lengths.fade as f32;
        self.faded = if on {
            (self.faded + 1).min(lengths.fade)
        } else {
            self.faded.saturating_sub(1)
        };
        now
    }

    /// The level of what it makes at this frame; then on to the next.
    pub fn next_out(&mut self, on: bool, lengths: &Lengths) -> f32 {
        let now = self.out;
        if on {
            self.out = (now + 1.0 / lengths.fade as f32).min(1.0);
        } else if self.dropped {
            self.out = (now - 1.0 / lengths.fade as f32).max(0.0);
        } else if self.rung + lengths.end >= lengths.tail {
            self.out = (now - 1.0 / lengths.end as f32).max(0.0);
        }
        now
    }

    /// `frames` on, as `frames` calls of [`Self::next_in`] and
    /// [`Self::next_out`].
    pub fn pass(&mut self, on: bool, frames: u32, lengths: &Lengths) {
        if self.steady(on, lengths) {
            return;
        }
        for _ in 0..frames {
            let _ = (self.next_in(on, lengths), self.next_out(on, lengths));
        }
    }

    /// It ran `frames`, `loudest` the loudest of them.
    pub fn ran(&mut self, on: bool, frames: u32, loudest: f32, lengths: &Lengths) {
        let kept = 1.0 - (frames as f32 / lengths.quiet as f32).min(1.0);
        self.loud = loudest.max(self.loud * kept);
        if on {
            self.dropped = false;
        }
        if on || self.faded > 0 {
            (self.rung, self.quiet) = (0, 0);
            return;
        }
        self.rung = self.rung.saturating_add(frames);
        self.quiet = if loudest < QUIET { self.quiet.saturating_add(frames) } else { 0 };
    }

    /// It has rung out: nothing is left in it.
    pub const fn is_quiet(&self, lengths: &Lengths) -> bool {
        self.quiet >= lengths.quiet
    }

    /// It has run on for so long that what it holds never ends.
    pub const fn is_given_up(&self, lengths: &Lengths) -> bool {
        self.rung >= lengths.given_up
    }

    /// Its tail was ended: silent, though something may be left in it.
    pub const fn is_ended(&self) -> bool {
        self.out <= 0.0
    }

    /// End its tail over a fade.
    pub const fn drop_tail(&mut self) {
        self.dropped = true;
    }

    pub const fn is_dropped(&self) -> bool {
        self.dropped
    }

    /// It was heard lately: stopped now, it holds that still.
    pub const fn holds_sound(&self) -> bool {
        self.loud > LEFT
    }

    /// About how loud it has been lately.
    pub const fn loud(&self) -> f32 {
        self.loud
    }
}

/// The gain of a fade `t` (0 to 1) of the way in: equal power.
pub(crate) fn equal_power(t: f32) -> f32 {
    if t >= 1.0 {
        1.0
    } else {
        (f64::from(t) * std::f64::consts::FRAC_PI_2).sin() as f32
    }
}
