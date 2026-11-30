//! The contract's own fake keeps the promises.

use video_device::fake::FakeVideoDevice;

video_device_conformance::suite!(
    FakeVideoDevice::new,
    |device: &mut FakeVideoDevice, frames| device.capture(frames).expect("it's open"),
    |device: &mut FakeVideoDevice, id: &video_device::CaptureSourceId| device.unplug(id)
);
