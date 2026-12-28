//! A short ramp on either side of a missing stream block. The history
//! belongs to a scheduled clip, never to the window other cuts can share.

use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering::Relaxed};

use super::{AudioBuffer, Clip, Run, Source};

const RAMP: usize = 64;

/// The schedule is published by reference. Only the player updates these
/// samples, even when different workers render consecutive blocks.
pub struct Scheduled {
    pub(super) clip: Clip,
    activation: AtomicU64,
    next: AtomicI64,
    last: [AtomicU32; 2],
    remaining: AtomicU32,
    silent: AtomicBool,
}

impl Clone for Scheduled {
    fn clone(&self) -> Self {
        Self::new(self.clip.clone())
    }
}

impl Scheduled {
    pub(super) fn new(clip: Clip) -> Self {
        Self {
            clip,
            activation: AtomicU64::new(0),
            next: AtomicI64::new(i64::MIN),
            last: Default::default(),
            remaining: AtomicU32::new(0),
            silent: AtomicBool::new(false),
        }
    }

    pub(super) fn play(&self, run: &Run, out: &mut AudioBuffer, activation: u64) -> bool {
        let (from, until) = self.clip.span(run);
        if from >= until {
            return false;
        }
        let previous = self.activation.load(Relaxed);
        if previous != activation {
            self.activation.store(activation, Relaxed);
            if previous != 0
                && let super::How::Vocoder(voice) = &self.clip.how
            {
                voice.restart();
            }
        }
        let Source::Streamed(window) = &self.clip.media else {
            return self.clip.play(run, out);
        };
        // A retained schedule can return at exactly its old next frame
        // after a loop wrap. Only continue a ramp from this activation.
        let contiguous = self.next.load(Relaxed) == from && previous == activation;
        let remaining = if contiguous { self.remaining.load(Relaxed) as usize } else { 0 };
        let silent = contiguous && self.silent.load(Relaxed);
        let first = run.offset as usize + (from - run.position.0) as usize;
        let count = (until - from) as usize;
        let end = first + count;
        // Preserve overlapping takes when fading this one back in.
        let mut prior = [[0.; RAMP]; 2];
        let mut tail = [0.; 2];
        let recovery = if silent { RAMP } else { remaining };
        let fade = recovery.min(count);
        for n in 0..out.channels().min(2) {
            let samples = out.channel(n);
            prior[n][..fade].copy_from_slice(&samples[first..first + fade]);
            tail[n] = samples[end - 1];
        }
        let before = window.underruns();
        self.clip.play(run, out);
        let missing = window.underruns() != before;
        let left = if silent { remaining } else { RAMP };
        for n in 0..out.channels().min(2) {
            let samples = &mut out.channel_mut(n)[first..end];
            let last = if contiguous {
                f32::from_bits(self.last[n].load(Relaxed))
            } else {
                0.
            };
            if missing {
                // There is no new waveform to fade out. Decay the last
                // audible sample, also across blocks shorter than the ramp.
                for (i, sample) in samples.iter_mut().take(left).enumerate() {
                    *sample += last * ((left - i - 1) as f32 / left as f32);
                }
            } else {
                for (i, sample) in samples[..fade].iter_mut().enumerate() {
                    let gain = (RAMP - recovery + i) as f32 / RAMP as f32;
                    *sample = prior[n][i] + (*sample - prior[n][i]) * gain;
                    if silent && i < left {
                        *sample += last * ((left - i) as f32 / left as f32);
                    }
                }
            }
            self.last[n].store((samples[count - 1] - tail[n]).to_bits(), Relaxed);
        }
        self.silent.store(missing, Relaxed);
        self.remaining
            .store(if missing { left.saturating_sub(count) } else { recovery - fade } as u32, Relaxed);
        self.next.store(until, Relaxed);
        true
    }
}
