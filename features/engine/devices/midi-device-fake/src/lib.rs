//! MIDI ports for tests: a test plugs and unplugs ports, and reads back
//! what was sent. Settings change by the contract's rule, and a send is
//! checked by it. It keeps the same promises as a real backend
//! (`midi-device-conformance`).

use std::sync::{Mutex, MutexGuard, PoisonError};

use midi_device::{MidiDevice, MidiDeviceAction, MidiDeviceError, MidiState, PortId, PortInfo};

#[derive(Default)]
pub struct FakeMidiDevice {
    state: Mutex<MidiState>,
    sent: Mutex<Vec<(PortId, Vec<u8>)>>,
}

impl FakeMidiDevice {
    pub fn new() -> Self {
        Self::default()
    }

    /// A port appears.
    pub fn plug(&self, port: PortInfo) {
        let mut state = lock(&self.state);
        *state = state.plugged(port);
    }

    /// A port disappears.
    pub fn unplug(&self, port: &PortId) -> Result<(), MidiDeviceError> {
        let mut state = lock(&self.state);
        *state = state.unplugged(port)?;
        Ok(())
    }

    /// Everything sent, in order.
    pub fn sent(&self) -> Vec<(PortId, Vec<u8>)> {
        lock(&self.sent).clone()
    }
}

/// Nothing that holds either lock can panic halfway through a change.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl MidiDevice for FakeMidiDevice {
    fn name(&self) -> String {
        "fake".into()
    }

    fn state(&self) -> MidiState {
        lock(&self.state).clone()
    }

    fn execute(&self, action: MidiDeviceAction) -> Result<(), MidiDeviceError> {
        let mut state = lock(&self.state);
        *state = state.apply(&action)?;
        Ok(())
    }

    fn send(&self, port: PortId, message: Vec<u8>) -> Result<(), MidiDeviceError> {
        lock(&self.state).check_send(&port, &message)?;
        lock(&self.sent).push((port, message));
        Ok(())
    }
}

#[cfg(test)]
mod tests;
