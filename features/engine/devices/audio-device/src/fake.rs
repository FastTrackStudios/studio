//! A device for tests: blocks run when the test says, a glitch happens
//! when the test says, and its inputs hear what the test says
//! ([`Microphone`]).

use alloc::{boxed::Box, string::String, vec, vec::Vec};

use audio::AudioBuffer;
use time::Block;

use crate::{AudioDevice, Callback, Config, DeviceError, Latency, Status};

/// What a test device's inputs hear. Real-time safe once
/// [`prepare`](Microphone::prepare)d: [`hear`](Microphone::hear) fills a
/// block's input before the callback, [`played`](Microphone::played) is told
/// its output after.
#[derive(Debug, Clone, Default)]
pub enum Microphone {
    /// Silence.
    #[default]
    Silent,
    /// These samples, one list per input channel, from the device's first
    /// frame on; silence after them.
    Plays { channels: Vec<Vec<f32>>, at: usize },
    /// These samples, one list per input channel, round and round: a player
    /// at the inputs that never stops (a generated instrument to play
    /// through a chain live).
    Loops { channels: Vec<Vec<f32>>, at: usize },
    /// The device's own output, `delay` frames late, channel for channel: a
    /// cable from the outputs back to the inputs. `delay` must be at least
    /// a block (what a real round trip is): what's heard was played before.
    Loopback { delay: u32, line: Vec<Vec<f32>>, at: usize },
}

impl Microphone {
    pub fn plays(channels: Vec<Vec<f32>>) -> Microphone {
        Microphone::Plays { channels, at: 0 }
    }

    pub fn looping(channels: Vec<Vec<f32>>) -> Microphone {
        Microphone::Loops { channels, at: 0 }
    }

    pub fn loopback(delay: u32) -> Microphone {
        Microphone::Loopback {
            delay,
            line: Vec::new(),
            at: 0,
        }
    }

    /// Size it for `config`; refused for a loopback shorter than a block.
    pub fn prepare(&mut self, config: &Config) -> Result<(), DeviceError> {
        if let Microphone::Loopback { delay, line, .. } = self {
            if *delay < config.block_frames {
                return Err(DeviceError::Driver(alloc::format!(
                    "a loopback of {delay} frames is shorter than a block of {}",
                    config.block_frames
                )));
            }
            *line = vec![vec![0.0; *delay as usize]; usize::from(config.inputs.min(config.channels))];
        }
        Ok(())
    }

    /// The next `frames` of input into `into`.
    pub fn hear(&mut self, frames: u32, into: &mut AudioBuffer) {
        let frames = (frames as usize).min(into.frames());
        for channel in into.channels_mut() {
            channel[..frames].fill(0.0);
        }
        match self {
            Microphone::Silent => {}
            Microphone::Plays { channels, at } => {
                for (from, to) in channels.iter().zip(into.channels_mut()) {
                    let have = from.len().saturating_sub(*at).min(frames);
                    to[..have].copy_from_slice(&from[*at..*at + have]);
                }
                *at += frames;
            }
            Microphone::Loops { channels, at } => {
                let length = channels.iter().map(Vec::len).max().unwrap_or(0);
                if length == 0 {
                    return;
                }
                for (from, to) in channels.iter().zip(into.channels_mut()) {
                    for (k, sample) in to[..frames].iter_mut().enumerate() {
                        *sample = from.get((*at + k) % length).copied().unwrap_or(0.0);
                    }
                }
                *at = (*at + frames) % length;
            }
            Microphone::Loopback { delay, line, at } => {
                for (from, to) in line.iter().zip(into.channels_mut()) {
                    for (k, sample) in to[..frames].iter_mut().enumerate() {
                        *sample = from[(*at + k) % *delay as usize];
                    }
                }
            }
        }
    }

    /// The block just played was `out`'s first `frames`.
    pub fn played(&mut self, frames: u32, out: &AudioBuffer) {
        if let Microphone::Loopback { delay, line, at } = self {
            let frames = (frames as usize).min(out.frames());
            for (to, from) in line.iter_mut().zip(out.iter_channels()) {
                for (k, sample) in from[..frames].iter().enumerate() {
                    to[(*at + k) % *delay as usize] = *sample;
                }
            }
            *at = (*at + frames) % *delay as usize;
        }
    }
}

/// Runs the callback by hand: [`run`](FakeDevice::run) some frames,
/// [`glitch`](FakeDevice::glitch) to count an xrun; its inputs hear its
/// [`Microphone`].
#[derive(Default)]
pub struct FakeDevice {
    open: Option<(Box<dyn Callback>, AudioBuffer, AudioBuffer)>,
    microphone: Microphone,
    status: Status,
}

impl FakeDevice {
    pub fn new() -> Self {
        Self::default()
    }

