//! The computer's default sound card, through cpal.
//!
//! cpal calls back on its own real-time thread with a buffer of whatever
//! length the driver chose; this splits it into blocks no longer than the
//! config says, has the engine fill each, and interleaves them into the
//! driver's buffer. How late each buffer was woken is measured against when
//! it was due by the device's own count of frames. Every error the driver
//! reports while running counts as an xrun.
//!
//! A cpal stream can't move between threads on every platform, so it lives
//! on a thread of its own, which closes it when the [`SoundCard`] is
//! dropped. No test opens a real device: the parts that don't need one
//! ([`Interleaver`]) are tested by hand.

use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering::Relaxed},
        mpsc,
    },
    thread,
    time::Instant,
};

use audio::AudioBuffer;
use audio_device::{AudioDevice, Callback, Config, DeviceError, Status};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use time::Block;

/// The default output device of the default host.
#[derive(Default)]
pub struct SoundCard {
    config: Option<Config>,
    frames: Arc<AtomicU64>,
    xruns: Arc<AtomicU64>,
    /// Dropping it ends the thread that holds the stream, which closes it.
    close: Option<mpsc::Sender<()>>,
}

impl SoundCard {
    pub fn new() -> Self {
        Self::default()
    }
}

impl AudioDevice for SoundCard {
    fn name(&self) -> String {
        let device = cpal::default_host().default_output_device();
        device
            .and_then(|device| device.description().ok())
            .map_or_else(|| "sound card".into(), |about| about.to_string())
    }

    fn open(&mut self, config: Config, callback: Box<dyn Callback>) -> Result<(), DeviceError> {
        if self.config.is_some() {
            return Err(DeviceError::AlreadyOpen);
        }
        let (opened, result) = mpsc::channel();
        let (close, closed) = mpsc::channel::<()>();
        let mut interleaver = Interleaver::new(config, callback, self.frames.clone());
        let xruns = self.xruns.clone();
        thread::Builder::new()
            .name("sound card".into())
            .spawn(move || {
                let device = cpal::default_host().default_output_device().ok_or(DeviceError::NoDevice);
                let stream = device.and_then(|device| {
                    let wanted = cpal::StreamConfig {
                        channels: config.channels,
                        sample_rate: config.rate.hz(),
                        buffer_size: cpal::BufferSize::Fixed(config.block_frames),
                    };
                    let started = Instant::now();
                    let data =
                        move |out: &mut [f32], _: &cpal::OutputCallbackInfo| interleaver.fill(out, started.elapsed().as_nanos() as u64);
                    let error = move |_: cpal::Error| {
                        xruns.fetch_add(1, Relaxed);
                    };
                    let stream = device
                        .build_output_stream(wanted, data, error, None)
                        .map_err(|why| match why.kind() {
                            cpal::ErrorKind::UnsupportedConfig => DeviceError::Unsupported {
                                hz: config.rate.hz(),
                                channels: config.channels,
                            },
                            _ => DeviceError::Driver(why.to_string()),
                        })?;
                    stream.play().map_err(|why| DeviceError::Driver(why.to_string()))?;
                    Ok(stream)
                });
                match stream {
                    Ok(stream) => {
                        // The opener waits for this answer, so it's still listening.
                        let _ = opened.send(Ok(()));
                        // Hold the stream until the sound card is dropped (its
                        // sender going away ends the wait, as an error).
                        let _ = closed.recv();
                        drop(stream);
                    }
                    // As above: the opener is waiting for this.
                    Err(why) => {
                        let _ = opened.send(Err(why));
                    }
                }
            })
            .map_err(|why| DeviceError::Driver(why.to_string()))?;
        result
            .recv()
            .map_err(|_| DeviceError::Driver("the sound card's thread stopped".into()))??;
        self.config = Some(config);
        self.close = Some(close);
        Ok(())
    }

    fn status(&self) -> Status {
        Status {
            config: self.config,
            frames: self.frames.load(Relaxed),
            xruns: self.xruns.load(Relaxed),
        }
    }
}

