//! A device for tests: blocks run when the test says, and a glitch happens
//! when the test says.

use alloc::{boxed::Box, string::String};

use audio::AudioBuffer;
use time::Block;

use crate::{AudioDevice, Callback, Config, DeviceError, Status};

/// Runs the callback by hand: [`run`](FakeDevice::run) some frames,
/// [`glitch`](FakeDevice::glitch) to count an xrun.
#[derive(Default)]
pub struct FakeDevice {
    open: Option<(Box<dyn Callback>, AudioBuffer)>,
    status: Status,
}

impl FakeDevice {
    pub fn new() -> Self {
        Self::default()
    }

    /// Call back for `frames` frames, in blocks as long as the config
    /// allows. Refused if the device isn't open.
    pub fn run(&mut self, frames: u64) -> Result<(), DeviceError> {
        let (Some((callback, out)), Some(config)) = (&mut self.open, self.status.config) else {
            return Err(DeviceError::NotOpen);
        };
        let end = self.status.frames + frames;
        while self.status.frames < end {
            let length = u32::try_from(end - self.status.frames).map_or(config.block_frames, |left| left.min(config.block_frames));
            callback.block(&Block::new(self.status.frames, length, config.rate), 0, out);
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
        self.open = Some((callback, AudioBuffer::new(config.channels, config.block_frames)));
        self.status.config = Some(config);
        Ok(())
    }

    fn status(&self) -> Status {
        self.status
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conformance;

    #[test]
    fn it_keeps_every_promise_a_device_makes() {
        conformance::device(&mut FakeDevice::new(), |device, frames| device.run(frames).expect("it's open"));
    }

    #[test]
    fn it_runs_only_once_open_and_glitches_when_told() {
        let mut device = FakeDevice::new();
        assert_eq!(device.run(10), Err(DeviceError::NotOpen));
        device.glitch();
        assert_eq!(device.status().xruns, 1);
    }
}
