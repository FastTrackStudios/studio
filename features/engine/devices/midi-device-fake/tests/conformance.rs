//! The fake keeps the MIDI device's promises.

use midi_device_fake::FakeMidiDevice;

midi_device_conformance::suite!(
    FakeMidiDevice::new,
    |device: &FakeMidiDevice, port| device.plug(port),
    |device: &FakeMidiDevice, port| device.unplug(port).expect("it was plugged in")
);
