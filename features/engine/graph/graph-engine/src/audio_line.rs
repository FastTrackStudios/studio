//! A connection's sound, delayed for compensation, that changes its delay
//! without a click: the old engine's rule (`render/pdc.rs`, `Delay::change`,
//! after Ardour's `DelayLine`). In the block its delay changes:
//!
//! - **Longer**: what is in the line plays out (with the input's first
//!   frames, if the line is shorter than a fade), its end faded out, then
//!   silence, then the input faded in.
//! - **Shorter**: the old line crossfades into the new over the block's
//!   first frames; the frames between them are never heard.
//!
//! Every fade is [`FADE`] frames (or the block, if it is shorter). All its
//! memory is made on the control side: the line as long as the new delay,
//! room for the old line's sound, the crossfade's, the block's output. The
//! real-time side copies into them and frees nothing.

use audio::{Audio, AudioBuffer};
use processor::{Format, PortBuffer};

/// How long a delay that changes fades, frames (Ardour's `FADE_LEN`, the
/// old engine's).
pub const FADE: usize = 128;

/// A connection's sound, `delay` frames late.
pub(crate) struct AudioLine {
    delay: usize,
    /// One ring per channel, `delay` long, written at `at`.
    ring: Vec<Vec<f32>>,
    at: usize,
    /// A change from another delay, waiting for its first block.
    change: Option<Change>,
    /// The delayed block, handed to the input it feeds.
    out: PortBuffer,
}

/// What a change needs from the line it replaces.
struct Change {
    was: usize,
    /// The old line's sound, oldest first (`held` frames of it), room for a
    /// fade of input beside it.
    line: Vec<Vec<f32>>,
    held: usize,
    /// What the old line would have played over the fade.
    from: Vec<Vec<f32>>,
}

impl AudioLine {
    /// A line `delay` frames long, silent. Control side.
    pub(crate) fn new(delay: u32, format: &Format) -> AudioLine {
        let channels = usize::from(format.channels);
        AudioLine {
            delay: delay as usize,
            ring: vec![vec![0.0; delay as usize]; channels],
            at: 0,
            change: None,
            out: PortBuffer::new(processor::Kind::of::<Audio>(), format),
        }
    }

    /// A line `delay` frames long that takes over from one `was` frames
    /// long ([`take_over`](Self::take_over)), its change made in its first
    /// block. Control side.
    pub(crate) fn changing(was: u32, delay: u32, format: &Format) -> AudioLine {
        if was == delay {
            return AudioLine::new(delay, format);
        }
        let channels = usize::from(format.channels);
        let room = (was as usize + FADE).max(delay as usize);
        AudioLine {
            change: Some(Change {
                was: was as usize,
                line: vec![vec![0.0; room]; channels],
                held: 0,
                from: vec![vec![0.0; FADE]; channels],
            }),
            ..AudioLine::new(delay, format)
        }
    }

    /// Start at its delay, silent, with no change: what it replaces never
    /// played. Real-time safe.
    pub(crate) fn settle(&mut self) {
        if let Some(change) = &mut self.change {
            change.held = usize::MAX;
        }
    }

    /// Take the sound `old` still holds, to change from. Real-time safe.
    pub(crate) fn take_over(&mut self, old: &AudioLine) {
        let Some(change) = &mut self.change else { return };
        let held = old.delay.min(change.was);
        for (into, ring) in change.line.iter_mut().zip(&old.ring) {
            // Oldest first: from where the old line would write next.
            for (k, sample) in into.iter_mut().take(held).enumerate() {
                *sample = ring.get((old.at + k) % old.delay.max(1)).copied().unwrap_or(0.0);
            }
        }
        change.held = held;
    }

    /// `source`'s first `frames` frames, as late as the line is: what the
    /// input it feeds gets. Real-time safe.
    pub(crate) fn run(&mut self, source: &PortBuffer, frames: u32) -> &PortBuffer {
        let frames = frames as usize;
        let (Some(src), Some(out)) = (source.get::<Audio>(), self.out.get_mut::<Audio>()) else {
            return &self.out;
        };
        let frames = frames.min(src.frames()).min(out.frames());
        match self.change.as_mut().filter(|change| change.held != usize::MAX) {
            Some(change) => {
                change_into(change, src, out, &mut self.ring, self.delay, frames);
                self.at = if self.delay == 0 { 0 } else { frames % self.delay };
                // Made: its memory stays, freed with the line on the control side.
                change.held = usize::MAX;
            }
            None => {
                delay(src, out, &mut self.ring, self.delay, self.at, frames);
                if self.delay > 0 {
                    self.at = (self.at + frames) % self.delay;
                }
            }
        }
        &self.out
    }
}