/// The real-time half: splits the driver's interleaved buffer into blocks,
/// has the engine fill each, and interleaves what it played.
pub struct Interleaver {
    config: Config,
    callback: Box<dyn Callback>,
    block: AudioBuffer,
    /// Frames asked for so far: the device's clock, shared with the status.
    frames: Arc<AtomicU64>,
}

impl Interleaver {
    pub fn new(config: Config, callback: Box<dyn Callback>, frames: Arc<AtomicU64>) -> Self {
        Self {
            config,
            block: AudioBuffer::new(config.channels, config.block_frames),
            callback,
            frames,
        }
    }

    /// Fill `out` (interleaved, every channel), woken `now_nanos` after the
    /// stream started. Real-time safe.
    pub fn fill(&mut self, out: &mut [f32], now_nanos: u64) {
        let channels = usize::from(self.config.channels.max(1));
        let mut clock = self.frames.load(Relaxed);
        // When this buffer was due: the frames played so far, at the rate.
        let due = clock.saturating_mul(1_000_000_000) / u64::from(self.config.rate.hz());
        let mut late = now_nanos.saturating_sub(due);
        for chunk in out.chunks_mut(channels * self.config.block_frames as usize) {
            let frames = (chunk.len() / channels) as u32;
            self.callback
                .block(&Block::new(clock, frames, self.config.rate), late, &mut self.block);
            for (n, frame) in chunk.chunks_exact_mut(channels).enumerate() {
                for (channel, sample) in frame.iter_mut().enumerate() {
                    *sample = self.block.channel(channel).get(n).copied().unwrap_or(0.0);
                }
            }
            clock += u64::from(frames);
            late = 0; // the rest of this buffer was asked for at once
        }
        self.frames.store(clock, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use time::SampleRate;

    use super::*;

    const CONFIG: Config = Config {
        rate: SampleRate::constant(48_000),
        block_frames: 4,
        channels: 2,
    };

    /// Plays frame `n` of the clock as `n` on the left and `-n` on the
    /// right, and records each block's start, length and lateness.
    fn ramp(seen: Arc<std::sync::Mutex<Vec<(u64, u32, u64)>>>) -> Box<dyn Callback> {
        Box::new(move |block: &Block, late: u64, out: &mut AudioBuffer| {
            seen.lock().unwrap().push((block.start, block.frames, late));
            for n in 0..block.frames as usize {
                let at = (block.start + n as u64) as f32;
                out.channel_mut(0)[n] = at;
                out.channel_mut(1)[n] = -at;
            }
        })
    }

    #[test]
    fn a_driver_buffer_is_split_into_blocks_and_interleaved() {
        let seen = Arc::default();
        let mut interleaver = Interleaver::new(CONFIG, ramp(Arc::clone(&seen)), Arc::default());
        let mut out = [9.0; 2 * 10]; // ten frames: blocks of 4, 4 and 2
        interleaver.fill(&mut out, 0);
        assert_eq!(*seen.lock().unwrap(), [(0, 4, 0), (4, 4, 0), (8, 2, 0)]);
        assert_eq!(out[..6], [0.0, -0.0, 1.0, -1.0, 2.0, -2.0]);
        assert_eq!(out[18..], [9.0, -9.0]);
        let mut next = [0.0; 2];
        interleaver.fill(&mut next, 1_000_000);
        assert_eq!(next, [10.0, -10.0], "the clock carries on");
    }

    #[test]
    fn lateness_is_measured_against_when_the_buffer_was_due() {
        let seen = Arc::default();
        let mut interleaver = Interleaver::new(CONFIG, ramp(Arc::clone(&seen)), Arc::new(AtomicU64::new(48_000)));
        // Frame 48,000 was due one second in; woken at 1.002 s, it's 2 ms late.
        interleaver.fill(&mut [0.0; 8], 1_002_000_000);
        assert_eq!(seen.lock().unwrap()[0], (48_000, 4, 2_000_000));
        interleaver.fill(&mut [0.0; 8], 0);
        assert_eq!(seen.lock().unwrap()[1].2, 0, "early is not late");
    }
}
