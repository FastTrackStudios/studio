//! The audio device's promises, kept by rendering offline.

use crate::OfflineDevice;

audio_device_conformance::suite!(OfflineDevice::new, |device: &mut OfflineDevice, frames| {
    device.render(frames).expect("it's open");
});