/// One block through rings `delay` long, written from `at`.
fn delay(src: &AudioBuffer, out: &mut AudioBuffer, ring: &mut [Vec<f32>], delay: usize, at: usize, frames: usize) {
    for (channel, ring) in ring.iter_mut().enumerate().take(out.channels()) {
        let input = src.channel(channel.min(src.channels().saturating_sub(1)));
        let output = out.channel_mut(channel);
        if delay == 0 {
            output[..frames].copy_from_slice(&input[..frames]);
            continue;
        }
        transfer(&input[..frames], &mut output[..frames], ring, at);
    }
}

/// Read the history once in timeline order. When a whole delay fits
/// inside this block the rest comes straight from the input, and only
/// the last delay's worth of frames needs to be kept.
fn transfer(input: &[f32], output: &mut [f32], ring: &mut [f32], at: usize) {
    let frames = input.len();
    let delay = ring.len();
    let held = frames.min(delay);
    let first = held.min(delay - at);
    output[..first].copy_from_slice(&ring[at..at + first]);
    output[first..held].copy_from_slice(&ring[..held - first]);
    output[held..].copy_from_slice(&input[..frames - held]);

    let keep = &input[frames - held..];
    let start = if frames <= delay { at } else { (at + frames) % delay };
    let first = held.min(delay - start);
    ring[start..start + first].copy_from_slice(&keep[..first]);
    ring[..held - first].copy_from_slice(&keep[first..]);
}

/// The ramp up over a fade: frame `k` of `of`, never 0 and never 1.
fn ramp(k: usize, of: usize) -> f32 {
    (k + 1) as f32 / (of + 1) as f32
}

/// The block the delay changes in, from `change.was` frames to `delay`:
/// the old engine's `Delay::change`, a channel at a time, in the memory
/// made for it.
fn change_into(change: &mut Change, src: &AudioBuffer, out: &mut AudioBuffer, ring: &mut [Vec<f32>], delay: usize, frames: usize) {
    let fade = FADE.min(frames);
    let (was, held) = (change.was, change.held.min(change.was));
    for (channel, ring) in ring.iter_mut().enumerate().take(out.channels()) {
        let input = src.channel(channel.min(src.channels().saturating_sub(1)));
        let (Some(line), Some(from)) = (change.line.get_mut(channel), change.from.get_mut(channel)) else {
            continue;
        };
        // A line that hadn't filled yet held silence before its sound.
        line.copy_within(0..held, was - held);
        line[..was - held].fill(0.0);
        let output = out.channel_mut(channel);
        if delay > was {
            // Longer: the old sound plays out, its end faded, then
            // silence, then the input faded in.
            let add = fade.saturating_sub(was).min(delay - was);
            line[was..was + add].copy_from_slice(&input[..add]);
            let n = was + add;
            let out_len = n.min(fade);
            for k in 0..out_len {
                line[n - out_len + k] *= 1.0 - ramp(k, out_len);
            }
            ring[..n].copy_from_slice(&line[..n]);
            ring[n..delay].fill(0.0);
            let mut at = 0;
            for f in 0..frames {
                let g = if f < fade { ramp(f, fade) } else { 1.0 };
                output[f] = ring[at];
                ring[at] = input[f] * g;
                at = (at + 1) % delay;
            }
            continue;
        }
        // Shorter: what the old line would have played over the fade…
        for f in 0..fade {
            from[f] = if f < was { line[f] } else { input[f - was] };
        }
        // …crossfaded into the new line: the old one's newest `delay` frames.
        if delay == 0 {
            output[..frames].copy_from_slice(&input[..frames]);
        } else {
            ring[..delay].copy_from_slice(&line[was - delay..was]);
            let mut at = 0;
            for f in 0..frames {
                output[f] = ring[at];
                ring[at] = input[f];
                at = (at + 1) % delay;
            }
        }
        for f in 0..fade {
            let g = ramp(f, fade);
            output[f] = (1.0 - g) * from[f] + g * output[f];
        }
    }
}

#[cfg(test)]
mod tests;
