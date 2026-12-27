//! An audio device with no sound card: it renders when told, as fast as it
//! can, on the caller's thread, into memory, and [`write_wav`] saves that.
//! It's what tests and reference renders use. Its clock moves only while it
//! renders, so it never wakes late and never glitches. Its inputs hear a
//! [`Microphone`] (silence, unless made [`with_input`](OfflineDevice::with_input)):
//! scripted samples, or its own output a known latency late, so recording
//! is tested with no sound card.

use std::{io, path::Path};

use audio::AudioBuffer;
use audio_device::fake::Microphone;
use audio_device::{AudioDevice, Callback, Config, DeviceError, Latency, Status};
use time::Block;

/// Renders on demand. Open it, then [`render`](OfflineDevice::render).
#[derive(Default)]
pub struct OfflineDevice {
    open: Option<(Box<dyn Callback>, AudioBuffer, AudioBuffer)>,
    microphone: Microphone,
    status: Status,
}

/// What a render produced: interleaved samples, frame after frame.
#[derive(Debug, Clone, PartialEq)]
pub struct Rendered {
    pub config: Config,
    /// The clock at the render's first frame.
    pub start: u64,
    pub samples: Vec<f32>,
}

impl Rendered {
    pub fn frames(&self) -> usize {
        self.samples.len() / usize::from(self.config.channels.max(1))
    }
}

impl OfflineDevice {
    pub fn new() -> Self {
        Self::default()
    }

    /// Its inputs hear `microphone`, and it reports `latency` (what a
    /// loopback's delay is, split between input and output as a test likes).
    pub fn with_input(microphone: Microphone, latency: Latency) -> Self {
        OfflineDevice {
            microphone,
            status: Status {
                latency,
                ..Status::default()
            },
            ..Self::default()
        }
    }

    /// From now on its inputs hear `microphone` (prepared for its config
    /// when it's open), in place of what they heard.
    ///
    /// # Errors
    /// What [`Microphone::prepare`] refuses (a loopback shorter than a block).
    pub fn hear(&mut self, mut microphone: Microphone) -> Result<(), DeviceError> {
        if let Some(config) = &self.status.config {
            microphone.prepare(config)?;
        }
        self.microphone = microphone;
        Ok(())
    }

    /// Run the callback for the next `frames` frames, in blocks as long as
    /// the config allows, and return what it played. Refused if it isn't
    /// open.
    pub fn render(&mut self, frames: u64) -> Result<Rendered, DeviceError> {
        let channels = self.status.config.map_or(0, |config| usize::from(config.channels));
        let mut samples = Vec::with_capacity(usize::try_from(frames).unwrap_or(0).saturating_mul(channels));
        let start = self.status.frames;
        let config = self.render_into(frames, &mut samples)?;
        Ok(Rendered { config, start, samples })
    }

    /// [`render`](Self::render), appending to `samples`: with room for
    /// them already, it allocates nothing, so a test can count what the
    /// real-time side allocates while rendering.
    pub fn render_into(&mut self, frames: u64, samples: &mut Vec<f32>) -> Result<Config, DeviceError> {
        let (Some((callback, input, out)), Some(config)) = (&mut self.open, self.status.config) else {
            return Err(DeviceError::NotOpen);
        };
        let channels = usize::from(config.channels);
        let start = self.status.frames;
        while self.status.frames < start + frames {
            let left = start + frames - self.status.frames;
            let length = u32::try_from(left).map_or(config.block_frames, |left| left.min(config.block_frames));
            self.microphone.hear(length, input);
            callback.block(&Block::new(self.status.frames, length, config.rate), 0, input, out);
            self.microphone.played(length, out);
            for frame in 0..length as usize {
                samples.extend((0..channels).map(|channel| out.channel(channel).get(frame).copied().unwrap_or(0.0)));
            }
            self.status.frames += u64::from(length);
        }
        Ok(config)
    }
}

impl AudioDevice for OfflineDevice {
    fn name(&self) -> String {
        "offline".into()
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
        (1..=inputs).map(|n| format!("Input {n}")).collect()
    }
}

/// `rendered` as a 32-bit float WAV file, written to `to`.
pub fn write_wav(rendered: &Rendered, to: impl io::Write + io::Seek) -> Result<(), hound::Error> {
    let spec = hound::WavSpec {
        channels: rendered.config.channels,
        sample_rate: rendered.config.rate.hz(),
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = audio_files::wave::Writer::new(to, spec)?;
    for sample in &rendered.samples {
        writer.write_sample(*sample)?;
    }
    writer.finalize()
}

/// [`write_wav`] to a file at `path`.
pub fn save_wav(rendered: &Rendered, path: &Path) -> Result<(), hound::Error> {
    write_wav(rendered, io::BufWriter::new(std::fs::File::create(path)?))
}

#[cfg(test)]
mod tests {
    mod conformance;

    use super::*;

    /// The config the tests open with: blocks of at most 100 frames.
    const CONFIG: Config = Config {
        rate: time::SampleRate::constant(48_000),
        block_frames: 100,
        channels: 2,
        inputs: 0,
    };

    /// A ramp: frame `n` of the clock is `n`, on the left; minus that on the right.
    fn ramp(config: Config) -> OfflineDevice {
        let mut device = OfflineDevice::new();
        let callback = |block: &Block, _: u64, _: &AudioBuffer, out: &mut AudioBuffer| {
            for n in 0..block.frames as usize {
                let at = (block.start + n as u64) as f32;
                out.channel_mut(0)[n] = at;
                out.channel_mut(1)[n] = -at;
            }
        };
        device.open(config, Box::new(callback)).unwrap();
        device
    }

    #[test]
    fn it_renders_frame_after_frame_interleaved_and_carries_on_from_there() {
        let mut device = ramp(CONFIG);
        let first = device.render(250).unwrap();
        assert_eq!((first.start, first.frames()), (0, 250));
        assert_eq!(first.samples[..6], [0.0, -0.0, 1.0, -1.0, 2.0, -2.0]);
        assert_eq!(first.samples[498..], [249.0, -249.0]);
        let next = device.render(3).unwrap();
        assert_eq!(
            (next.start, next.samples.as_slice()),
            (250, [250.0, -250.0, 251.0, -251.0, 252.0, -252.0].as_slice())
        );
        assert_eq!(device.status().xruns, 0, "rendering offline never glitches");
    }

    #[test]
    fn it_renders_only_once_open() {
        assert_eq!(OfflineDevice::new().render(10), Err(DeviceError::NotOpen));
    }

    #[test]
    fn a_wav_file_holds_exactly_what_was_rendered() {
        let rendered = ramp(CONFIG).render(1_000).unwrap();
        let mut file = io::Cursor::new(Vec::new());
        write_wav(&rendered, &mut file).unwrap();
        file.set_position(0);
        let mut reader = hound::WavReader::new(file).unwrap();
        let spec = reader.spec();
        assert_eq!((spec.channels, spec.sample_rate, spec.bits_per_sample), (2, 48_000, 32));
        let read: Vec<f32> = reader.samples::<f32>().map(Result::unwrap).collect();
        assert_eq!(read, rendered.samples);
    }
}
