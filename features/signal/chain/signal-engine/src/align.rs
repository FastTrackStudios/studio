//! Lanes side by side, kept in time with each other: what a block holds its
//! sound back by (a lookahead, an oversampler) is waited for in the lanes
//! that meet it, or the two would comb where they're summed.

use audio::AudioBuffer;

/// The longest a lane waits, frames (a third of a second at 48 kHz): past
/// what a rig could be played through, a linear-phase EQ at High included.
pub const LONGEST: usize = 16_384;
/// A wait that changes (a block switched off) crosses over in this many frames.
const CROSS: u32 = 256;

/// One way out of a lane, its sound held back as long as is asked.
/// Its memory is made once; [`add`](Self::add) is real-time safe.
pub struct Wait {
    /// The last [`LONGEST`] frames of each side, round and round.
    held: [Vec<f32>; 2],
    /// Where the next frame goes.
    at: usize,
    /// How many frames are held: what is older than these is silence.
    filled: usize,
    wait: usize,
    /// The wait being left, and the frames until it is.
    leaving: usize,
    cross: u32,
}

impl Wait {
    /// For a lane with others beside it (`met`); one alone waits for none.
    pub fn new(met: bool) -> Wait {
        let frames = if met { LONGEST } else { 0 };
        Wait {
            held: [vec![0.0; frames], vec![0.0; frames]],
            at: 0,
            filled: 0,
            wait: 0,
            leaving: 0,
            cross: 0,
        }
    }

    /// Nothing held any more: the lane starts again.
    pub fn clear(&mut self) {
        (self.filled, self.cross) = (0, 0);
    }

    /// `from`, `wait` frames late, times `gain`, added into `into`.
    pub fn add(&mut self, wait: usize, from: &AudioBuffer, into: &mut AudioBuffer, gain: f32, frames: usize) {
        if self.held[0].is_empty() {
            return;
        }
        let wait = wait.min(LONGEST - 1);
        if self.filled == 0 {
            (self.wait, self.cross) = (wait, 0);
        } else if wait != self.wait && self.cross == 0 {
            (self.leaving, self.wait, self.cross) = (self.wait, wait, CROSS);
        }
        let last = from.channels().saturating_sub(1);
        for (n, to) in into.channels_mut().enumerate().take(2) {
            let from = &from.channel(n.min(last))[..frames];
            let held = &mut self.held[n];
            let (mut at, mut filled, mut cross) = (self.at, self.filled, self.cross);
            for (to, from) in to[..frames].iter_mut().zip(from) {
                held[at] = *from;
                filled = (filled + 1).min(LONGEST);
                let back = |wait: usize| {
                    if wait < filled {
                        held[(at + LONGEST - wait) % LONGEST]
                    } else {
                        0.0
                    }
                };
                let mut sample = back(self.wait);
                if cross > 0 {
                    let left = cross as f32 / CROSS as f32;
                    sample += (back(self.leaving) - sample) * left;
                    cross -= 1;
                }
                *to += sample * gain;
                at = (at + 1) % LONGEST;
            }
        }
        self.at = (self.at + frames) % LONGEST;
        self.filled = (self.filled + frames).min(LONGEST);
        self.cross = self.cross.saturating_sub(u32::try_from(frames).unwrap_or(u32::MAX));
    }
}
