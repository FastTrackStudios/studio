//! Device settings for tests that behave like the engine's. The generated
//! `device_settings::FakeDeviceSettingsStore` answers what a test tells it;
//! this one keeps [`DeviceSettings`] in memory by the contract's rules, so
//! it keeps the same promises (`device-settings-conformance`).

use std::sync::{Mutex, PoisonError};

use device_settings::{DeviceAction, DeviceSettings, DeviceSettingsStore};
use key_bindings::KeyError;

pub struct MemorySettings {
    settings: Mutex<DeviceSettings>,
    is_action: fn(&str) -> bool,
}

impl MemorySettings {
    /// Defaults; a binding must run a name `is_action` knows.
    pub fn new(is_action: fn(&str) -> bool) -> MemorySettings {
        MemorySettings {
            settings: Mutex::new(DeviceSettings::default()),
            is_action,
        }
    }
}

impl DeviceSettingsStore for MemorySettings {
    fn settings(&self) -> DeviceSettings {
        self.settings.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn change(&self, action: DeviceAction) -> Result<DeviceSettings, KeyError> {
        let mut settings = self.settings.lock().unwrap_or_else(PoisonError::into_inner);
        *settings = settings.apply(&action, &self.is_action)?;
        Ok(settings.clone())
    }

    fn trouble(&self) -> Option<String> {
        None
    }
}

#[cfg(test)]
mod tests;
