//! The line against the old engine's own (`render/pdc.rs` at 6985ad98f,
//! copied below as it was, interleaved stereo): frame for frame the same,
//! through changes longer and shorter, to and from none, at block lengths
//! shorter and longer than a fade.

use audio::Audio;
use processor::{Format, Kind, PortBuffer};

use super::{AudioLine, FADE, transfer};

mod old {
    #![allow(dead_code, clippy::all)]
    /// How long a delay that changes fades, frames (Ardour's `FADE_LEN`).
    const FADE: usize = 128;

    /// A stereo delay line (interleaved), as long as its edge's delay.
    #[derive(Default)]
    pub struct Delay {
        buf: Vec<f32>,
        pos: usize,
        /// Frames of signal still inside it: it must keep running (on silence)
        /// until they are out, even on a block its track has nothing.
        hot: usize,
    }

    impl Delay {
        /// Whether signal is still inside it.
        fn hot(&self) -> bool {
            self.hot > 0
        }

        /// Whether it must run even at no delay: it holds a line (the delay it
        /// last ran at), to fade out of when the delay goes.
        fn engaged(&self) -> bool {
            self.hot > 0 || !self.buf.is_empty()
        }

        /// `src`'s first `frames` frames, `delay` frames late, into `out`.
        /// A delay that changed fades from the old line to the new
        /// ([`change`](Self::change)); it allocates then, and only then.
        pub fn run(&mut self, delay: usize, src: &[f32], out: &mut [f32], frames: usize) {
            let len = frames * 2;
            let was = self.buf.len() / 2;
            if delay != was {
                self.change(was, delay, src, out, frames);
                return;
            }
            if delay == 0 {
                out[..len].copy_from_slice(&src[..len]);
                return;
            }
            let silent = src[..len].iter().all(|s| *s == 0.0);
            if silent && self.hot == 0 {
                out[..len].fill(0.0);
                return;
            }
            // Out comes what went in `delay` frames ago, in comes `src`: a run
            // of frames at a time up to the ring's end.
            let mut done = 0;
            while done < len {
                let at = self.pos * 2;
                let run = (delay * 2 - at).min(len - done);
                out[done..done + run].copy_from_slice(&self.buf[at..at + run]);
                self.buf[at..at + run].copy_from_slice(&src[done..done + run]);
                done += run;
                self.pos += run / 2;
                if self.pos == delay {
                    self.pos = 0;
                }
            }
            self.hot = if silent { self.hot.saturating_sub(frames) } else { delay };
        }

        /// The block the delay changes in, from `was` frames to `delay`.
        /// Longer: what is in the line plays out (with the input's first
        /// frames, if the line is shorter than a fade), its end faded out,
        /// then silence, then the input faded in. Shorter: the old line
        /// crossfades into the new over the block's first frames, the frames
        /// between them never heard.
        fn change(&mut self, was: usize, delay: usize, src: &[f32], out: &mut [f32], frames: usize) {
            let fade = FADE.min(frames);
            // The old line, oldest frame first.
            let mut line = Vec::with_capacity(delay.max(was) * 2);
            line.extend_from_slice(&self.buf[self.pos * 2..]);
            line.extend_from_slice(&self.buf[..self.pos * 2]);
            let ramp = |k: usize, of: usize| (k + 1) as f32 / (of + 1) as f32;
            if delay > was {
                let add = fade.saturating_sub(was).min(delay - was);
                line.extend_from_slice(&src[..add * 2]);
                let n = line.len() / 2;
                let out_len = n.min(fade);
                for k in 0..out_len {
                    let g = 1.0 - ramp(k, out_len);
                    let f = n - out_len + k;
                    line[f * 2] *= g;
                    line[f * 2 + 1] *= g;
                }
                line.resize(delay * 2, 0.0);
                self.buf = line;
                self.pos = 0;
                for f in 0..frames {
                    let g = if f < fade { ramp(f, fade) } else { 1.0 };
                    let at = self.pos * 2;
                    out[f * 2] = self.buf[at];
                    out[f * 2 + 1] = self.buf[at + 1];
                    self.buf[at] = src[f * 2] * g;
                    self.buf[at + 1] = src[f * 2 + 1] * g;
                    self.pos = (self.pos + 1) % delay;
                }
                self.hot = delay;
                return;
            }
            // Shorter: what the old line would have played over the fade.
            let mut from = [0.0_f32; FADE * 2];
            for f in 0..fade {
                let (l, r) = if f < was {
                    (line[f * 2], line[f * 2 + 1])
                } else {
                    (src[(f - was) * 2], src[(f - was) * 2 + 1])
                };
                from[f * 2] = l;
                from[f * 2 + 1] = r;
            }
            if delay == 0 {
                out[..frames * 2].copy_from_slice(&src[..frames * 2]);
                self.buf = Vec::new();
                self.pos = 0;
                self.hot = 0;
            } else {
                // The new line: the old one's newest `delay` frames.
                self.buf = line.split_off((was - delay) * 2);
                self.pos = 0;
                for f in 0..frames {
                    let at = self.pos * 2;
                    out[f * 2] = self.buf[at];
                    out[f * 2 + 1] = self.buf[at + 1];
                    self.buf[at] = src[f * 2];
                    self.buf[at + 1] = src[f * 2 + 1];
                    self.pos = (self.pos + 1) % delay;
                }
                self.hot = delay;
            }
            for f in 0..fade {
                let g = ramp(f, fade);
                out[f * 2] = (1.0 - g) * from[f * 2] + g * out[f * 2];
                out[f * 2 + 1] = (1.0 - g) * from[f * 2 + 1] + g * out[f * 2 + 1];
            }
        }
    }
}

