//! Audio as a media kind: channels of `f32` samples. Several outputs into one
//! input are summed; a delay holds samples back in a ring per channel.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{vec, vec::Vec};

use processor::{Format, Media};

/// The audio kind, for `Port::input::<Audio>(..)`.
pub struct Audio;

/// One block of audio: every channel, each as long as the longest block.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioBuffer {
    channels: usize,
    frames: usize,
    /// Channel after channel.
    samples: Vec<f32>,
}

impl AudioBuffer {
    pub fn new(channels: u16, frames: u32) -> AudioBuffer {
        let (channels, frames) = (usize::from(channels), frames as usize);
        AudioBuffer {
            channels,
            frames,
            samples: vec![0.0; channels * frames],
        }
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    /// How many frames each channel holds: the longest block.
    pub fn frames(&self) -> usize {
        self.frames
    }

    /// Channel `n`, the whole buffer long (empty if there's no such
    /// channel). Use the first `block.frames`.
    pub fn channel(&self, n: usize) -> &[f32] {
        self.samples.get(n * self.frames..(n + 1) * self.frames).unwrap_or(&[])
    }

    pub fn channel_mut(&mut self, n: usize) -> &mut [f32] {
        self.samples.get_mut(n * self.frames..(n + 1) * self.frames).unwrap_or(&mut [])
    }

    /// Every channel, one after another.
    pub fn channels_mut(&mut self) -> core::slice::ChunksExactMut<'_, f32> {
        self.samples.chunks_exact_mut(self.frames.max(1))
    }

    pub fn iter_channels(&self) -> core::slice::ChunksExact<'_, f32> {
        self.samples.chunks_exact(self.frames.max(1))
    }
}

/// A delay of a fixed number of frames: a ring per channel.
pub struct AudioDelay {
    frames: usize,
    ring: Vec<f32>,
    at: usize,
}

impl Media for Audio {
    const NAME: &'static str = "audio";
    const FAN_IN: bool = true;
    type Buffer = AudioBuffer;
    type Delay = AudioDelay;

    fn buffer(format: &Format) -> AudioBuffer {
        AudioBuffer::new(format.channels, format.max_frames)
    }

    fn clear(buffer: &mut AudioBuffer, frames: u32) {
        for channel in buffer.channels_mut() {
            channel.iter_mut().take(frames as usize).for_each(|sample| *sample = 0.0);
        }
    }

    /// Sums.
    fn merge(into: &mut AudioBuffer, from: &AudioBuffer, frames: u32) {
        for (into, from) in into.channels_mut().zip(from.iter_channels()) {
            into.iter_mut()
                .zip(from)
                .take(frames as usize)
                .for_each(|(into, from)| *into += from);
        }
    }

    const PARTS: bool = true;

    fn part(into: &mut AudioBuffer, from: &AudioBuffer, at: u32, frames: u32) {
        for (into, from) in into.channels_mut().zip(from.iter_channels()) {
            let from = from.iter().skip(at as usize).take(frames as usize);
            into.iter_mut().zip(from).for_each(|(into, from)| *into = *from);
        }
    }

    fn join(into: &mut AudioBuffer, from: &AudioBuffer, at: u32, frames: u32) {
        for (into, from) in into.channels_mut().zip(from.iter_channels()) {
            let into = into.iter_mut().skip(at as usize).take(frames as usize);
            into.zip(from).for_each(|(into, from)| *into = *from);
        }
    }

    fn delay_line(frames: u32, format: &Format) -> AudioDelay {
        AudioDelay {
            frames: frames as usize,
            ring: vec![0.0; frames as usize * usize::from(format.channels)],
            at: 0,
        }
    }

    fn delay(line: &mut AudioDelay, buffer: &mut AudioBuffer, frames: u32) {
        let length = line.frames;
        if length == 0 {
            return;
        }
        for (channel, ring) in buffer.channels_mut().zip(line.ring.chunks_exact_mut(length)) {
            let mut at = line.at;
            for sample in channel.iter_mut().take(frames as usize) {
                if let Some(held) = ring.get_mut(at) {
                    core::mem::swap(sample, held);
                }
                at = if at + 1 == length { 0 } else { at + 1 };
            }
        }
        line.at = (line.at + frames as usize) % length;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FORMAT: Format = Format {
        max_frames: 8,
        channels: 2,
        events: 0,
    };

    fn buffer(left: &[f32]) -> AudioBuffer {
        let mut buffer = Audio::buffer(&FORMAT);
        buffer.channel_mut(0)[..left.len()].copy_from_slice(left);
        buffer.channel_mut(1)[..left.len()].copy_from_slice(left);
        buffer
    }

    #[test]
    fn several_inputs_are_summed() {
        let mut into = buffer(&[1.0, 2.0]);
        Audio::merge(&mut into, &buffer(&[0.5, 0.5]), 8);
        assert_eq!(&into.channel(0)[..3], [1.5, 2.5, 0.0]);
        assert_eq!(&into.channel(1)[..3], [1.5, 2.5, 0.0]);
    }

    #[test]
    fn clearing_and_merging_touch_only_the_block() {
        let mut into = buffer(&[1.0; 8]);
        Audio::clear(&mut into, 2);
        assert_eq!(into.channel(0), [0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0]);
        Audio::merge(&mut into, &buffer(&[1.0; 8]), 1);
        assert_eq!(&into.channel(1)[..3], [1.0, 0.0, 1.0]);
    }

    #[test]
    fn a_delay_holds_every_channel_back_by_its_length_across_blocks() {
        let mut line = Audio::delay_line(3, &FORMAT);
        let mut first = buffer(&[1.0, 2.0, 3.0, 4.0]);
        Audio::delay(&mut line, &mut first, 4);
        assert_eq!(&first.channel(0)[..4], [0.0, 0.0, 0.0, 1.0]);
        let mut second = buffer(&[5.0, 6.0]);
        Audio::delay(&mut line, &mut second, 2);
        assert_eq!(&second.channel(1)[..2], [2.0, 3.0]);
    }

    #[test]
    fn a_missing_channel_is_empty_not_a_panic() {
        assert!(buffer(&[]).channel(7).is_empty());
        assert_eq!((buffer(&[]).channels(), buffer(&[]).frames()), (2, 8));
    }
}