    /// Its inputs hear `microphone`, and it reports `latency`.
    pub fn with_input(microphone: Microphone, latency: Latency) -> Self {
        FakeDevice {
            microphone,
            status: Status {
                latency,
                ..Status::default()
            },
            ..Self::default()
        }
    }

    /// Call back for `frames` frames, in blocks as long as the config
    /// allows. Refused if the device isn't open.
    pub fn run(&mut self, frames: u64) -> Result<(), DeviceError> {
        let (Some((callback, input, out)), Some(config)) = (&mut self.open, self.status.config) else {
            return Err(DeviceError::NotOpen);
        };
        let end = self.status.frames + frames;
        while self.status.frames < end {
            let length = u32::try_from(end - self.status.frames).map_or(config.block_frames, |left| left.min(config.block_frames));
            self.microphone.hear(length, input);
            callback.block(&Block::new(self.status.frames, length, config.rate), 0, input, out);
            self.microphone.played(length, out);
            self.status.frames += u64::from(length);
        }
        Ok(())
    }

    /// The device glitched.
    pub fn glitch(&mut self) {
        self.status.xruns += 1;
    }
}

impl AudioDevice for FakeDevice {
    fn name(&self) -> String {
        "fake".into()
    }

    fn open(&mut self, config: Config, callback: Box<dyn Callback>) -> Result<(), DeviceError> {
        if self.open.is_some() {
            return Err(DeviceError::AlreadyOpen);
        }
        self.microphone.prepare(&config)?;
        self.open = Some((
            callback,
            AudioBuffer::new(config.inputs, config.block_frames),
            AudioBuffer::new(config.channels, config.block_frames),
        ));
        self.status.config = Some(config);
        Ok(())
    }

    fn status(&self) -> Status {
        self.status
    }

    fn input_names(&self) -> Vec<String> {
        let inputs = self.status.config.map_or(0, |config| config.inputs);
        (1..=inputs).map(|n| alloc::format!("Input {n}")).collect()
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;

    const CONFIG: Config = Config {
        rate: time::SampleRate::constant(48_000),
        block_frames: 4,
        channels: 1,
        inputs: 1,
    };

    #[test]
    fn it_runs_only_once_open_and_glitches_when_told() {
        let mut device = FakeDevice::new();
        assert_eq!(device.run(10), Err(DeviceError::NotOpen));
        device.glitch();
        assert_eq!(device.status().xruns, 1);
    }

    /// A device whose callback plays the clock (frame n is n) and keeps the
    /// first input sample of each frame it hears.
    fn heard(microphone: Microphone, frames: u64) -> Vec<f32> {
        let heard = alloc::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let kept = heard.clone();
        let mut device = FakeDevice::with_input(microphone, Latency::default());
        let callback = move |block: &Block, _: u64, input: &AudioBuffer, out: &mut AudioBuffer| {
            for k in 0..block.frames as usize {
                out.channel_mut(0)[k] = (block.start + k as u64) as f32;
                kept.lock().unwrap().push(input.channel(0)[k]);
            }
        };
        device.open(CONFIG, Box::new(callback)).unwrap();
        device.run(frames).unwrap();
        let heard = heard.lock().unwrap().clone();
        heard
    }

    #[test]
    fn a_microphone_plays_its_samples_then_silence() {
        assert_eq!(
            heard(Microphone::plays(vec![vec![1.0, 2.0, 3.0, 4.0, 5.0]]), 7),
            [1.0, 2.0, 3.0, 4.0, 5.0, 0.0, 0.0]
        );
        assert_eq!(heard(Microphone::Silent, 3), [0.0; 3]);
    }

    #[test]
    fn a_looping_microphone_plays_its_samples_round_and_round() {
        assert_eq!(
            heard(Microphone::looping(vec![vec![1.0, 2.0, 3.0]]), 8),
            [1.0, 2.0, 3.0, 1.0, 2.0, 3.0, 1.0, 2.0]
        );
        assert_eq!(heard(Microphone::looping(Vec::new()), 3), [0.0; 3], "nothing to loop: silence");
    }

    #[test]
    fn a_loopback_hears_the_output_exactly_its_delay_late() {
        let heard = heard(Microphone::loopback(6), 20);
        let wanted: Vec<f32> = (0..20).map(|n: i32| if n < 6 { 0.0 } else { (n - 6) as f32 }).collect();
        assert_eq!(heard, wanted);
    }

    #[test]
    fn a_loopback_shorter_than_a_block_is_refused() {
        let mut device = FakeDevice::with_input(Microphone::loopback(3), Latency::default());
        let refused = device.open(CONFIG, Box::new(|_: &Block, _: u64, _: &AudioBuffer, _: &mut AudioBuffer| {}));
        assert!(matches!(refused, Err(DeviceError::Driver(_))));
    }
}