const FORMAT: Format = Format {
    max_frames: 512,
    channels: 2,
    events: 8,
};

/// A signal with something on every frame, different per side.
fn signal(n: usize, channel: usize) -> f32 {
    (((n * 7 + channel * 3) % 23) as f32 / 23.0 - 0.5) * if channel == 0 { 1.0 } else { 0.7 }
}

/// `blocks` blocks of `frames` through both lines, the delay `delays[b]`
/// on block `b` (a change made where it moves): every frame of both sides,
/// new and old.
fn both(delays: &[u32], frames: u32) -> (Vec<f32>, Vec<f32>) {
    let mut reference = old::Delay::default();
    let mut line: Option<AudioLine> = None;
    let (mut new, mut was_heard) = (Vec::new(), Vec::new());
    let mut source = PortBuffer::new(Kind::of::<Audio>(), &FORMAT);
    for (b, delay) in delays.iter().enumerate() {
        let start = b * frames as usize;
        let audio = source.get_mut::<Audio>().unwrap();
        for channel in 0..2 {
            for k in 0..frames as usize {
                audio.channel_mut(channel)[k] = signal(start + k, channel);
            }
        }
        // The old engine's, interleaved.
        let src: Vec<f32> = (0..frames as usize)
            .flat_map(|k| [signal(start + k, 0), signal(start + k, 1)])
            .collect();
        let mut out = vec![0.0; frames as usize * 2];
        reference.run(*delay as usize, &src, &mut out, frames as usize);
        was_heard.extend(out);
        // Ours: a line made new where the delay moves, taking the old one's sound.
        line = Some(match line.take() {
            None => {
                let mut fresh = AudioLine::changing(0, *delay, &FORMAT);
                fresh.take_over(&AudioLine::new(0, &FORMAT));
                fresh
            }
            Some(old) if old.delay != *delay as usize => {
                let mut next = AudioLine::changing(old.delay as u32, *delay, &FORMAT);
                next.take_over(&old);
                next
            }
            Some(same) => same,
        });
        let out = line.as_mut().unwrap().run(&source, frames).get::<Audio>().unwrap();
        new.extend((0..frames as usize).flat_map(|k| [out.channel(0)[k], out.channel(1)[k]]));
    }
    (new, was_heard)
}

#[test]
fn it_plays_what_the_old_engines_line_plays_through_every_kind_of_change() {
    let runs: &[&[u32]] = &[
        &[0, 0, 300, 300, 300, 40, 40, 40, 0, 0],
        &[64, 64, 1000, 1000, 1000, 1000, 1000, 2, 2, 2],
        &[5, 5, 200, 200, 120, 120, 120, 7, 7, 900, 900, 900],
        &[37, 37, 37, 0, 0, 37, 37, 37, 37],
    ];
    for delays in runs {
        for frames in [64, 128, 256, 300, 512] {
            let (new, old) = both(delays, frames);
            for (k, (new, old)) in new.iter().zip(&old).enumerate() {
                assert_eq!(
                    new.to_bits(),
                    old.to_bits(),
                    "{delays:?} at {frames} a block: sample {k}: {new} against {old}"
                );
            }
        }
    }
}

#[test]
fn a_change_never_clicks_on_a_steady_sound() {
    // A steady level: before and after, the same; across a change only the
    // fades move it, at most a fade's step a frame.
    let mut source = PortBuffer::new(Kind::of::<Audio>(), &FORMAT);
    for channel in 0..2 {
        source.get_mut::<Audio>().unwrap().channel_mut(channel)[..512].fill(0.5);
    }
    for (was, delay) in [(40, 400), (400, 40), (0, 300), (300, 0)] {
        let mut line = AudioLine::new(was, &FORMAT);
        // Filled first: the step into the line's first sound isn't a change.
        line.run(&source, 512);
        let mut heard = Vec::new();
        for _ in 0..4 {
            heard.extend_from_slice(&line.run(&source, 512).get::<Audio>().unwrap().channel(0)[..512]);
        }
        let mut next = AudioLine::changing(was, delay, &FORMAT);
        next.take_over(&line);
        for _ in 0..4 {
            heard.extend_from_slice(&next.run(&source, 512).get::<Audio>().unwrap().channel(0)[..512]);
        }
        let step = heard.windows(2).map(|pair| (pair[1] - pair[0]).abs()).fold(0.0, f32::max);
        assert!(step <= 0.5 / (FADE as f32) * 1.01, "{was} to {delay}: a step of {step}");
    }
}

#[test]
fn block_transfers_keep_every_sample_and_the_exact_ring_through_wraps_and_allocates_nothing() {
    for delay in [1, 2, 7, 31, 64, 127, 128, 129, 512, 1023, 1024, 1025, 4097] {
        let mut ring = vec![0.; delay];
        let mut reference = ring.clone();
        let mut at = 0;
        for frames in [3, 0, 32, 64, 1, 1024, 7, 511, 8192, 128, 9] {
            let input: Vec<_> = (0..frames).map(|i| (i + at + 1) as f32).collect();
            let mut output = vec![0.; frames];
            architect::rt::assert_no_alloc(|| transfer(&input, &mut output, &mut ring, at));
            for (i, sample) in input.iter().enumerate() {
                assert_eq!(output[i], reference[at]);
                reference[at] = *sample;
                at = (at + 1) % delay;
            }
            assert_eq!(ring, reference);
        }
    }
}
