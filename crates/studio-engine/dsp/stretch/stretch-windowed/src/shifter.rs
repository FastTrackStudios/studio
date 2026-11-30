// This file is an altered Rust port of WDL's simple_pitchshift.h
// (`WDL_SimplePitchShifter`). It is not the original software: it was
// translated to Rust and changed (see the module docs) by FastTrack Studios.
//
// WDL, Copyright (C) Cockos Incorporated. simple_pitchshift.h carries no
// notice of its own; WDL is distributed under these terms:
//
//     This software is provided 'as-is', without any express or implied
//     warranty.  In no event will the authors be held liable for any damages
//     arising from the use of this software.
//
//     Permission is granted to anyone to use this software for any purpose,
//     including commercial applications, and to alter it and redistribute it
//     freely, subject to the following restrictions:
//
//     1. The origin of this software must not be misrepresented; you must not
//        claim that you wrote the original software. If you use this software
//        in a product, an acknowledgment in the product documentation would be
//        appreciated but is not required.
//     2. Altered source versions must be plainly marked as such, and must not be
//        misrepresented as being the original software.
//     3. This notice may not be removed or altered from any source distribution.
//
//     You may also distribute this software under the LGPL v2 or later.

//! WDL's simple windowed pitch shifter, and its tempo change on top.
//!
//! Pitch: the input runs through a circular buffer of one window
//! (`bsize`) that a read head crosses at `shift` times the write speed;
//! where the head catches the writer (or is caught), it jumps by the fade
//! length (`olsize`) and crossfades across the jump. Tempo: the input is
//! shifted by `shift / tempo` and resampled (linearly) by `tempo`, which
//! brings the pitch back to `shift` and the length to `1 / tempo`.
//!
//! Deviations from WDL:
//! - Buffers are made once ([`Shifter::new`]), for one sample rate and
//!   window; [`Shifter::buffer_done`] allocates nothing and the output
//!   queue is a ring of fixed capacity.
//! - The tempo path runs at tempo 1 too. It is WDL's only path that skips
//!   the window's half-length of latency (`m_latpos`); at tempo 1 WDL
//!   took the plain path and left the output that much late.
//! - Two channels, `f32` samples, `f64` arithmetic.

use std::collections::VecDeque;

/// WDL's `GetSizes` tables.
const WINDOWS_MS: [u32; 12] = [50, 75, 100, 150, 225, 300, 40, 30, 20, 10, 5, 3];
const DIVS: [u32; 4] = [2, 3, 5, 7];

/// WDL's `GetSizes`: quality `qv` as (window ms, fade ms), and whether it
/// is one of the listed qualities.
pub fn sizes(qv: usize) -> (u32, u32, bool) {
    let wd = qv / DIVS.len();
    let listed = wd < WINDOWS_MS.len();
    let ws = WINDOWS_MS[if listed { wd } else { 0 }];
    let os = (ws / DIVS[qv % DIVS.len()]).max(1);
    (ws, os, listed)
}

/// Input frames one [`Shifter::buffer_done`] takes at most.
pub const MAX_INPUT: usize = 256;
/// The slowest tempo (output frames per input frame is its inverse).
pub const MIN_TEMPO: f64 = 0.125;
pub const MAX_TEMPO: f64 = 8.0;

pub struct Shifter {
    bsize: usize,
    olsize: usize,
    /// The window, interleaved stereo.
    psbuf: Vec<f32>,
    pspos: f64,
    writepos: usize,
    latpos: usize,
    tempo_fracpos: f64,
    /// The pitch-shifted input (at the input's rate) after the last frame
    /// of the block before, interleaved: WDL's `m_rsbuf`.
    rsbuf: Vec<f32>,
    /// The output, ready.
    queue: VecDeque<[f32; 2]>,
}

impl Shifter {
    /// A shifter at `sample_rate`, with WDL's quality `qv` (0 is a 50 ms
    /// window with a 25 ms fade).
    pub fn new(sample_rate: f64, qv: usize) -> Self {
        let (ws, os, _) = sizes(qv);
        let bsize = ((f64::from(ws) * 0.001 * sample_rate) as usize).clamp(16, 128 * 1024);
        let olsize = ((f64::from(os) * 0.001 * sample_rate) as usize).clamp(1, bsize / 2);
        // A block's output, `MAX_INPUT / MIN_TEMPO + 128`, on top of a
        // request's worth already queued.
        let queue = (MAX_INPUT as f64 / MIN_TEMPO) as usize + 128 + 4096;
        let mut shifter = Self {
            bsize,
            olsize,
            psbuf: vec![0.0; bsize * 2],
            pspos: 0.0,
            writepos: 0,
            latpos: 0,
            tempo_fracpos: 0.0,
            rsbuf: vec![0.0; (MAX_INPUT + 1) * 2],
            queue: VecDeque::with_capacity(queue),
        };
        shifter.reset();
        shifter
    }

    /// The window and fade, frames.
    pub const fn window(&self) -> (usize, usize) {
        (self.bsize, self.olsize)
    }

    /// WDL's `Reset`: silence, the read head half a window behind.
    pub fn reset(&mut self) {
        self.psbuf.fill(0.0);
        self.pspos = (self.bsize / 2) as f64;
        self.writepos = 0;
        self.latpos = 0;
        self.tempo_fracpos = 0.0;
        self.rsbuf[..2].fill(0.0);
        self.queue.clear();
    }

