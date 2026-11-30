//! The contract's own fake keeps the promises.

use audio_device::fake::FakeDevice;

audio_device_conformance::suite!(FakeDevice::new, |device: &mut FakeDevice, frames| device
    .run(frames)
    .expect("it's open"));
