//! Lanes side by side, kept in time with each other: what a block holds its
//! sound back by (a lookahead, an oversampler) is waited for in the lanes
//! that meet it, or the two would comb where they're summed. And patches
//! and switches kept in time with the tracks beside the rig, where the mix
//! waits for it ([`Wait::hold`]).

use audio::AudioBuffer;

/// The longest a lane waits, frames (a third of a second at 48 kHz): past
/// what a rig could be played through, a linear-phase EQ at High included.
pub const LONGEST: usize = 16_384;
/// A wait that changes (a block switched off) crosses over in this many frames.
const CROSS: u32 = 256;

/// One way out of a lane, its sound held back as long as is asked.
/// Its memory is made once; [`add`](Self::add) and [`hold`](Self::hold) are
/// real-time safe.
pub struct Wait {
    /// The last frames of each side, round and round: a power of two of them,
    /// or none.
    held: [Vec<f32>; 2],
    /// Where the next frame goes.
    at: usize,
    /// How many frames are held: what is older than these is silence.
    filled: usize,
    wait: usize,
    /// The wait being left, and the frames until it is.
    leaving: usize,
    cross: u32,
    /// The frames until nothing but silence is held.
    sounding: usize,
}

impl Wait {
    /// For a lane with others beside it (`met`); one alone waits for none.
    pub fn new(met: bool) -> Wait {
        Wait::up_to(if met { LONGEST - 1 } else { 0 })
    }

    /// For waits of up to `most` frames; of 0, it holds nothing.
    pub fn up_to(most: usize) -> Wait {
        let frames = if most == 0 { 0 } else { (most + 1).next_power_of_two() };
        Wait {
            held: [vec![0.0; frames], vec![0.0; frames]],
            at: 0,
            filled: 0,
            wait: 0,
            leaving: 0,
            cross: 0,
            sounding: 0,
        }
    }

    /// Whether only silence is held: waiting or not, nothing more comes out.
    pub const fn is_silent(&self) -> bool {
        self.sounding == 0
    }

    /// Nothing held any more: the lane starts again.
    pub fn clear(&mut self) {
        (self.filled, self.cross, self.sounding) = (0, 0, 0);
    }

    /// `sound` itself `wait` frames late, in place. While nothing waits it
    /// is left as it is, bit for bit.
    pub fn hold(&mut self, wait: usize, sound: &mut AudioBuffer, frames: usize) {
        if self.held[0].is_empty() {
            return;
        }
        self.ask(wait);
        let mask = self.held[0].len() - 1;
        let waits = self.wait > 0 || self.cross > 0;
        let mut silent = true;
        for (n, sound) in sound.channels_mut().enumerate().take(2) {
            let (mut at, mut filled, mut cross) = (self.at, self.filled, self.cross);
            for sample in &mut sound[..frames] {
                let held = &mut self.held[n];
                held[at] = *sample;
                silent &= *sample == 0.0;
                filled = (filled + 1).min(mask + 1);
                if waits {
                    *sample = late(held, (at, filled), (self.wait, self.leaving), cross);
                    cross = cross.saturating_sub(1);
                }
                at = (at + 1) & mask;
            }
        }
        self.sounding = if silent { self.sounding.saturating_sub(frames) } else { mask + 1 };
        self.pass(frames);
    }

    /// From here on, `wait` frames: crossed over to, unless nothing is held.
    fn ask(&mut self, wait: usize) {
        let wait = wait.min(self.held[0].len() - 1);
        if self.filled == 0 {
            (self.wait, self.cross) = (wait, 0);
        } else if wait != self.wait && self.cross == 0 {
            (self.leaving, self.wait, self.cross) = (self.wait, wait, CROSS);
        }
    }

    fn pass(&mut self, frames: usize) {
        let len = self.held[0].len();
        self.at = (self.at + frames) & (len - 1);
        self.filled = (self.filled + frames).min(len);
        self.cross = self.cross.saturating_sub(u32::try_from(frames).unwrap_or(u32::MAX));
    }

    /// `from`, `wait` frames late, times `gain`, added into `into`.
    pub fn add(&mut self, wait: usize, from: &AudioBuffer, into: &mut AudioBuffer, gain: f32, frames: usize) {
        if self.held[0].is_empty() {
            return;
        }
        self.ask(wait);
        let mask = self.held[0].len() - 1;
        let last = from.channels().saturating_sub(1);
        for (n, to) in into.channels_mut().enumerate().take(2) {
            let from = &from.channel(n.min(last))[..frames];
            let held = &mut self.held[n];
            let (mut at, mut filled, mut cross) = (self.at, self.filled, self.cross);
            for (to, from) in to[..frames].iter_mut().zip(from) {
                held[at] = *from;
                filled = (filled + 1).min(mask + 1);
                *to += late(held, (at, filled), (self.wait, self.leaving), cross) * gain;
                cross = cross.saturating_sub(1);
                at = (at + 1) & mask;
            }
        }
        self.pass(frames);
    }
}

/// The sample `wait` frames before the one at `at`, of `filled` held;
/// `cross` frames from there, still partly the one `leaving` frames before.
fn late(held: &[f32], (at, filled): (usize, usize), (wait, leaving): (usize, usize), cross: u32) -> f32 {
    let back = |wait: usize| {
        if wait < filled {
            held[(at + held.len() - wait) & (held.len() - 1)]
        } else {
            0.0
        }
    };
    let sample = back(wait);
    if cross == 0 {
        return sample;
    }
    sample + (back(leaving) - sample) * (cross as f32 / CROSS as f32)
}