    /// Output frames ready.
    pub fn available(&self) -> usize {
        self.queue.len()
    }

    /// WDL's `GetSamples`: up to `left.len()` frames out; how many.
    pub fn get_samples(&mut self, left: &mut [f32], right: &mut [f32]) -> usize {
        let mut n = 0;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let Some([a, b]) = self.queue.pop_front() else {
                break;
            };
            (*l, *r) = (a, b);
            n += 1;
        }
        n
    }

    /// WDL's `BufferDone`: `input` (interleaved stereo, at most
    /// [`MAX_INPUT`] frames) shifted by `shift` (a frequency ratio) and
    /// played at `tempo` (input frames per output frame), onto the queue.
    pub fn buffer_done(&mut self, input: &[f32], shift: f64, tempo: f64) {
        let filled = (input.len() / 2).min(MAX_INPUT);
        if filled == 0 {
            return;
        }
        let tempo = tempo.clamp(MIN_TEMPO, MAX_TEMPO);
        let itempo = 1.0 / tempo;
        // Shift by shift/tempo into rsbuf, after its saved frame.
        self.pitch_shift_block(&input[..filled * 2], shift * itempo, filled);

        let mut fp = self.tempo_fracpos;
        let half = self.bsize / 2;
        if self.latpos < half {
            let a = (half - self.latpos).min(filled);
            self.latpos += a;
            fp += a as f64;
        }

        // Resample rsbuf (filled + 1 frames, the saved one first) by tempo.
        let bufi = &self.rsbuf;
        loop {
            let rdpos = fp.floor();
            let idx = rdpos as usize;
            if idx >= filled {
                break;
            }
            let frac = fp - rdpos;
            let (i, j) = (idx * 2, idx * 2 + 2);
            let l = f64::from(bufi[i]) * (1.0 - frac) + f64::from(bufi[j]) * frac;
            let r = f64::from(bufi[i + 1]) * (1.0 - frac) + f64::from(bufi[j + 1]) * frac;
            if self.queue.len() < self.queue.capacity() {
                self.queue.push_back([l as f32, r as f32]);
            }
            fp += tempo;
        }
        // Save the last frame for the next block's interpolation.
        let last = filled * 2;
        self.rsbuf.copy_within(last..last + 2, 0);
        self.tempo_fracpos = fp - fp.floor();
    }

    /// WDL's `PitchShiftBlock`: `filled` frames of `input` through the
    /// window at `pitch`, into `rsbuf[2..]`.
    fn pitch_shift_block(&mut self, input: &[f32], pitch: f64, filled: usize) {
        let (bsize, olsize) = (self.bsize, self.olsize);
        let iolsize = 1.0 / olsize as f64;
        let psbuf = &mut self.psbuf;
        let out = &mut self.rsbuf[2..];
        let mut pspos = self.pspos;
        let mut writepos = self.writepos;
        let bsizench = bsize * 2;
        let olsizench = olsize * 2;

        for k in 0..filled {
            let ipos1f = pspos.floor();
            let frac0 = pspos - ipos1f;
            let ipos1 = (ipos1f as usize).min(bsize - 1) * 2;
            let mut ipos2 = ipos1 + 2;
            if ipos2 >= bsizench {
                ipos2 = 0;
            }
            let read = |at: usize, at2: usize, ch: usize| {
                f64::from(psbuf[at + ch]) * (1.0 - frac0) + f64::from(psbuf[at2 + ch]) * frac0
            };
            let mut o = [read(ipos1, ipos2, 0), read(ipos1, ipos2, 1)];

            let mut tv = pspos;
            let wp = writepos as f64;
            let ol = olsize as f64;
            let fade = if pitch >= 1.0 {
                if tv > wp {
                    tv -= bsize as f64;
                }
                (tv >= wp - ol && tv < wp).then(|| {
                    let jump = tv + pitch >= wp;
                    ((wp - tv) * iolsize, jump)
                })
            } else {
                if tv < wp {
                    tv += bsize as f64;
                }
                (tv >= wp && tv < wp + ol).then(|| {
                    // WDL: "this is wrong, but blehhh?"
                    let jump = tv + pitch < wp + 1.0;
                    ((tv - wp) * iolsize, jump)
                })
            };
            if let Some((tfrac, jump)) = fade {
                let mut tmp = ipos1 + olsizench;
                if tmp >= bsizench {
                    tmp -= bsizench;
                }
                let mut tmp2 = tmp + 2;
                if tmp2 >= bsizench {
                    tmp2 = 0;
                }
                for (ch, v) in o.iter_mut().enumerate() {
                    *v = *v * tfrac + (1.0 - tfrac) * read(tmp, tmp2, ch);
                }
                if jump {
                    pspos += ol;
                }
            }

            pspos += pitch;
            if pspos >= bsize as f64 {
                pspos -= bsize as f64;
            }
            // A jump past the end (a big pitch), wrapped like the rest.
            while pspos >= bsize as f64 {
                pspos -= bsize as f64;
            }

            out[k * 2] = o[0] as f32;
            out[k * 2 + 1] = o[1] as f32;
            psbuf[writepos * 2] = input[k * 2];
            psbuf[writepos * 2 + 1] = input[k * 2 + 1];
            writepos += 1;
            if writepos >= bsize {
                writepos = 0;
            }
        }
        self.pspos = pspos;
        self.writepos = writepos;
    }
}
